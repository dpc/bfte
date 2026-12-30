use bfte_consensus_core::block::{
    BlockHeader, BlockPayloadRaw, BlockRound, VerifyWithContentError,
};
use bfte_consensus_core::msg::{HISTORY_BLOCK_LIMIT, WaitNotarizedBlockResponse};
use bfte_consensus_core::peer::PeerIdx;
use bfte_consensus_core::signed::{InvalidNotarizationError, Notarized, Signed};
use bfte_db::ctx::WriteTransactionCtx;
use bfte_db::error::{DbTxError, TxSnafu};
use bfte_util_fmt_opt::AsFmtOption as _;
use snafu::{ResultExt as _, Snafu};
use tracing::{Level, debug, instrument};

use super::Consensus;
use super::finish_round::RoundInvariantError;
use crate::consensus::LOG_TARGET;
use crate::consensus::ctx::{ConsensusReadDbOps, ConsensusWriteDbOps as _, InsertOutcome};
use crate::tables;

#[derive(Debug, Snafu)]
pub enum ProcessNotarizedBlockError {
    /// Recovery must fit the authenticated application horizon.
    HistoryLimit,
    /// Finality recovery requires a retained, authenticated proof.
    MissingCertificate,
    /// Membership history does not yet authenticate this certificate.
    UnauthenticatedRound,
    /// A certified replacement would remove an activated finalized block.
    FinalizedConflict,
    InvalidSignatures {
        source: InvalidNotarizationError,
    },
    WrongRoundDummy,
    WrongRoundBlock {
        required: BlockRound,
        received: BlockRound,
    },
    WrongParent,
    #[snafu(transparent)]
    RoundInvariant {
        source: RoundInvariantError,
    },
    InvalidNotarizedContent {
        source: VerifyWithContentError,
    },
}

impl ProcessNotarizedBlockError {
    pub fn is_fatal(&self) -> bool {
        match self {
            // Invalid notarized content means the whole
            // federation messed up (or we did), very badly.
            ProcessNotarizedBlockError::InvalidNotarizedContent { source: _ }
            | ProcessNotarizedBlockError::FinalizedConflict => true,
            _ => false,
        }
    }
}
type ProcessNotarizedBlockResult<T> = Result<T, ProcessNotarizedBlockError>;

enum HistoryPurpose {
    Finality,
    Tentative,
}

impl Consensus {
    pub async fn process_notarized_block_response(
        &self,
        peer_idx: PeerIdx,
        resp: WaitNotarizedBlockResponse,
    ) -> ProcessNotarizedBlockResult<()> {
        self.db
            .write_with_expect_falliable(|ctx| {
                self.process_notarized_block_response_tx(ctx, peer_idx, resp)
            })
            .await?;
        Ok(())
    }

