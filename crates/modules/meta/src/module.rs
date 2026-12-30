use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::citem::{CItemRaw, InputRaw, OutputRaw};
use bfte_consensus_core::num_peers::ToNumPeers;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::error::TxSnafu;
use bfte_module::effect::{CItemEffect, EffectKindExt, ModuleCItemEffect};
use bfte_module::module::IModule;
use bfte_module::module::db::{
    DbResult, DbTxResult, ModuleDatabase, ModuleReadableTransaction, ModuleWriteTransactionCtx,
};
use bfte_module_consensus_ctrl::effects::RemovePeerEffect;
use bfte_util_db::redb_bincode::ReadableTable as _;
use bfte_util_error::{Whatever, WhateverResult};
use convi::CastFrom as _;
use snafu::{OptionExt as _, ResultExt as _};
use tokio::sync::watch;
use tracing::info;

use crate::citem::MetaCitem;
use crate::effects::KeyValueConsensusEffect;
use crate::value_digest::ValueDigest;
use crate::{LOG_TARGET, tables};

pub struct MetaModule {
    #[allow(dead_code)]
    pub(crate) version: ConsensusVersion,
    pub(crate) db: ModuleDatabase,
    #[allow(dead_code)]
    pub(crate) peer_pubkey: PeerPubkey,
    pub(crate) propose_citems_tx: watch::Sender<Vec<CItemRaw>>,
}

impl MetaModule {
    /// Load pending work from the initialized module tables before serving
    /// subscribers.
    pub async fn new(
        version: ConsensusVersion,
        db: ModuleDatabase,
        peer_pubkey: PeerPubkey,
    ) -> Self {
        let initial = db
            .read_with_expect(|tx| Self::proposals(tx, peer_pubkey))
            .await;
        let (propose_citems_tx, _) = watch::channel(initial);
        Self {
            version,
            db,
            peer_pubkey,
            propose_citems_tx,
        }
    }

    pub(crate) fn init_db_tx(
        dbtx: &ModuleWriteTransactionCtx,
        new_version: ConsensusVersion,
    ) -> DbResult<()> {
        dbtx.open_table(&tables::consensus_values::TABLE)?;
        dbtx.open_table(&tables::key_value_votes::TABLE)?;
        dbtx.open_table(&tables::pending_proposals::TABLE)?;

        {
            let mut tbl = dbtx.open_table(&tables::self_version::TABLE)?;

            if let Some(prev_version) = tbl.get(&())?.map(|v| v.value()) {
                if prev_version != new_version {
                    info!(target: LOG_TARGET, %prev_version, %new_version, "Version upgrade");
                    // Potential db migrations go here
                }
            }
            tbl.insert(&(), &new_version)?;
        }
        Ok(())
    }
    /// Get current agreed consensus values
    pub async fn get_consensus_values(&self) -> BTreeMap<u8, Arc<[u8]>> {
        self.db
            .read_with_expect(|dbtx| {
                let tbl = dbtx.open_table(&tables::consensus_values::TABLE)?;
                tbl.range(..)?
                    .map(|kv| {
                        let (key, value) = kv?;
                        Ok((key.value(), value.value()))
                    })
                    .collect()
            })
            .await
    }

    /// Get current votes for a specific key
    pub async fn get_votes_for_key(&self, key: u8) -> BTreeMap<PeerPubkey, Arc<[u8]>> {
        self.db
            .read_with_expect(|dbtx| {
                let tbl = dbtx.open_table(&tables::key_value_votes::TABLE)?;
                tbl.range((key, PeerPubkey::ZERO)..=(key, PeerPubkey::MAX))?
                    .map(|kv| {
                        let (key_voter, value) = kv?;
                        let (_, voter) = key_voter.value();
                        Ok((voter, value.value()))
                    })
                    .collect()
            })
            .await
    }

