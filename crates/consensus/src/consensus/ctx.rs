use bfte_consensus_core::Signature;
use bfte_consensus_core::block::{
    BlockHash, BlockHeader, BlockPayloadHash, BlockPayloadRaw, BlockRound,
};
use bfte_consensus_core::consensus_params::{ConsensusParams, ConsensusParamsHash};
use bfte_consensus_core::peer::{PeerIdx, PeerPubkey};
use bfte_consensus_core::signed::{Notarized, Signed};
use bfte_consensus_core::vote::SignedVote;
use bfte_db::ctx::WriteTransactionCtx;
use bfte_db::error::DbResult;
use redb_bincode::ReadTransaction;

use crate::tables;
use crate::vote_set::VoteSet;

pub(crate) trait ConsensusReadDbOps {
    fn get_application_frontier(&self) -> DbResult<BlockRound>;
    fn is_round_authenticated(&self, round: BlockRound) -> DbResult<bool> {
        Ok(round
            < self
                .get_application_frontier()?
                .checked_add(ConsensusParams::CONSENSUS_PARAMS_CORE_APPLY_DELAY_BASE)
                .unwrap_or(BlockRound::MAX))
    }
    fn get_current_round(&self) -> DbResult<BlockRound>;
    fn get_consensus_params(&self, round: BlockRound) -> DbResult<ConsensusParams> {
        Ok(self
            .get_consensus_params_opt(round)?
            .expect("Initialized consensus database must set consensus params for round 0"))
    }
    fn has_pending_consensus_params_change(&self, round: BlockRound) -> DbResult<bool>;
    fn get_consensus_params_opt(&self, round: BlockRound) -> DbResult<Option<ConsensusParams>>;
    fn get_finality_consensus(&self) -> DbResult<Option<BlockRound>>;

    fn get_vote_dummy(&self, round: BlockRound, peer_idx: PeerIdx) -> DbResult<Option<Signature>>;
    fn get_vote_block(
        &self,
        round: BlockRound,
        peer_idx: PeerIdx,
    ) -> DbResult<Option<Signed<BlockHeader>>>;

    fn get_block_payload(
        &self,
        payload_hash: BlockPayloadHash,
    ) -> DbResult<Option<BlockPayloadRaw>>;
    fn get_finality_vote(&self, peer_pubkey: PeerPubkey) -> DbResult<Option<BlockRound>>;
    fn get_peers_with_proposal_votes(&self, round: BlockRound) -> DbResult<VoteSet>;
    fn get_peers_with_dummy_votes(&self, round: BlockRound) -> DbResult<VoteSet>;
    fn get_proposal(&self, round: BlockRound) -> DbResult<Option<BlockHeader>>;
    fn has_notarized_non_dummy_block(&self, round: BlockRound) -> DbResult<bool>;
    fn get_num_votes_dummy(&self, round: BlockRound) -> DbResult<usize>;
    fn get_num_votes_proposal(&self, round: BlockRound) -> DbResult<usize>;
    fn get_votes_dummy(&self, round: BlockRound) -> DbResult<Vec<(PeerIdx, Signature)>>;
    fn get_votes_proposal(&self, round: BlockRound) -> DbResult<Vec<(PeerIdx, Signature)>>;
    fn get_prev_notarized_block(&self, round: BlockRound) -> DbResult<Option<BlockHeader>>;
    fn get_next_notarized_block(&self, round: BlockRound) -> DbResult<Option<BlockHeader>>;
    fn get_notarized_block(&self, round: BlockRound) -> DbResult<Option<BlockHeader>>;
    fn get_pinned_block(&self, round: BlockRound) -> DbResult<Option<BlockHash>>;
}

pub(crate) trait ConsensusWriteDbOps {
    fn archive_notarized_block(&self, block: BlockHeader) -> DbResult<()>;
    fn insert_consensus_params(
        &self,
        round: BlockRound,
        params: &ConsensusParams,
    ) -> DbResult<InsertOutcome<ConsensusParamsHash>>;
    /// Insert block and its payload if not already there
    ///
    /// Also scan all matching proposal votes and retain only ones that match
    /// the new block.
    fn insert_block_proposal(
        &self,
        round: BlockRound,
        block: BlockHeader,
        payload: &BlockPayloadRaw,
    ) -> DbResult<InsertOutcome<BlockHeader>>;

