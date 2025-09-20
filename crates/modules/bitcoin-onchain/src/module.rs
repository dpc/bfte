use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use backon::{FibonacciBuilder, Retryable as _};
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::citem::{CItemRaw, InputRaw, OutputRaw};
use bfte_consensus_core::num_peers::ToNumPeers;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::error::TxSnafu;
use bfte_module::effect::{CItemEffect, ModuleCItemEffect};
use bfte_module::module::IModule;
use bfte_module::module::db::{
    DbResult, DbTxResult, ModuleDatabase, ModuleReadableTransaction, ModuleWriteTransactionCtx,
};
use bfte_module_bitcoin_bitcoind::Bitcoind;
use bfte_util_db::redb_bincode::ReadableTable as _;
use bfte_util_error::fmt::FmtCompact;
use bfte_util_error::{Whatever, WhateverResult};
use n0_future::task::AbortOnDropHandle;
use snafu::{OptionExt as _, ResultExt as _};
use tokio::sync::watch;
use tokio::time::interval;
use tracing::{debug, info, warn};

use crate::citem::BitcoinOnchainCitem;
use crate::{BitcoinBlockHash, BitcoinHeight, LOG_TARGET, tables};

const BITCOIND_BACKOFF: FibonacciBuilder = FibonacciBuilder::new()
    .with_jitter()
    .without_max_times()
    .with_max_delay(Duration::from_secs(60));

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    bincode::Encode,
    bincode::Decode,
)]
pub struct BlockHeightHash {
    pub height: BitcoinHeight,
    pub hash: BitcoinBlockHash,
}

impl BlockHeightHash {
    pub fn new(height: BitcoinHeight, hash: BitcoinBlockHash) -> Self {
        Self { height, hash }
    }
}

type SharedBlockState = Arc<Mutex<Option<BlockHeightHash>>>;

pub struct BitcoinOnchainModule {
    #[allow(dead_code)]
    pub(crate) version: ConsensusVersion,
    pub(crate) db: ModuleDatabase,
    pub(crate) peer_pubkey: PeerPubkey,
    pub(crate) bitcoind: Arc<dyn Bitcoind + Send + Sync>,
    pub(crate) propose_citems_rx: watch::Receiver<Vec<CItemRaw>>,
    pub(crate) propose_citems_tx: watch::Sender<Vec<CItemRaw>>,
    pub(crate) blockchain_task: Option<AbortOnDropHandle<()>>,
    /// Background task updates this value periodically
    pub(crate) latest_block_state: SharedBlockState,
}

impl BitcoinOnchainModule {
    pub fn new(
        version: ConsensusVersion,
        db: ModuleDatabase,
        peer_pubkey: PeerPubkey,
        bitcoind: Arc<dyn Bitcoind + Send + Sync>,
    ) -> Self {
        let (propose_citems_tx, propose_citems_rx) = watch::channel(vec![]);
        let latest_block_state = Arc::new(Mutex::new(None));
        Self {
            version,
            db,
            peer_pubkey,
            bitcoind,
            propose_citems_rx,
            propose_citems_tx,
            blockchain_task: None,
            latest_block_state,
        }
    }