    /// Check the full value-bearing proposal, even if a compact approval could
    /// currently be used. This leaves pending state unchanged.
    pub fn check_proposed_value(
        key: u8,
        value: &Arc<[u8]>,
    ) -> Result<(), bfte_consensus_core::proposal::ProposalItemTooLarge> {
        bfte_consensus_core::proposal::check_module_citem(
            &MetaCitem::ProposeValue {
                key,
                value: value.clone(),
            }
            .encode_to_raw(),
        )
    }

    /// Propose a value for a key
    pub async fn propose_key_value(&self, key: u8, value: Arc<[u8]>) -> WhateverResult<()> {
        Self::check_proposed_value(key, &value)
            .whatever_context("Meta value cannot fit in a block")?;
        self.db
            .write_with_expect(|dbtx| {
                let mut tbl = dbtx.open_table(&tables::pending_proposals::TABLE)?;
                tbl.insert(&key, &value)?;
                drop(tbl);
                self.publish_on_commit(dbtx)
            })
            .await;
        Ok(())
    }

    /// Return locally requested values, including legacy values too large to
    /// propose. Replacing a key through `propose_key_value` keeps it
    /// actionable.
    pub async fn get_pending_proposals(&self) -> BTreeMap<u8, Arc<[u8]>> {
        self.db
            .read_with_expect(|dbtx| {
                dbtx.open_table(&tables::pending_proposals::TABLE)?
                    .range(..)?
                    .map(|entry| {
                        let (key, value) = entry?;
                        Ok((key.value(), value.value()))
                    })
                    .collect()
            })
            .await
    }

    fn publish_on_commit(&self, dbtx: &ModuleWriteTransactionCtx) -> DbResult<()> {
        let proposals = Self::proposals(dbtx, self.peer_pubkey)?;
        let tx = self.propose_citems_tx.clone();
        dbtx.on_commit(move || {
            tx.send_replace(proposals);
        });
        Ok(())
    }

