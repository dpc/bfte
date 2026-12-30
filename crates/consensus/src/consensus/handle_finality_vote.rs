use bfte_consensus_core::bincode::{RPC_MESSAGE_BYTES_LIMIT, rpc_encoded_len};
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::msg::{
    FINALITY_BATCH_LIMIT, FinalityVoteUpdate, WaitFinalityVoteRequest, WaitFinalityVoteResponse,
};
use bfte_consensus_core::peer::{PeerIdx, PeerPubkey};
use bfte_consensus_core::signed::{Notarized, Signed};
use bfte_db::ctx::WriteTransactionCtx;
use bfte_db::error::{DbResult, DbTxError, TxSnafu};
use snafu::{ResultExt as _, Snafu};

use super::Consensus;
use super::ctx::{ConsensusReadDbOps as _, ConsensusWriteDbOps as _};
use crate::tables;

/// Invalid or unauthenticated finality evidence.
#[derive(Debug, Snafu)]
pub enum ProcessFinalityError {
    /// The signature, signer membership, or quorum is invalid.
    InvalidEvidence,
    /// Application history has not authenticated this round's committee yet.
    UnauthenticatedRound,
    /// A response exceeded the bounded evidence batch size.
    OversizedBatch,
    /// Local signing was not authorized by the committed round decision.
    UnauthorizedLocalVote,
}

impl Consensus {
    /// Validate and durably collect a bounded batch of exact-round evidence.
    pub async fn process_finality_vote_update_response(
        &self,
        peer: PeerPubkey,
        response: WaitFinalityVoteResponse,
    ) -> Result<(), ProcessFinalityError> {
        self.db
            .write_with_expect_falliable(|ctx| {
                self.process_finality_response_tx(ctx, peer, response)
            })
            .await
    }

    fn process_finality_response_tx(
        &self,
        ctx: &WriteTransactionCtx,
        peer: PeerPubkey,
        response: WaitFinalityVoteResponse,
    ) -> Result<(), DbTxError<ProcessFinalityError>> {
        if response.updates.len() + response.certificates.len() > FINALITY_BATCH_LIMIT
            || RPC_MESSAGE_BYTES_LIMIT < rpc_encoded_len(&response)
        {
            return OversizedBatchSnafu.fail().context(TxSnafu);
        }
        let mut cursor = None;
        for vote in response.updates {
            let round = vote.inner.0;
            if !ctx.is_round_authenticated(round)? {
                return UnauthenticatedRoundSnafu.fail().context(TxSnafu);
            }
            let params = ctx.get_consensus_params(round)?;
            if !params.peers.contains(&peer)
                || vote
                    .verify_sig_peer_pubkey(self.federation_id, peer)
                    .is_err()
            {
                return InvalidEvidenceSnafu.fail().context(TxSnafu);
            }
            if self.our_peer_pubkey.get() == Some(&peer)
                && (round < ctx.get_finality_consensus()?.unwrap_or_default()
                    || ctx
                        .open_table(&tables::cons_local_finality::TABLE)?
                        .get(&round)?
                        .is_none())
            {
                return UnauthorizedLocalVoteSnafu.fail().context(TxSnafu);
            }
            cursor = Some(cursor.map_or(round, |prev: BlockRound| prev.max(round)));
            if round < ctx.get_finality_consensus()?.unwrap_or_default() {
                continue;
            }
            if ctx
                .open_table(&tables::cons_finality_certificates::TABLE)?
                .get(&round)?
                .is_some()
            {
                continue;
            }
            ctx.open_table(&tables::cons_finality_votes::TABLE)?
                .insert(&(round, peer), &vote)?;
            if self.our_peer_pubkey.get() == Some(&peer) {
                ctx.open_table(&tables::cons_finality_self_votes::TABLE)?
                    .insert(&round, &vote)?;
            }
            let mut signatures = Vec::new();
            for (idx, key) in params.peers.iter().enumerate() {
                if let Some(vote) = ctx
                    .open_table(&tables::cons_finality_votes::TABLE)?
                    .get(&(round, *key))?
                {
                    signatures.push((
                        PeerIdx::new(u8::try_from(idx).expect("bounded committee")),
                        vote.value().sig,
                    ));
                }
            }
            if signatures.len() >= params.num_peers().threshold() {
                ctx.open_table(&tables::cons_finality_certificates::TABLE)?
                    .insert(
                        &round,
                        &Notarized::new(FinalityVoteUpdate(round), signatures),
                    )?;
            }
        }
        let mut certificate_cursor = None;
        for certificate in response.certificates {
            let round = certificate.inner.0;
            if !ctx.is_round_authenticated(round)? {
                return UnauthenticatedRoundSnafu.fail().context(TxSnafu);
            }
            let params = ctx.get_consensus_params(round)?;
            if certificate
                .sigs
                .keys()
                .any(|idx| idx.as_usize() >= params.peers.len())
                || certificate
                    .verify_sigs(self.federation_id, &params)
                    .is_err()
            {
                return InvalidEvidenceSnafu.fail().context(TxSnafu);
            }
            ctx.open_table(&tables::cons_finality_certificates::TABLE)?
                .insert(&round, &certificate)?;
            certificate_cursor =
                Some(certificate_cursor.map_or(round, |prev: BlockRound| prev.max(round)));
        }
        if let Some(cursor) = cursor {
            let mut table = ctx.open_table(&tables::cons_finality_cursor::TABLE)?;
            let previous = table.get(&peer)?.map(|v| v.value());
            if previous.is_none_or(|previous| previous < cursor) {
                table.insert(&peer, &cursor)?;
            }
        }
        if let Some(cursor) = certificate_cursor {
            let mut table = ctx.open_table(&tables::cons_finality_certificate_cursor::TABLE)?;
            let previous = table.get(&peer)?.map(|v| v.value());
            if previous.is_none_or(|previous| previous < cursor) {
                table.insert(&peer, &cursor)?;
            }
        }
        self.activate_finality_tx(ctx)?;
        self.notify_new_votes(ctx);
        Ok(())
    }