    fn insert_notarized_block(
        &self,
        round: BlockRound,
        block: BlockHeader,
        payload: Option<&BlockPayloadRaw>,
    ) -> DbResult<InsertOutcome<BlockHeader>>;

    fn insert_pinned_block(
        &self,
        round: BlockRound,
        hash: BlockHash,
    ) -> DbResult<InsertOutcome<BlockHash>>;

    fn update_finality_consensus(&self, round: BlockRound) -> DbResult<Option<BlockRound>>;
    fn prune_dummy_votes(&self, round: BlockRound) -> DbResult<()>;

    /// Delete a block at a given round
    fn delete_notarized_block(&self, round: BlockRound) -> DbResult<()>;

    fn insert_dummy_vote(
        &self,
        round: BlockRound,
        peerd_idx: PeerIdx,
        vote: Signature,
    ) -> DbResult<InsertOutcome<Signature>>;
    fn insert_block_vote(
        &self,
        round: BlockRound,
        peerd_idx: PeerIdx,
        vote: SignedVote,
    ) -> DbResult<InsertOutcome<SignedVote>>;
    fn set_current_round(&self, round: BlockRound) -> DbResult<()>;
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum InsertOutcome<T> {
    Inserted,
    AlreadyPresent(T),
}

impl<T> InsertOutcome<T> {
    pub(crate) fn map<O>(self, f: impl FnOnce(T) -> O) -> InsertOutcome<O> {
        match self {
            InsertOutcome::Inserted => InsertOutcome::Inserted,
            InsertOutcome::AlreadyPresent(t) => InsertOutcome::AlreadyPresent((f)(t)),
        }
    }
}

macro_rules! impl_consensus_read_db_ops {
    ($t:ty) => {
        impl ConsensusReadDbOps for $t {
            fn get_application_frontier(&self) -> DbResult<BlockRound> {
                Ok(self
                    .open_table(&tables::cons_application_frontier::TABLE)?
                    .get(&())?
                    .map(|v| v.value())
                    .unwrap_or_default())
            }
            fn get_current_round(&self) -> DbResult<BlockRound> {
                let tbl = self.open_table(&tables::cons_current_round::TABLE)?;

                Ok(tbl.get(&())?.map(|g| g.value()).unwrap_or_default())
            }

            fn get_vote_dummy(
                &self,
                round: BlockRound,
                peer_idx: PeerIdx,
            ) -> DbResult<Option<Signature>> {
                let tbl = self.open_table(&tables::cons_votes_dummy::TABLE)?;

                Ok(tbl.get(&(round, peer_idx))?.map(|g| g.value()))
            }
            fn get_vote_block(
                &self,
                round: BlockRound,
                peer_idx: PeerIdx,
            ) -> DbResult<Option<Signed<BlockHeader>>> {
                let tbl = self.open_table(&tables::cons_votes_block::TABLE)?;

                Ok(tbl.get(&(round, peer_idx))?.map(|g| g.value()))
            }

            fn get_peers_with_proposal_votes(&self, round: BlockRound) -> DbResult<VoteSet> {
                let mut vote_set = VoteSet::ZERO;

                let tbl_votes_block = self.open_table(&tables::cons_votes_block::TABLE)?;

                for res in tbl_votes_block.range(&(round, PeerIdx::MIN)..=&(round, PeerIdx::MAX))? {
                    let (key, _) = res?;
                    vote_set.insert(key.value().1);
                }

                Ok(vote_set)
            }

            fn get_peers_with_dummy_votes(&self, round: BlockRound) -> DbResult<VoteSet> {
                let mut vote_set = VoteSet::ZERO;

                let tbl_votes_dummy = self.open_table(&tables::cons_votes_dummy::TABLE)?;

                for res in tbl_votes_dummy.range(&(round, PeerIdx::MIN)..=&(round, PeerIdx::MAX))? {
                    let (key, _) = res?;
                    vote_set.insert(key.value().1);
                }
                Ok(vote_set)
            }

            fn get_consensus_params_opt(
                &self,
                round: BlockRound,
            ) -> DbResult<Option<ConsensusParams>> {
                let Some(hash) = self
                    .open_table(&tables::cons_params_schedule::TABLE)?
                    .range(..=round)?
                    .next_back()
                    .transpose()?
                    .map(|g| g.1.value())
                else {
                    return Ok(None);
                };

                let params = self
                    .open_table(&tables::cons_params::TABLE)?
                    .get(&hash)?
                    .map(|g| g.value())
                    .expect("Must always have params for a given hash");

                Ok(Some(params))
            }

            fn has_pending_consensus_params_change(&self, round: BlockRound) -> DbResult<bool> {
                let tbl = self.open_table(&tables::cons_params_schedule::TABLE)?;

                Ok(tbl
                    .range(round.next_expect()..)?
                    .next()
                    .transpose()?
                    .is_some())
            }
            fn get_finality_consensus(&self) -> DbResult<Option<BlockRound>> {
                let tbl = self.open_table(&tables::cons_finality_consensus::TABLE)?;

                Ok(tbl.get(&())?.map(|g| g.value()))
            }

            fn get_finality_vote(&self, peer_pubkey: PeerPubkey) -> DbResult<Option<BlockRound>> {
                let tbl = self.open_table(&tables::cons_finality_cursor::TABLE)?;

                Ok(tbl.get(&peer_pubkey)?.map(|g| g.value()))
            }

            fn get_block_payload(
                &self,
                payload_hash: BlockPayloadHash,
            ) -> DbResult<Option<BlockPayloadRaw>> {
                let tbl = self.open_table(&tables::cons_blocks_payloads::TABLE)?;

                Ok(tbl.get(&payload_hash)?.map(|g| g.value()))
            }

            fn get_proposal(&self, round: BlockRound) -> DbResult<Option<BlockHeader>> {
                let tbl = self.open_table(&tables::cons_blocks_proposals::TABLE)?;
                if let Some(v) = tbl.get(&round)? {
                    let v = v.value();
                    assert_eq!(v.round, round);

                    return Ok(Some(v));
                }

                Ok(None)
            }
            fn has_notarized_non_dummy_block(&self, round: BlockRound) -> DbResult<bool> {
                let tbl = self.open_table(&tables::cons_blocks_notarized::TABLE)?;
                if tbl.get(&round)?.is_some() {
                    return Ok(true);
                }

                Ok(false)
            }

            fn get_notarized_block(&self, round: BlockRound) -> DbResult<Option<BlockHeader>> {
                let tbl_blocks = self.open_table(&tables::cons_blocks_notarized::TABLE)?;

                Ok(tbl_blocks.get(&round)?.map(|v| v.value()))
            }

            fn get_pinned_block(&self, round: BlockRound) -> DbResult<Option<BlockHash>> {
                let tbl = self.open_table(&tables::cons_blocks_pinned::TABLE)?;

                Ok(tbl.get(&round)?.map(|v| v.value()))
            }

            fn get_prev_notarized_block(&self, round: BlockRound) -> DbResult<Option<BlockHeader>> {
                let tbl_blocks = self.open_table(&tables::cons_blocks_notarized::TABLE)?;

                Ok(tbl_blocks
                    .range(..round)?
                    .next_back()
                    .transpose()?
                    .map(|(_k, v)| v.value()))
            }

            fn get_next_notarized_block(&self, round: BlockRound) -> DbResult<Option<BlockHeader>> {
                let tbl_blocks = self.open_table(&tables::cons_blocks_notarized::TABLE)?;

                Ok(tbl_blocks
                    .range(round..)?
                    .next()
                    .transpose()?
                    .map(|(_k, v)| v.value()))
            }

            fn get_num_votes_dummy(&self, round: BlockRound) -> DbResult<usize> {
                let tbl = self.open_table(&tables::cons_votes_dummy::TABLE)?;

                Ok(tbl
                    .range(&(round, PeerIdx::MIN)..=&(round, PeerIdx::MAX))?
                    .try_fold(0usize, |n, row| row.map(|_| n + 1))?)
            }

            fn get_num_votes_proposal(&self, round: BlockRound) -> DbResult<usize> {
                let tbl = self.open_table(&tables::cons_votes_block::TABLE)?;

                Ok(tbl
                    .range(&(round, PeerIdx::MIN)..=&(round, PeerIdx::MAX))?
                    .try_fold(0usize, |n, row| row.map(|_| n + 1))?)
            }

            fn get_votes_dummy(&self, round: BlockRound) -> DbResult<Vec<(PeerIdx, Signature)>> {
                let mut sigs = vec![];
                let tbl = self.open_table(&tables::cons_votes_dummy::TABLE)?;

                for kv in tbl.range(&(round, PeerIdx::MIN)..=&(round, PeerIdx::MAX))? {
                    let (k, v) = kv?;

                    sigs.push((k.value().1, v.value()));
                }

                Ok(sigs)
            }

            fn get_votes_proposal(&self, round: BlockRound) -> DbResult<Vec<(PeerIdx, Signature)>> {
                let mut sigs = vec![];
                let tbl = self.open_table(&tables::cons_votes_block::TABLE)?;

                for kv in tbl.range(&(round, PeerIdx::MIN)..=&(round, PeerIdx::MAX))? {
                    let (k, v) = kv?;

                    sigs.push((k.value().1, v.value().sig));
                }

                Ok(sigs)
            }
        }
    };
}

impl_consensus_read_db_ops!(ReadTransaction);

impl_consensus_read_db_ops!(WriteTransactionCtx);

impl ConsensusWriteDbOps for WriteTransactionCtx {
    fn archive_notarized_block(&self, block: BlockHeader) -> DbResult<()> {
        let certified = Notarized::new(block, self.get_votes_proposal(block.round)?);
        self.open_table(&tables::cons_history_archive::TABLE)?
            .insert(&block.hash(), &certified)?;
        self.open_table(&tables::cons_history_rounds::TABLE)?
            .insert(&block.round, &block.hash())?;
        Ok(())
    }
    fn insert_consensus_params(
        &self,
        round: BlockRound,
        params: &ConsensusParams,
    ) -> DbResult<InsertOutcome<ConsensusParamsHash>> {
        let mut tbl_schedule = self.open_table(&tables::cons_params_schedule::TABLE)?;
        let mut tbl = self.open_table(&tables::cons_params::TABLE)?;

        let hash = params.hash();

        tbl.insert(&hash, params)?;
        if let Some(existing) = tbl_schedule.insert(&round, &hash)?.map(|v| v.value()) {
            return Ok(InsertOutcome::AlreadyPresent(existing));
        }
        Ok(InsertOutcome::Inserted)
    }