    pub(crate) fn init_db_tx(
        dbtx: &ModuleWriteTransactionCtx,
        new_version: ConsensusVersion,
    ) -> DbResult<()> {
        dbtx.open_table(&tables::blocks_votes::TABLE)?;
        dbtx.open_table(&tables::pending_block_proposals::TABLE)?;
        dbtx.open_table(&tables::consensus_blocks::TABLE)?;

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

    /// Start the background task to monitor Bitcoin blockchain
    pub fn start_blockchain_monitoring(&mut self) {
        // Clone the necessary components for the background task
        let bitcoind = self.bitcoind.clone();
        let latest_block_state = self.latest_block_state.clone();

        let task = AbortOnDropHandle::new(tokio::spawn(async move {
            Self::blockchain_monitoring_task(bitcoind, latest_block_state).await;
        }));

        self.blockchain_task = Some(task);
    }

    /// Background task to monitor Bitcoin blockchain
    async fn blockchain_monitoring_task(
        bitcoind: Arc<dyn Bitcoind + Send + Sync>,
        latest_block_state: SharedBlockState,
    ) {
        let mut interval = interval(Duration::from_secs(10));

        loop {
            interval.tick().await;

            match Self::get_current_block_info(&bitcoind).await {
                Ok(block_info) => {
                    // Update the shared latest block state
                    {
                        let mut state = latest_block_state.lock().expect("Mutex poisoned");
                        *state = Some(block_info);
                    }
                }
                Err(e) => {
                    warn!(target: LOG_TARGET, "Error checking blockchain: {}", e);
                }
            }
        }
    }

    /// Get current blockchain block info
    async fn get_current_block_info(
        bitcoind: &Arc<dyn Bitcoind + Send + Sync>,
    ) -> WhateverResult<BlockHeightHash> {
        // Get current Bitcoin blockchain height with retries
        let current_height = {
            || async {
                bitcoind
                    .get_block_count()
                    .await
                    .whatever_context("Failed to get block count")
            }
        }
        .retry(BITCOIND_BACKOFF)
        .notify(|err: &Whatever, dur: Duration| {
            warn!(target: LOG_TARGET,
                dur_millis = %dur.as_millis(),
                err = %err.fmt_compact(),
                "Retrying get_block_count"
            );
        })
        .await
        .expect("Always retry");

        // Get the hash for the current height with retries
        let current_hash = {
            || async {
                bitcoind
                    .get_block_hash(current_height)
                    .await
                    .whatever_context("Failed to get block hash")
            }
        }
        .retry(BITCOIND_BACKOFF)
        .notify(|err: &Whatever, dur: Duration| {
            warn!(target: LOG_TARGET,
                dur_millis = %dur.as_millis(),
                err = %err.fmt_compact(),
                height = ?current_height,
                "Retrying get_block_hash"
            );
        })
        .await
        .expect("Always retry");

        debug!(target: LOG_TARGET,
            height = ?current_height,
            hash = ?current_hash,
            "Retrieved current Bitcoin block"
        );

        Ok(BlockHeightHash::new(current_height, current_hash))
    }

    /// Get the latest block state from the shared monitoring task
    pub fn get_latest_block_state(&self) -> Option<BlockHeightHash> {
        *self.latest_block_state.lock().expect("Mutex poisoned")
    }

    /// Refresh consensus proposals based on current state
    pub(crate) async fn refresh_consensus_proposals(&self) {
        let proposals = self
            .db
            .read_with_expect(|dbtx| self.refresh_consensus_proposals_dbtx(dbtx))
            .await;

        self.propose_citems_tx.send_replace(proposals);
    }

    /// Refresh consensus proposals in a database transaction
    pub(crate) fn refresh_consensus_proposals_dbtx<'dbtx>(
        &self,
        dbtx: &impl ModuleReadableTransaction<'dbtx>,
    ) -> DbResult<Vec<CItemRaw>> {
        let mut proposals: Vec<CItemRaw> = vec![];

        // Get pending block proposals
        let pending_tbl = dbtx.open_table(&tables::pending_block_proposals::TABLE)?;
        let votes_tbl = dbtx.open_table(&tables::blocks_votes::TABLE)?;

        // Check if we have any pending proposals
        if let Some(pending_proposal) = pending_tbl.get(&())? {
            let pending_block = pending_proposal.value();

            // Check if we already voted for this block
            let should_propose = match votes_tbl.get(&self.peer_pubkey)? {
                Some(existing_vote) => {
                    let existing_block = existing_vote.value();
                    // Only propose if our vote would be different
                    existing_block != pending_block
                }
                None => true, // No existing vote, so we should propose
            };

            if should_propose {
                // Create a VoteBlock CItem
                let citem = BitcoinOnchainCitem::VoteBlock {
                    height: pending_block.height,
                    block_hash: pending_block.hash,
                };
                proposals.push(citem.encode_to_raw());

                debug!(target: LOG_TARGET,
                    height = ?pending_block.height,
                    hash = ?pending_block.hash,
                    "Generated block vote proposal"
                );
            }
        }

        Ok(proposals)
    }

