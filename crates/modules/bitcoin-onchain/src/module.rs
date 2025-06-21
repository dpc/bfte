use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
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
// use bfte_util_db::redb_bincode::ReadableTable as _;
use bfte_util_error::{Whatever, WhateverResult};
use n0_future::task::AbortOnDropHandle;
use snafu::{OptionExt as _, ResultExt as _};
use tokio::sync::watch;
use tokio::time::sleep;
use tracing::{debug, info, warn};

use crate::citem::BitcoinOnchainCitem;
use crate::{BitcoinBlockHash, BitcoinHeight, LOG_TARGET, tables};

pub struct BitcoinOnchainModule {
    pub(crate) version: ConsensusVersion,
    pub(crate) db: ModuleDatabase,
    pub(crate) peer_pubkey: Option<PeerPubkey>,
    pub(crate) bitcoind: Arc<dyn Bitcoind + Send + Sync>,
    pub(crate) propose_citems_rx: watch::Receiver<Vec<CItemRaw>>,
    pub(crate) propose_citems_tx: watch::Sender<Vec<CItemRaw>>,
    pub(crate) blockchain_task: Option<AbortOnDropHandle<()>>,
}

impl BitcoinOnchainModule {
    pub fn new(
        version: ConsensusVersion,
        db: ModuleDatabase,
        peer_pubkey: Option<PeerPubkey>,
        bitcoind: Arc<dyn Bitcoind + Send + Sync>,
    ) -> Self {
        let (propose_citems_tx, propose_citems_rx) = watch::channel(vec![]);
        Self {
            version,
            db,
            peer_pubkey,
            bitcoind,
            propose_citems_rx,
            propose_citems_tx,
            blockchain_task: None,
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
        let propose_citems_tx = self.propose_citems_tx.clone();

        let task = AbortOnDropHandle::new(tokio::spawn(async move {
            Self::blockchain_monitoring_task(bitcoind, propose_citems_tx).await;
        }));

        self.blockchain_task = Some(task);
    }

    /// Background task to monitor Bitcoin blockchain and emit CItems
    async fn blockchain_monitoring_task(
        bitcoind: Arc<dyn Bitcoind + Send + Sync>,
        propose_citems_tx: watch::Sender<Vec<CItemRaw>>,
    ) {
        loop {
            match Self::check_blockchain_and_propose(&bitcoind).await {
                Ok(citems) => {
                    if !citems.is_empty() {
                        debug!(target: LOG_TARGET, "Proposing {} blockchain citems", citems.len());
                        propose_citems_tx.send_replace(citems);
                    }
                }
                Err(e) => {
                    warn!(target: LOG_TARGET, "Error checking blockchain: {}", e);
                }
            }

            // Check every 10 seconds - this should be configurable
            sleep(Duration::from_secs(10)).await;
        }
    }

    /// Check blockchain state and propose new blocks if needed
    async fn check_blockchain_and_propose(
        _bitcoind: &Arc<dyn Bitcoind + Send + Sync>,
    ) -> WhateverResult<Vec<CItemRaw>> {
        // TODO: Implement blockchain checking logic
        // 1. Get current Bitcoin blockchain height and best block hash
        // 2. Compare with our consensus state
        // 3. Determine if we need to propose new blocks
        // 4. Generate appropriate CItems

        todo!("Implement blockchain checking and proposal logic")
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
        let mut _proposals: Vec<CItemRaw> = vec![];

        // Get pending block proposals
        let _pending_tbl = dbtx.open_table(&tables::pending_block_proposals::TABLE)?;
        let _votes_tbl = dbtx.open_table(&tables::blocks_votes::TABLE)?;

        // TODO: Implement proposal generation logic similar to meta module
        // 1. Check if we have pending proposals
        // 2. Check if we already voted for them
        // 3. Generate VoteBlock CItems as appropriate

        todo!("Implement proposal generation logic");
        // Ok(_proposals)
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

        // Check if this vote creates a change
        let existing_vote = votes_tbl.get(&voter_pubkey)?.map(|v| v.value());

        if existing_vote.as_ref() == Some(&(height, block_hash)) {
            // Vote already recorded, no change needed
            return Ok(vec![]);
        }

        // Record the vote
        votes_tbl.insert(&voter_pubkey, &(height, block_hash))?;

        // Count votes for this specific block from peers in the current peer set
        let mut vote_count = 0;
        for kv in votes_tbl.range(..)? {
            let (voter, vote_data) = kv?;
            let voter = voter.value();
            let (vote_height, vote_hash) = vote_data.value();
            
            if vote_height == height && vote_hash == block_hash && peer_set.contains(&voter) {
                vote_count += 1;
            }
        }

        // Check if we've reached threshold
        let threshold = peer_set.to_num_peers().threshold();
        if vote_count >= threshold {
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

            // TODO: Clear votes for this height since consensus is reached
            // TODO: Emit effects if needed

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
    pub async fn get_block_votes(&self) -> BTreeMap<PeerPubkey, (BitcoinHeight, BitcoinBlockHash)> {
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
        _dbtx: &ModuleWriteTransactionCtx,
        _peer_set: &PeerSet,
        _effects: &[ModuleCItemEffect],
    ) -> DbTxResult<(), Whatever> {
        // TODO: Handle effects from other modules if needed
        // For example, if consensus-ctrl removes a peer, we might need to recheck consensus
        Ok(())
    }
}