    fn proposals<'dbtx>(
        dbtx: &impl ModuleReadableTransaction<'dbtx>,
        peer_pubkey: PeerPubkey,
    ) -> DbResult<Vec<CItemRaw>> {
        let mut proposals = vec![];

        // Get pending proposals
        let pending_tbl = dbtx.open_table(&tables::pending_proposals::TABLE)?;
        let votes_tbl = dbtx.open_table(&tables::key_value_votes::TABLE)?;

        for kv in pending_tbl.range(..)? {
            let (key, value) = kv?;
            let key = key.value();
            let value = value.value();

            // Check if we already have the same vote for this key
            let should_propose = match votes_tbl.get(&(key, peer_pubkey))? {
                Some(existing_vote) => existing_vote.value() != value,
                None => true, // No existing vote, so we should propose
            };

            if should_propose {
                // Check if any other peer already voted for the same value
                let mut found_matching_peer = None;
                for vote_kv in votes_tbl.range((key, PeerPubkey::ZERO)..=(key, PeerPubkey::MAX))? {
                    let (key_and_peer, vote_value) = vote_kv?;
                    let (vote_key, vote_peer) = key_and_peer.value();
                    assert_eq!(key, vote_key);
                    let vote_value = vote_value.value();
                    if vote_value == value {
                        found_matching_peer = Some(vote_peer);
                        break;
                    }
                }

                let citem = if let Some(matching_peer) = found_matching_peer {
                    // Approve existing vote instead of proposing the same value
                    // again
                    MetaCitem::ApproveVote {
                        key,
                        peer_pubkey: matching_peer,
                        value_digest: ValueDigest::of(&value),
                    }
                } else {
                    // No matching vote found, propose the value
                    MetaCitem::ProposeValue { key, value }
                };

                proposals.push(citem.encode_to_raw());
            }
        }

        Ok(proposals)
    }

    fn process_citem_vote_key_value(
        &self,
        dbtx: &ModuleWriteTransactionCtx,
        voter_pubkey: PeerPubkey,
        peer_set: &PeerSet,
        key: u8,
        value: Arc<[u8]>,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        let mut effects = vec![];

        // Open the votes table
        let mut votes_tbl = dbtx.open_table(&tables::key_value_votes::TABLE)?;

        // Check if this vote creates a change
        let existing_vote = votes_tbl.get(&(key, voter_pubkey))?.map(|v| v.value());

        if existing_vote.as_ref() == Some(&value) {
            // Vote already recorded, no change needed
            return Ok(vec![]);
        }

        // Record the vote
        votes_tbl.insert(&(key, voter_pubkey), &value)?;

        // Count votes for this specific value from peers in the current peer
        // set
        let mut vote_count = 0;
        for kv in votes_tbl.range((key, PeerPubkey::ZERO)..=(key, PeerPubkey::MAX))? {
            let (key_and_peer, vote_value) = kv?;

            let (_, voter) = key_and_peer.value();
            if vote_value.value() == value && peer_set.contains(&voter) {
                vote_count += 1;
            }
        }

        // Check if we've reached threshold
        let threshold = peer_set.to_num_peers().threshold();
        if vote_count >= threshold {
            self.settle(dbtx, &mut votes_tbl, key, &value)?;
            // Emit consensus effect
            effects.push((KeyValueConsensusEffect { key, value }).encode());
        }

        Ok(effects)
    }

    fn settle(
        &self,
        dbtx: &ModuleWriteTransactionCtx,
        votes: &mut tables::key_value_votes::Table<'_>,
        key: u8,
        value: &Arc<[u8]>,
    ) -> DbResult<()> {
        // An in-flight vote can settle after the user submitted a replacement.
        // Consume matching or already cast requests, not outstanding ones.
        let mut pending = dbtx.open_table(&tables::pending_proposals::TABLE)?;
        let request = pending.get(&key)?.map(|v| v.value());
        if let Some(request) = request {
            let cast = votes.get(&(key, self.peer_pubkey))?.map(|v| v.value());
            if &request == value || cast.as_ref() == Some(&request) {
                pending.remove(&key)?;
            }
        }
        dbtx.open_table(&tables::consensus_values::TABLE)?
            .insert(&key, value)?;
        votes.retain(|(vote_key, _), _| *vote_key != key)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn process_citem_approve_vote(
        &self,
        dbtx: &ModuleWriteTransactionCtx,
        voter_pubkey: PeerPubkey,
        peer_set: &PeerSet,
        key: u8,
        approved_peer: PeerPubkey,
        value_digest: ValueDigest,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        // Look up the value that the approved peer voted for
        let approved_value = dbtx
            .open_table(&tables::key_value_votes::TABLE)?
            .get(&(key, approved_peer))?
            .map(|guard| guard.value());
        match approved_value {
            Some(approved_value) => {
                if ValueDigest::of(&approved_value) != value_digest {
                    return None
                        .whatever_context("Approved value digest mismatch")
                        .context(TxSnafu);
                }
                // Cast our vote for the same value as the approved peer
                self.process_citem_vote_key_value(dbtx, voter_pubkey, peer_set, key, approved_value)
            }
            None => {
                // The approved peer hasn't voted for this key, which is invalid
                None.whatever_context("Invalid peer_pubkey")
                    .context(TxSnafu)?
            }
        }
    }

    /// Recheck all existing votes to see if any can now reach consensus with
    /// the updated peer set
    fn recheck_consensus_after_peer_removal(
        &self,
        dbtx: &ModuleWriteTransactionCtx,
        peer_set: &PeerSet,
    ) -> DbTxResult<(), Whatever> {
        let mut votes_tbl = dbtx.open_table(&tables::key_value_votes::TABLE)?;
        if !peer_set.contains(&self.peer_pubkey) {
            // Pruning our vote must not reactivate an already cast request.
            let mut pending = dbtx.open_table(&tables::pending_proposals::TABLE)?;
            for entry in votes_tbl.range(..)? {
                let (key_peer, value) = entry?;
                let (key, voter) = key_peer.value();
                if voter == self.peer_pubkey
                    && pending
                        .get(&key)?
                        .is_some_and(|v| v.value() == value.value())
                {
                    pending.remove(&key)?;
                }
            }
        }
        votes_tbl.retain(|(_, voter), _| peer_set.contains(voter))?;

        // Collect all unique keys that have votes
        let mut keys_with_votes = std::collections::BTreeSet::new();
        for kv in votes_tbl.range(..)? {
            let (key_and_peer, _) = kv?;
            let (key, _) = key_and_peer.value();
            keys_with_votes.insert(key);
        }

        // For each key, check if any value can now reach consensus
        for key in keys_with_votes {
            // Count votes for each value from current peer set members
            let mut value_counts: BTreeMap<Arc<[u8]>, u32> = BTreeMap::new();
            for kv in votes_tbl.range((key, PeerPubkey::ZERO)..=(key, PeerPubkey::MAX))? {
                let (_, value) = kv?;
                *value_counts.entry(value.value()).or_insert(0) += 1;
            }

            // Check if any value has reached threshold
            let threshold = peer_set.to_num_peers().threshold();
            for (value, count) in value_counts {
                if usize::cast_from(count) >= threshold {
                    self.settle(dbtx, &mut votes_tbl, key, &value)?;

                    // Note: We don't emit KeyValueConsensusEffect here because
                    // process_effects is not designed to emit effects. The
                    // consensus is recorded in the database and can be observed
                    // through get_consensus_values().

                    break; // Only one value can reach consensus per key
                }
            }
        }

        Ok(())
    }
}