    /// Process a vote for a specific block
    fn process_citem_vote_block(
        &self,
        dbtx: &ModuleWriteTransactionCtx,
        voter_pubkey: PeerPubkey,
        peer_set: &PeerSet,
        height: BitcoinHeight,
        block_hash: BitcoinBlockHash,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        let effects = vec![];

        // Open the votes table
        let mut votes_tbl = dbtx.open_table(&tables::blocks_votes::TABLE)?;

        let block_info = BlockHeightHash::new(height, block_hash);

        // Check if this vote creates a change
        let existing_vote = votes_tbl.get(&voter_pubkey)?.map(|v| v.value());

        if existing_vote.as_ref() == Some(&block_info) {
            // Vote already recorded, no change needed
            return Ok(vec![]);
        }

        // Record the vote
        votes_tbl.insert(&voter_pubkey, &block_info)?;

        // Count votes for this specific block from peers in the current peer set
        let mut vote_count = 0;
        for kv in votes_tbl.range(..)? {
            let (voter, vote_data) = kv?;
            let voter = voter.value();
            let vote_block = vote_data.value();

            if vote_block == block_info && peer_set.contains(&voter) {
                vote_count += 1;
            }
        }

        // Check if we've reached threshold
        let threshold = peer_set.to_num_peers().threshold();
        if threshold <= vote_count {
            // Threshold reached - establish consensus for this block

            // Set the consensus block
            {
                let mut consensus_tbl = dbtx.open_table(&tables::consensus_blocks::TABLE)?;
                consensus_tbl.insert(&height, &block_hash)?;
            }

            // Clear pending proposal for this height if it exists
            {
                let mut pending_tbl = dbtx.open_table(&tables::pending_block_proposals::TABLE)?;
                pending_tbl.remove(&())?;
            }

            // Clear votes for this height since consensus is reached
            {
                let mut votes_tbl = dbtx.open_table(&tables::blocks_votes::TABLE)?;
                // Remove all votes from current peer set members for this specific block
                votes_tbl.retain(|voter, vote_data| {
                    let vote_block = vote_data;
                    // Keep votes that are either:
                    // 1. From peers not in current peer set, OR
                    // 2. For different blocks (height/hash combination)
                    !peer_set.contains(voter) || *vote_block != block_info
                })?;
            }

            info!(target: LOG_TARGET, "Consensus reached for block at height {:?} with hash {:?}", height, block_hash);
        }

        Ok(effects)
    }

    /// Get current consensus blocks
    pub async fn get_consensus_blocks(&self) -> BTreeMap<BitcoinHeight, BitcoinBlockHash> {
        self.db
            .read_with_expect(|dbtx| {
                let tbl = dbtx.open_table(&tables::consensus_blocks::TABLE)?;
                tbl.range(..)?
                    .map(|kv| {
                        let (height, hash) = kv?;
                        Ok((height.value(), hash.value()))
                    })
                    .collect()
            })
            .await
    }

    /// Get current votes for blocks
    pub async fn get_block_votes(&self) -> BTreeMap<PeerPubkey, BlockHeightHash> {
        self.db
            .read_with_expect(|dbtx| {
                let tbl = dbtx.open_table(&tables::blocks_votes::TABLE)?;
                tbl.range(..)?
                    .map(|kv| {
                        let (peer, vote) = kv?;
                        Ok((peer.value(), vote.value()))
                    })
                    .collect()
            })
            .await
    }
}

#[async_trait]
impl IModule for BitcoinOnchainModule {
    async fn propose_citems_rx(&self) -> Option<watch::Receiver<Vec<CItemRaw>>> {
        self.refresh_consensus_proposals().await;
        Some(self.propose_citems_rx.clone())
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
        let citem = BitcoinOnchainCitem::decode_from_raw(citem).context(TxSnafu)?;

        let res = match citem {
            BitcoinOnchainCitem::VoteBlock { height, block_hash } => {
                self.process_citem_vote_block(dbtx, peer_pubkey, peer_set, height, block_hash)
            }
        }?;

        // Refresh proposals after processing
        let proposals = self.refresh_consensus_proposals_dbtx(dbtx)?;
        let tx = self.propose_citems_tx.clone();

        dbtx.on_commit(move || {
            tx.send_replace(proposals);
        });

        Ok(res)
    }