    fn insert_block_proposal(
        &self,
        round: BlockRound,
        block: BlockHeader,
        payload: &BlockPayloadRaw,
    ) -> DbResult<InsertOutcome<BlockHeader>> {
        assert_eq!(block.round, round);
        debug_assert!(block.payload_hash == payload.hash() && block.payload_len == payload.len());

        let mut tbl_blocks = self.open_table(&tables::cons_blocks_proposals::TABLE)?;
        if let Some(existing) = tbl_blocks.get(&round)?.map(|x| x.value()) {
            // We already inserted this block before
            return Ok(InsertOutcome::AlreadyPresent(existing));
        }

        tbl_blocks.insert(&round, &block)?;

        let mut tbl_blocks_payloads = self.open_table(&tables::cons_blocks_payloads::TABLE)?;
        tbl_blocks_payloads.insert(&block.payload_hash, payload)?;

        let mut tbl_votes_blocks = self.open_table(&tables::cons_votes_block::TABLE)?;

        // Delete any votes that were for a block different than this one
        //
        // This is because we optimistically collect proposal votes even before
        // we have the proposal itself, so once we receive the proposal, we need
        // to throw away any sigs that were incorrect.
        tbl_votes_blocks.retain_in(&(round, PeerIdx::MIN)..&(round, PeerIdx::MAX), |_, vote| {
            vote.inner == block
        })?;

        Ok(InsertOutcome::Inserted)
    }