    /// Sign committed local decisions inside their publication transaction.
    ///
    /// The node supplies signing without exposing its key to consensus. Keeping
    /// authorization, signing and collection in one transaction prevents races
    /// with timeout publication or pruning the old-round signing restrictions.
    pub async fn sign_finality_votes(
        &self,
        sign: impl Fn(FinalityVoteUpdate) -> Signed<FinalityVoteUpdate>,
    ) -> Result<(), ProcessFinalityError> {
        let Some(peer) = self.our_peer_pubkey.get() else {
            return Ok(());
        };
        self.db
            .write_with_expect_falliable(|ctx| {
                let boundary = ctx.get_finality_consensus()?.unwrap_or_default();
                let mut result = Vec::new();
                for entry in ctx
                    .open_table(&tables::cons_local_finality::TABLE)?
                    .range(boundary..)?
                {
                    let round = entry?.0.value();
                    if !ctx.is_round_authenticated(round)? {
                        return UnauthenticatedRoundSnafu.fail().context(TxSnafu);
                    }
                    if ctx
                        .open_table(&tables::cons_finality_votes::TABLE)?
                        .get(&(round, *peer))?
                        .is_none()
                        && ctx
                            .open_table(&tables::cons_finality_certificates::TABLE)?
                            .get(&round)?
                            .is_none()
                    {
                        result.push(sign(FinalityVoteUpdate(round)));
                        if result.len() == FINALITY_BATCH_LIMIT {
                            break;
                        }
                    }
                }
                self.process_finality_response_tx(
                    ctx,
                    *peer,
                    WaitFinalityVoteResponse {
                        updates: result,
                        certificates: Vec::new(),
                    },
                )
            })
            .await
    }

    /// Read the next bounded page; certificates replace pruned individual
    /// votes.
    ///
    /// An empty page with later archived proofs indicates a missing bridge
    /// inside the requester's authenticated committee horizon.
    pub async fn finality_evidence(
        &self,
        request: WaitFinalityVoteRequest,
    ) -> (WaitFinalityVoteResponse, bool) {
        self.db
            .read_with_expect(|ctx| {
                let mut records = std::collections::BTreeMap::new();
                let mut later = false;
                for entry in ctx
                    .open_table(&tables::cons_finality_certificates::TABLE)?
                    .range((
                        request
                            .certificates_after
                            .map_or(std::ops::Bound::Unbounded, std::ops::Bound::Excluded),
                        std::ops::Bound::Unbounded,
                    ))?
                {
                    let (round, certificate) = entry?;
                    let round = round.value();
                    if request.before <= round {
                        later = true;
                        break;
                    }
                    records.insert(round, (None, Some(certificate.value())));
                    if records.len() == FINALITY_BATCH_LIMIT {
                        break;
                    }
                }
                if self.our_peer_pubkey.get().is_some() {
                    for entry in ctx
                        .open_table(&tables::cons_finality_self_votes::TABLE)?
                        .range((
                            request
                                .after
                                .map_or(std::ops::Bound::Unbounded, std::ops::Bound::Excluded),
                            std::ops::Bound::Unbounded,
                        ))?
                        .take(FINALITY_BATCH_LIMIT)
                    {
                        let (key, vote) = entry?;
                        let round = key.value();
                        if request.before <= round {
                            break;
                        }
                        records.entry(round).or_insert((Some(vote.value()), None));
                        if FINALITY_BATCH_LIMIT < records.len() {
                            records.pop_last();
                        }
                    }
                }
                let response = bounded_response(records.into_values());
                let missing_bridge =
                    later && response.updates.is_empty() && response.certificates.is_empty();
                Ok((response, missing_bridge))
            })
            .await
    }