    fn process_input(
        &self,
        _dbtx: &ModuleWriteTransactionCtx,
        _input: &InputRaw,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        None.whatever_context("Bitcoin onchain module does not support any inputs")
            .context(TxSnafu)?
    }

    fn process_output(
        &self,
        _dbtx: &ModuleWriteTransactionCtx,
        _output: &OutputRaw,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        None.whatever_context("Bitcoin onchain module does not support any outputs")
            .context(TxSnafu)?
    }

    fn process_effects(
        &self,
        dbtx: &ModuleWriteTransactionCtx,
        peer_set: &PeerSet,
        effects: &[ModuleCItemEffect],
    ) -> DbTxResult<(), Whatever> {
        for effect in effects {
            // Only process effects from the consensus-ctrl module (peer management)
            if effect.module_kind() == bfte_module_consensus_ctrl::KIND {
                // Handle peer removal - recheck if existing votes can now reach consensus
                self.recheck_consensus_after_peer_changes(dbtx, peer_set)?;
            }
        }
        Ok(())
    }
}

impl BitcoinOnchainModule {
    /// Recheck all existing votes to see if any can now reach consensus with
    /// the updated peer set (e.g., after peer removal)
    fn recheck_consensus_after_peer_changes(
        &self,
        dbtx: &ModuleWriteTransactionCtx,
        peer_set: &PeerSet,
    ) -> DbTxResult<(), Whatever> {
        let votes_tbl = dbtx.open_table(&tables::blocks_votes::TABLE)?;
        let consensus_tbl = dbtx.open_table(&tables::consensus_blocks::TABLE)?;

        let consensus_head = consensus_tbl
            .range(..)?
            .next_back()
            .transpose()?
            .map(|v| (v.0.value(), v.1.value()));

        // Collect all votes into a Vec to avoid multiple table reads, filtering by
        // consensus head
        let all_votes: Vec<(PeerPubkey, BlockHeightHash)> = votes_tbl
            .range(..)?
            .filter_map(|kv| {
                let (voter, vote_data) = kv.ok()?;
                let block_info = vote_data.value();

                // Once the height is set, votes need to be contiguous
                if consensus_head
                    .is_none_or(|consensus_head| consensus_head.0.add_raw(1) == block_info.height)
                {
                    Some(Ok((voter.value(), block_info)))
                } else {
                    None
                }
            })
            .collect::<DbTxResult<Vec<_>, Whatever>>()?;

        // Collect all unique blocks that have votes
        let mut blocks_with_votes = std::collections::BTreeSet::new();
        for (_, block_info) in &all_votes {
            blocks_with_votes.insert(*block_info);
        }

        // For each block, check if it can now reach consensus
        for block_info in blocks_with_votes {
            // Skip if consensus already exists for this height
            if consensus_tbl.get(&block_info.height)?.is_some() {
                continue;
            }

            // Count votes for this specific block from current peer set members
            let vote_count = all_votes
                .iter()
                .filter(|(voter, vote_block)| *vote_block == block_info && peer_set.contains(voter))
                .count();

            // Check if this block has reached threshold
            let threshold = peer_set.to_num_peers().threshold();
            if vote_count >= threshold {
                // Consensus reached! Set the value
                let mut consensus_tbl = dbtx.open_table(&tables::consensus_blocks::TABLE)?;
                consensus_tbl.insert(&block_info.height, &block_info.hash)?;

                // Clear pending proposal for this height if it exists
                let mut pending_tbl = dbtx.open_table(&tables::pending_block_proposals::TABLE)?;
                pending_tbl.remove(&())?;

                // Clear votes for this block since consensus is reached
                let mut votes_tbl = dbtx.open_table(&tables::blocks_votes::TABLE)?;
                votes_tbl.retain(|voter, vote_data| {
                    let vote_block = vote_data;
                    !peer_set.contains(voter) || *vote_block != block_info
                })?;

                info!(
                    target: LOG_TARGET,
                    "Consensus reached for block at height {:?} with hash {:?} after peer set change",
                    block_info.height, block_info.hash
                );

                // Only one block can reach consensus per height
                break;
            }
        }

        Ok(())
    }
}