    fn update_finality_consensus(&self, round: BlockRound) -> DbResult<Option<BlockRound>> {
        let mut tbl = self.open_table(&tables::cons_finality_consensus::TABLE)?;
        let prev = tbl.get(&())?.map(|x| x.value());
        tbl.insert(&(), &round)?;

        Ok(prev)
    }

    fn prune_dummy_votes(&self, round: BlockRound) -> DbResult<()> {
        let mut tbl = self.open_table(&tables::cons_votes_dummy::TABLE)?;

        tbl.retain_in(
            &(BlockRound::MIN, PeerIdx::MIN)..&(round, PeerIdx::MIN),
            |_, _| false,
        )?;

        Ok(())
    }

    fn insert_notarized_block(
        &self,
        round: BlockRound,
        block: BlockHeader,
        payload: Option<&BlockPayloadRaw>,
    ) -> DbResult<InsertOutcome<BlockHeader>> {
        assert_eq!(block.round, round);
        debug_assert!(
            payload.is_none_or(|payload| block.payload_hash == payload.hash()
                && block.payload_len == payload.len())
        );
        assert!(!block.is_dummy());
        let mut tbl_blocks = self.open_table(&tables::cons_blocks_notarized::TABLE)?;
        if let Some(existing) = tbl_blocks.get(&round)?.map(|x| x.value()) {
            // We already inserted this block before, and since it is notarized,
            // it has to be the same one.
            debug_assert_eq!(existing, block);
            return Ok(InsertOutcome::AlreadyPresent(existing));
        }
        tbl_blocks.insert(&round, &block)?;

        if let Some(payload) = payload {
            let mut tbl_blocks_payloads = self.open_table(&tables::cons_blocks_payloads::TABLE)?;
            tbl_blocks_payloads.insert(&block.payload_hash, payload)?;
        }

        let mut tbl_votes_blocks = self.open_table(&tables::cons_votes_block::TABLE)?;

        // Delete any votes that were for a block different than this one
        //
        // The proposal, or even votes collected before it might have been for a
        // different block.
        tbl_votes_blocks.retain_in(&(round, PeerIdx::MIN)..&(round, PeerIdx::MAX), |_, vote| {
            vote.inner == block
        })?;

        Ok(InsertOutcome::Inserted)
    }