    #[instrument(skip_all,
        fields(peer_idx = %recv_peer_idx, block_round = %block.round, is_dummy = %block.is_dummy()),
        ret(level = Level::DEBUG))]
    fn process_notarized_block_response_tx(
        &self,
        ctx: &WriteTransactionCtx,
        recv_peer_idx: PeerIdx,
        WaitNotarizedBlockResponse { block, payload }: WaitNotarizedBlockResponse,
    ) -> Result<(), DbTxError<ProcessNotarizedBlockError>> {
        let cur_round = ctx.get_current_round()?;
        self.verify_block(ctx, &block, &payload)?;

        if block.is_dummy() {
            // We only accept notarized dummy blocks for the current round
            if block.round != cur_round {
                WrongRoundDummySnafu.fail().context(TxSnafu)?;
            }
            debug!(
                target: LOG_TARGET,
                "New notarized dummy block our previous notarized block"
            );
            for (peer_idx, sig) in block.sigs {
                ctx.insert_dummy_vote(cur_round, peer_idx, sig)?;
            }
            self.notify_new_votes(ctx);
            self.check_round_end(ctx, cur_round)
                .map_err(DbTxError::tx_into)?;
            debug_assert!(
                cur_round.next().expect("Can't run out") <= ctx.get_current_round()?,
                "Must advance the round after notarized dummy vote received"
            );
            return Ok(());
        }

        let our_latest_notarized_block = ctx.get_prev_notarized_block(cur_round)?;
        debug_assert!(our_latest_notarized_block.is_none_or(|b| b.round < cur_round));
        let block_round = block.round;

        if let Some(our_latest) = our_latest_notarized_block {
            // The block needs to be higher than our current highest notarized block
            // for us to consider it.
            if block_round == our_latest.round {
                // There's no point in sending error
                if our_latest != block.inner {
                    panic!("Consensus failure: Two different notarized blocks at the same height");
                }
                return Ok(());
            }
            if block_round <= our_latest.round {
                WrongRoundBlockSnafu {
                    required: our_latest.round,
                    received: block_round,
                }
                .fail()
                .context(TxSnafu)?;
            }
        }

        if block.inner.does_directly_extend(our_latest_notarized_block) {
            debug!(
                target: LOG_TARGET,
                prev_notarized_round = %our_latest_notarized_block.map(|b| b.round).fmt_option(),
                "New notarized block extending our previous notarized block"
            );

            self.insert_notarized_block(ctx, block, payload)?;
        } else {
            debug!(
                target: LOG_TARGET,
                prev_notarized_round = %our_latest_notarized_block.map(|b| b.round).fmt_option(),
                "New notarized block NOT extending our previous notarized block."
            );
            // A single rewind needs no download. For a deeper fork the caller
            // must fetch a complete suffix by hash before replacing anything.
            let Some(latest) = our_latest_notarized_block else {
                return WrongParentSnafu.fail().context(TxSnafu);
            };
            if !block.does_directly_extend(ctx.get_prev_notarized_block(latest.round)?) {
                return WrongParentSnafu.fail().context(TxSnafu);
            }
            if latest.round < ctx.get_finality_consensus()?.unwrap_or_default() {
                return FinalizedConflictSnafu.fail().context(TxSnafu);
            }
            if ctx.get_pinned_block(latest.round)?.is_some() {
                return Err(RoundInvariantError::PinnedMismatch.into()).context(TxSnafu);
            }
            ctx.delete_notarized_block(latest.round)?;

            self.insert_notarized_block(ctx, block, payload)?;
        }

        self.check_round_end(ctx, cur_round)
            .map_err(DbTxError::tx_into)?;

        Ok(())
    }

    /// Authenticate one fetched ancestor before retaining it in a transient
    /// stage. Installation rechecks authentication and all ancestry in its
    /// transaction.
    pub async fn verify_history_block(
        &self,
        response: &WaitNotarizedBlockResponse,
    ) -> ProcessNotarizedBlockResult<()> {
        self.db
            .read_with_expect_falliable(|ctx| {
                if response.block.is_dummy() {
                    return WrongParentSnafu.fail().context(TxSnafu);
                }
                self.verify_block(ctx, &response.block, &response.payload)
            })
            .await
    }

    /// Atomically replace the tentative suffix with oldest-first certified
    /// history connecting the activated anchor to a retained finality proof.
    /// Failed or stale fetches never partially rewrite canonical history.
    pub async fn install_finality_history(
        &self,
        history: Vec<WaitNotarizedBlockResponse>,
    ) -> ProcessNotarizedBlockResult<()> {
        self.install_history(history, HistoryPurpose::Finality)
            .await
    }

    /// Adopt an anchored, oldest-first suffix ending at a strictly newer
    /// notarization. This alone does not establish finality.
    pub async fn install_tentative_history(
        &self,
        history: Vec<WaitNotarizedBlockResponse>,
    ) -> ProcessNotarizedBlockResult<()> {
        self.install_history(history, HistoryPurpose::Tentative)
            .await
    }

    async fn install_history(
        &self,
        history: Vec<WaitNotarizedBlockResponse>,
        purpose: HistoryPurpose,
    ) -> ProcessNotarizedBlockResult<()> {
        if history.is_empty() || HISTORY_BLOCK_LIMIT < history.len() {
            return HistoryLimitSnafu.fail();
        }
        self.db
            .write_with_expect_falliable(|ctx| {
                let boundary = ctx.get_finality_consensus()?.unwrap_or_default();
                if matches!(purpose, HistoryPurpose::Finality)
                    && history.last().expect("Nonempty").block.round < boundary
                {
                    return Ok(());
                }
                self.replace_history_tx(ctx, boundary, history, purpose)?;
                self.check_round_end(ctx, ctx.get_current_round()?)
                    .map_err(DbTxError::tx_into)?;
                Ok(())
            })
            .await
    }

    // A late notarization can displace an accepted proposal's parent before
    // threshold. Restore its exact archived chain, not a different proposal.
    pub(super) fn restore_proposal_history(
        &self,
        ctx: &WriteTransactionCtx,
        proposal: BlockHeader,
    ) -> Result<(), DbTxError<RoundInvariantError>> {
        let boundary = ctx.get_finality_consensus()?.unwrap_or_default();
        let anchor = ctx.get_prev_notarized_block(boundary)?;
        let mut history = Vec::new();
        let mut block = Notarized::new(proposal, ctx.get_votes_proposal(proposal.round)?);
        loop {
            let child = block.inner;
            if history.len() == HISTORY_BLOCK_LIMIT || child.round < boundary {
                return Err(RoundInvariantError::DisconnectedProposal).context(TxSnafu);
            }
            let Some(payload) = ctx.get_block_payload(child.payload_hash)? else {
                return Err(RoundInvariantError::DisconnectedProposal).context(TxSnafu);
            };
            history.push(WaitNotarizedBlockResponse { block, payload });
            if child.does_directly_extend(anchor) {
                break;
            }
            let Some(parent) = ctx
                .open_table(&tables::cons_history_archive::TABLE)?
                .get(&child.prev_block_hash)?
                .map(|v| v.value())
            else {
                return Err(RoundInvariantError::DisconnectedProposal).context(TxSnafu);
            };
            if !child.does_directly_extend(Some(parent.inner)) {
                return Err(RoundInvariantError::DisconnectedProposal).context(TxSnafu);
            }
            block = parent;
        }
        history.reverse();
        self.replace_history_tx(ctx, boundary, history, HistoryPurpose::Tentative)
            .map_err(|err| {
                err.map(|source| match source {
                    ProcessNotarizedBlockError::RoundInvariant { source } => source,
                    _ => RoundInvariantError::DisconnectedProposal,
                })
            })
    }

    fn replace_history_tx(
        &self,
        ctx: &WriteTransactionCtx,
        boundary: BlockRound,
        history: Vec<WaitNotarizedBlockResponse>,
        purpose: HistoryPurpose,
    ) -> Result<(), DbTxError<ProcessNotarizedBlockError>> {
        let target = history.last().expect("Nonempty").block.round;
        if matches!(purpose, HistoryPurpose::Tentative) {
            if let Some(latest) = ctx.get_prev_notarized_block(BlockRound::MAX)? {
                if target <= latest.round {
                    return WrongRoundBlockSnafu {
                        required: latest.round.next_expect(),
                        received: target,
                    }
                    .fail()
                    .context(TxSnafu);
                }
            }
        } else if ctx
            .open_table(&tables::cons_finality_certificates::TABLE)?
            .get(&target)?
            .is_none()
        {
            return MissingCertificateSnafu.fail().context(TxSnafu);
        }
        let mut previous = ctx.get_prev_notarized_block(boundary)?;
        for response in &history {
            let block = response.block.inner;
            if block.round < boundary || block.is_dummy() {
                return match purpose {
                    HistoryPurpose::Finality => FinalizedConflictSnafu.fail(),
                    HistoryPurpose::Tentative => WrongParentSnafu.fail(),
                }
                .context(TxSnafu);
            }
            self.verify_block(ctx, &response.block, &response.payload)?;
            if !block.does_directly_extend(previous) {
                return WrongParentSnafu.fail().context(TxSnafu);
            }
            previous = Some(block);
        }
        for entry in ctx
            .open_table(&tables::cons_blocks_pinned::TABLE)?
            .range(boundary..=target)?
        {
            let (round, hash) = entry?;
            if !history.iter().any(|response| {
                response.block.round == round.value() && response.block.hash() == hash.value()
            }) {
                return Err(ProcessNotarizedBlockError::RoundInvariant {
                    source: RoundInvariantError::PinnedMismatch,
                })
                .context(TxSnafu);
            }
        }
        let retain_descendants = ctx
            .get_next_notarized_block(target.next_expect())?
            .is_some_and(|block| block.does_directly_extend(previous));
        let rounds = ctx
            .open_table(&tables::cons_blocks_notarized::TABLE)?
            .range(boundary..)?
            .map(|entry| entry.map(|(round, _)| round.value()))
            .collect::<Result<Vec<_>, _>>()?;
        for round in rounds {
            if target < round {
                if retain_descendants {
                    continue;
                }
                if ctx.get_pinned_block(round)?.is_some() {
                    return Err(ProcessNotarizedBlockError::RoundInvariant {
                        source: RoundInvariantError::PinnedMismatch,
                    })
                    .context(TxSnafu);
                }
            }
            ctx.delete_notarized_block(round)?;
        }
        for response in history {
            self.insert_notarized_block(ctx, response.block, response.payload)?;
        }
        Ok(())
    }

    fn insert_notarized_block(
        &self,
        ctx: &WriteTransactionCtx,
        block: Notarized<BlockHeader>,
        payload: BlockPayloadRaw,
    ) -> Result<(), DbTxError<ProcessNotarizedBlockError>> {
        let outcome = ctx.insert_notarized_block(block.round, block.inner, Some(&payload))?;
        debug_assert_eq!(outcome, InsertOutcome::Inserted);
        let block_round = block.round;

        // Record notarization timestamp
        self.record_ts_round_notarized(ctx, block_round);

        for (peer_idx, sig) in block.sigs {
            ctx.insert_block_vote(
                block_round,
                peer_idx,
                Signed {
                    inner: block.inner,
                    sig,
                },
            )?;
        }
        ctx.archive_notarized_block(block.inner)?;
        self.notify_new_votes(ctx);
        Ok(())
    }

    fn verify_block(
        &self,
        ctx: &impl ConsensusReadDbOps,
        block: &Notarized<BlockHeader>,
        payload: &BlockPayloadRaw,
    ) -> Result<(), DbTxError<ProcessNotarizedBlockError>> {
        if !ctx.is_round_authenticated(block.round)? {
            return UnauthenticatedRoundSnafu.fail().context(TxSnafu);
        }
        let params = ctx.get_consensus_params(block.round)?;
        if block
            .sigs
            .keys()
            .any(|idx| idx.as_usize() >= params.peers.len())
        {
            return Err(InvalidNotarizationError::NotEnoughSignatures)
                .context(InvalidSignaturesSnafu)
                .context(TxSnafu);
        }
        block
            .verify_sigs(self.federation_id, &params)
            .context(InvalidSignaturesSnafu)
            .context(TxSnafu)?;
        block
            .verify_with_content(params.hash(), params.len(), payload)
            .context(InvalidNotarizedContentSnafu)
            .context(TxSnafu)?;
        Ok(())
    }
}