    /// Record finality eligibility only for a round actually completed locally,
    /// never for historical rounds skipped during synchronization.
    pub(crate) fn authorize_finality_tx(
        &self,
        ctx: &WriteTransactionCtx,
        round: BlockRound,
    ) -> DbResult<()> {
        let Some(peer) = self.our_peer_pubkey.get() else {
            return Ok(());
        };
        if !ctx.is_round_authenticated(round)?
            || round < ctx.get_finality_consensus()?.unwrap_or_default()
            || !ctx.get_consensus_params(round)?.peers.contains(peer)
            || ctx
                .open_table(&tables::cons_local_dummy::TABLE)?
                .get(&round)?
                .is_some()
        {
            return Ok(());
        }
        ctx.open_table(&tables::cons_local_finality::TABLE)?
            .insert(&round, &())?;
        self.notify_new_votes(ctx);
        Ok(())
    }

    /// Activate a proof only after validating its entire connected, available
    /// suffix. Preserve the complete certificate before pruning duplicate
    /// evidence.
    pub(crate) fn activate_finality_tx(&self, ctx: &WriteTransactionCtx) -> DbResult<()> {
        let old_boundary = ctx.get_finality_consensus()?.unwrap_or_default();
        let mut boundary = old_boundary;
        let Some(available) = ctx.get_prev_notarized_block(BlockRound::MAX)? else {
            return Ok(());
        };
        if available.round < boundary {
            return Ok(());
        }
        let anchor = ctx
            .open_table(&tables::cons_finality_anchor::TABLE)?
            .get(&())?
            .map(|v| v.value());
        let mut previous = match anchor {
            Some((round, hash)) => {
                let block = ctx
                    .get_notarized_block(round)?
                    .expect("finalized anchor must remain present");
                assert_eq!(block.hash(), hash, "finalized prefix changed");
                Some(block)
            }
            None => None,
        };
        let certificates = ctx
            .open_table(&tables::cons_finality_certificates::TABLE)?
            .range(boundary..=available.round)?
            .map(|entry| entry.map(|(round, _)| round.value()))
            .collect::<Result<Vec<_>, _>>()?;
        let mut activated = Vec::new();
        for round in certificates {
            if ctx.get_notarized_block(round)?.is_none() {
                continue;
            }
            let blocks = ctx
                .open_table(&tables::cons_blocks_notarized::TABLE)?
                .range(boundary..=round)?
                .map(|entry| entry.map(|(_, block)| block.value()))
                .collect::<Result<Vec<_>, _>>()?;
            let mut candidate = previous;
            let mut connected = true;
            for &block in &blocks {
                if !block.does_directly_extend(candidate)
                    || ctx.get_block_payload(block.payload_hash)?.is_none()
                {
                    connected = false;
                    break;
                }
                candidate = Some(block);
            }
            if !connected || candidate.is_none_or(|block| block.round != round) {
                continue;
            }
            let block = candidate.expect("checked candidate");
            ctx.open_table(&tables::cons_finality_anchor::TABLE)?
                .insert(&(), &(round, block.hash()))?;
            activated.extend(blocks.iter().map(|block| block.round));
            boundary = round.next_expect();
            previous = candidate;
        }
        if old_boundary < boundary {
            ctx.update_finality_consensus(boundary)?;
            ctx.prune_dummy_votes(boundary)?;
            ctx.open_table(&tables::cons_finality_votes::TABLE)?
                .retain(|(round, _), _| boundary <= *round)?;
            ctx.open_table(&tables::cons_finality_self_votes::TABLE)?
                .retain(|round, _| boundary <= *round)?;
            ctx.open_table(&tables::cons_local_finality::TABLE)?
                .retain(|round, _| boundary <= *round)?;
            ctx.open_table(&tables::cons_local_dummy::TABLE)?
                .retain(|round, _| boundary <= *round)?;
            let tx = self.finality_consensus_tx.clone();
            self.record_ts_finality_cons(ctx, activated);
            ctx.on_commit(move || {
                tx.send_replace(boundary);
            });
        }
        Ok(())
    }
}

pub(super) fn bounded_response(
    records: impl Iterator<
        Item = (
            Option<Signed<FinalityVoteUpdate>>,
            Option<Notarized<FinalityVoteUpdate>>,
        ),
    >,
) -> WaitFinalityVoteResponse {
    let mut response = WaitFinalityVoteResponse {
        updates: Vec::new(),
        certificates: Vec::new(),
    };
    // Reserve the largest possible pair of vector length prefixes.
    let mut bytes = 18;
    for (vote, certificate) in records {
        let record_bytes = vote.as_ref().map_or(0, rpc_encoded_len)
            + certificate.as_ref().map_or(0, rpc_encoded_len);
        let count = response.updates.len()
            + response.certificates.len()
            + usize::from(vote.is_some())
            + usize::from(certificate.is_some());
        if FINALITY_BATCH_LIMIT < count || RPC_MESSAGE_BYTES_LIMIT < bytes + record_bytes {
            break;
        }
        bytes += record_bytes;
        if let Some(vote) = vote {
            response.updates.push(vote);
        }
        if let Some(certificate) = certificate {
            response.certificates.push(certificate);
        }
    }
    response
}