    fn insert_pinned_block(
        &self,
        round: BlockRound,
        hash: BlockHash,
    ) -> DbResult<InsertOutcome<BlockHash>> {
        let mut tbl = self.open_table(&tables::cons_blocks_pinned::TABLE)?;

        if let Some(existing) = tbl.insert(&round, &hash)?.map(|v| v.value()) {
            return Ok(InsertOutcome::AlreadyPresent(existing));
        }
        Ok(InsertOutcome::Inserted)
    }

    fn delete_notarized_block(&self, round: BlockRound) -> DbResult<()> {
        assert!(
            self.get_finality_consensus()?.unwrap_or_default() <= round,
            "attempt to remove an activated finalized prefix"
        );
        let mut tbl_blocks = self.open_table(&tables::cons_blocks_notarized::TABLE)?;

        tbl_blocks.remove(&round)?;
        // Note: we never remove payloads, they can just hang around, it's fine.

        Ok(())
    }

    fn insert_dummy_vote(
        &self,
        round: BlockRound,
        peerd_idx: PeerIdx,
        vote: Signature,
    ) -> DbResult<InsertOutcome<Signature>> {
        let mut tbl = self.open_table(&tables::cons_votes_dummy::TABLE)?;

        if let Some(existing) = tbl.insert(&(round, peerd_idx), &vote)?.map(|v| v.value()) {
            return Ok(InsertOutcome::AlreadyPresent(existing));
        }
        Ok(InsertOutcome::Inserted)
    }

    fn insert_block_vote(
        &self,
        round: BlockRound,
        peerd_idx: PeerIdx,
        vote: SignedVote,
    ) -> DbResult<InsertOutcome<SignedVote>> {
        let mut tbl = self.open_table(&tables::cons_votes_block::TABLE)?;

        if let Some(existing) = tbl.insert(&(round, peerd_idx), &vote)?.map(|v| v.value()) {
            return Ok(InsertOutcome::AlreadyPresent(existing));
        }
        Ok(InsertOutcome::Inserted)
    }

    fn set_current_round(&self, round: BlockRound) -> DbResult<()> {
        let mut tbl = self.open_table(&tables::cons_current_round::TABLE)?;
        tbl.insert(&(), &round)?;
        Ok(())
    }
}