#[async_trait]
impl IModule for MetaModule {
    async fn propose_citems_rx(&self) -> Option<watch::Receiver<Vec<CItemRaw>>> {
        Some(self.propose_citems_tx.subscribe())
    }

    fn process_citem(
        &self,
        dbtx: &ModuleWriteTransactionCtx,
        _round: BlockRound,
        peer_pubkey: PeerPubkey,
        peer_set: &PeerSet,
        citem: &CItemRaw,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        assert!(peer_set.contains(&peer_pubkey));
        let citem = MetaCitem::decode_from_raw(citem).context(TxSnafu)?;

        let res = match citem {
            MetaCitem::ProposeValue { key, value } => {
                self.process_citem_vote_key_value(dbtx, peer_pubkey, peer_set, key, value)
            }
            MetaCitem::ApproveVote {
                key,
                peer_pubkey: approved_peer,
                value_digest,
            } => self.process_citem_approve_vote(
                dbtx,
                peer_pubkey,
                peer_set,
                key,
                approved_peer,
                value_digest,
            ),
        }?;

        self.publish_on_commit(dbtx)?;
        Ok(res)
    }

    fn process_input(
        &self,
        _dbtx: &ModuleWriteTransactionCtx,
        _input: &InputRaw,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        None.whatever_context("Meta module does not support any inputs")
            .context(TxSnafu)?
    }

    fn process_output(
        &self,
        _dbtx: &ModuleWriteTransactionCtx,
        _output: &OutputRaw,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        None.whatever_context("Meta module does not support any outputs")
            .context(TxSnafu)?
    }

    fn process_effects(
        &self,
        dbtx: &ModuleWriteTransactionCtx,
        peer_set: &PeerSet,
        effects: &[ModuleCItemEffect],
    ) -> DbTxResult<(), Whatever> {
        if effects.iter().any(|effect| {
            effect.module_kind() == bfte_module_consensus_ctrl::KIND
                && RemovePeerEffect::matches(effect.inner())
        }) {
            self.recheck_consensus_after_peer_removal(dbtx, peer_set)?;
            self.publish_on_commit(dbtx)?;
        }

        Ok(())
    }
}
