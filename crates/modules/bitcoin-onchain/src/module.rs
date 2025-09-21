use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, RwLock};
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
use bfte_module::module::db::{
    DbResult, DbTxResult, ModuleDatabase, ModuleReadableTransaction, ModuleWriteTransactionCtx,
};
use bfte_module::module::{IModule, UiValueInfo};
use bfte_module_bitcoin_bitcoind::{Bitcoind, BitcoindAuth, BitcoindConfig, RealBitcoind};
use bfte_module_bitcoin_onchain_common::BitcoinChainId;
use bfte_util_db::redb_bincode::ReadableTable as _;
use bfte_util_error::fmt::FmtCompact as _;
use bfte_util_error::{Whatever, WhateverResult};
use bitcoin::hashes::Hash as _;
use n0_future::task::AbortOnDropHandle;
use snafu::{OptionExt as _, ResultExt as _, whatever};
use tokio::sync::watch;
use tracing::{debug, info, warn};

use crate::citem::BitcoinOnchainCitem;
use crate::{BitcoinBlockHash, BitcoinHeight, LOG_TARGET, tables};

// UI group names
const GROUP_CHAIN: &str = "Chain Configuration";
const GROUP_BACKEND: &str = "Backend Configuration";
const GROUP_MONITORING: &str = "Monitoring Configuration";
const GROUP_DIAGNOSTIC: &str = "Diagnostic";

#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    bincode::Encode,
    bincode::Decode,
)]
pub enum BackendType {
    Bitcoind,
}

impl std::fmt::Display for BackendType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BackendType::Bitcoind => write!(f, "Bitcoind"),
        }
    }
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    bincode::Encode,
    bincode::Decode,
)]
pub struct BackendConfig {
    pub hostname: String,
    pub user: Option<String>,
    pub password: Option<String>,
}

impl Default for BackendConfig {
    fn default() -> Self {
        Self {
            hostname: "localhost:8332".to_string(),
            user: None,
            password: None,
        }
    }
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    bincode::Encode,
    bincode::Decode,
)]
pub struct UserConfig {
    pub backend_type: BackendType,
    pub backend_config: BackendConfig,
    pub refresh_rate_millis: u64,
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            backend_type: BackendType::Bitcoind,
            backend_config: BackendConfig::default(),
            refresh_rate_millis: 10000, // 10 seconds default
        }
    }
}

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
    pub(crate) bitcoind: Arc<RwLock<Arc<dyn Bitcoind + Send + Sync>>>,
    pub(crate) propose_citems_rx: watch::Receiver<Vec<CItemRaw>>,
    pub(crate) propose_citems_tx: watch::Sender<Vec<CItemRaw>>,
    pub(crate) blockchain_task: Option<AbortOnDropHandle<()>>,
    /// Background task updates this value periodically
    pub(crate) latest_block_state: SharedBlockState,
    pub(crate) chain_id: BitcoinChainId,
    pub(crate) user_config: Arc<RwLock<UserConfig>>,
    /// Stores the result of the last blockchain fetch attempt for diagnostics
    pub(crate) last_fetch_result: Arc<RwLock<String>>,
}

impl BitcoinOnchainModule {
    pub async fn new(
        version: ConsensusVersion,
        db: ModuleDatabase,
        peer_pubkey: PeerPubkey,
        bitcoind: Arc<RwLock<Arc<dyn Bitcoind + Send + Sync>>>,
        chain_id: BitcoinChainId,
    ) -> Self {
        let (propose_citems_tx, propose_citems_rx) = watch::channel(vec![]);
        let latest_block_state = Arc::new(Mutex::new(None));

        // Load config from database
        let user_config = Self::load_config_static(&db).await;

        Self {
            version,
            db,
            peer_pubkey,
            bitcoind,
            propose_citems_rx,
            propose_citems_tx,
            blockchain_task: None,
            latest_block_state,
            chain_id,
            user_config: Arc::new(RwLock::new(user_config)),
            last_fetch_result: Arc::new(RwLock::new("Not attempted yet".to_string())),
        }
    }

    /// Static function to load config from database
    async fn load_config_static(db: &ModuleDatabase) -> UserConfig {
        db.read_with_expect(|dbtx| {
            let config_tbl = dbtx.open_table(&tables::user_config::TABLE)?;
            let config = match config_tbl.get(&())? {
                Some(config_guard) => config_guard.value().clone(),
                None => UserConfig::default(),
            };
            Ok(config)
        })
        .await
    }

    pub async fn load_config(&self) {
        let config = Self::load_config_static(&self.db).await;
        *self.user_config.write().unwrap() = config;
    }

    /// Start the background task to monitor Bitcoin blockchain
    pub fn start_blockchain_monitoring(&mut self) {
        // Clone the necessary components for the background task
        let bitcoind = self.bitcoind.clone();
        let latest_block_state = self.latest_block_state.clone();
        let user_config = self.user_config.clone();
        let last_fetch_result = self.last_fetch_result.clone();

        let task = AbortOnDropHandle::new(tokio::spawn(async move {
            Self::blockchain_monitoring_task(
                bitcoind,
                latest_block_state,
                user_config,
                last_fetch_result,
            )
            .await;
        }));

        self.blockchain_task = Some(task);
    }

    /// Background task to monitor Bitcoin blockchain
    async fn blockchain_monitoring_task(
        bitcoind: Arc<RwLock<Arc<dyn Bitcoind + Send + Sync>>>,
        latest_block_state: SharedBlockState,
        user_config: Arc<RwLock<UserConfig>>,
        last_fetch_result: Arc<RwLock<String>>,
    ) {
        loop {
            // Get current refresh rate from config
            let refresh_duration = {
                let config = user_config.read().unwrap();
                Duration::from_millis(config.refresh_rate_millis)
            };

            // Sleep for the configured duration
            tokio::time::sleep(refresh_duration).await;

            let bitcoind_instance = { bitcoind.read().unwrap().clone() };
            match Self::get_current_block_info(&bitcoind_instance).await {
                Ok(block_info) => {
                    // Update the shared latest block state
                    {
                        let mut state = latest_block_state.lock().expect("Mutex poisoned");
                        *state = Some(block_info);
                    }

                    // Update diagnostic info with success
                    {
                        let mut diagnostic = last_fetch_result.write().unwrap();
                        *diagnostic = format!(
                            "{}: {}",
                            u32::from(block_info.height),
                            hex::encode(block_info.hash.to_byte_array())
                        );
                    }
                }
                Err(e) => {
                    warn!(target: LOG_TARGET, "Error checking blockchain: {}", e);

                    // Update diagnostic info with error
                    {
                        let mut diagnostic = last_fetch_result.write().unwrap();
                        *diagnostic = format!("error: {}", e.fmt_compact());
                    }
                }
            }
        }
    }

    /// Get current blockchain block info
    async fn get_current_block_info(
        bitcoind: &Arc<dyn Bitcoind + Send + Sync>,
    ) -> WhateverResult<BlockHeightHash> {
        // Get current Bitcoin blockchain height
        let current_height = bitcoind
            .get_block_count()
            .await
            .whatever_context("Failed to get block count")?;

        // Get the hash for the current height
        let current_hash = bitcoind
            .get_block_hash(current_height)
            .await
            .whatever_context("Failed to get block hash")?;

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

    async fn get_ui_values(&self) -> BTreeMap<String, UiValueInfo> {
        let mut values = BTreeMap::new();
        let config = self.user_config.read().unwrap();

        // Chain information (read-only)
        values.insert(
            "chain_id".to_string(),
            UiValueInfo::builder()
                .description_djot("The Bitcoin chain ID this module is tracking".to_string())
                .value(self.chain_id.to_string())
                .group(GROUP_CHAIN.to_string())
                .build(),
        );

        // Backend configuration (writable)
        values.insert(
            "backend_type".to_string(),
            UiValueInfo::builder()
                .description_djot("The type of Bitcoin backend to use".to_string())
                .value(config.backend_type.to_string())
                .group(GROUP_BACKEND.to_string())
                .writable(true)
                .possible_values(["Bitcoind".to_string()].into_iter().collect())
                .build(),
        );

        values.insert(
            "backend_hostname".to_string(),
            UiValueInfo::builder()
                .description_djot("Hostname and port of the Bitcoin backend".to_string())
                .value(config.backend_config.hostname.clone())
                .group(GROUP_BACKEND.to_string())
                .writable(true)
                .build(),
        );

        values.insert(
            "backend_user".to_string(),
            UiValueInfo::builder()
                .description_djot("Username for Bitcoin backend authentication".to_string())
                .value(config.backend_config.user.clone().unwrap_or_default())
                .group(GROUP_BACKEND.to_string())
                .writable(true)
                .build(),
        );

        values.insert(
            "backend_password".to_string(),
            UiValueInfo::builder()
                .description_djot("Password for Bitcoin backend authentication".to_string())
                .value(config.backend_config.password.clone().unwrap_or_default())
                .group(GROUP_BACKEND.to_string())
                .writable(true)
                .sensitive(true)
                .build(),
        );

        values.insert(
            "refresh_rate_millis".to_string(),
            UiValueInfo::builder()
                .description_djot("How often to check for new blocks (in milliseconds)".to_string())
                .value(config.refresh_rate_millis.to_string())
                .group(GROUP_MONITORING.to_string())
                .writable(true)
                .build(),
        );

        // Diagnostic information
        values.insert(
            "last_fetch_result".to_string(),
            UiValueInfo::builder()
                .description_djot("Result of the last blockchain fetch attempt".to_string())
                .value(self.last_fetch_result.read().unwrap().clone())
                .group(GROUP_DIAGNOSTIC.to_string())
                .build(),
        );

        values
    }

    async fn set_ui_value(&self, name: &str, val: &str) -> WhateverResult<()> {
        let (config_clone, should_reload_bitcoind) = {
            let mut config = self.user_config.write().unwrap();
            let mut should_reload = false;

            match name {
                "backend_type" => {
                    match val.to_lowercase().as_str() {
                        "bitcoind" => config.backend_type = BackendType::Bitcoind,
                        _ => whatever!("Invalid backend type. Supported: Bitcoind"),
                    }
                    should_reload = true;
                }
                "backend_hostname" => {
                    if val.trim().is_empty() {
                        whatever!("Hostname cannot be empty")
                    }
                    config.backend_config.hostname = val.to_string();
                    should_reload = true;
                }
                "backend_user" => {
                    config.backend_config.user = if val.trim().is_empty() {
                        None
                    } else {
                        Some(val.to_string())
                    };
                    should_reload = true;
                }
                "backend_password" => {
                    config.backend_config.password = if val.trim().is_empty() {
                        None
                    } else {
                        Some(val.to_string())
                    };
                    should_reload = true;
                }
                "refresh_rate_millis" => {
                    let rate = val.parse::<u64>().or_else(|_| {
                        whatever!("Invalid refresh rate. Must be a positive number in milliseconds")
                    })?;
                    if rate < 1000 {
                        whatever!("Refresh rate must be at least 1000ms (1 second)")
                    }
                    config.refresh_rate_millis = rate;
                    // No need to reload bitcoind for refresh rate changes
                }
                _ => {
                    whatever!("Unknown configuration value: {}", name)
                }
            }

            (config.clone(), should_reload)
        }; // Lock is automatically dropped here

        // Save to database
        self.db
            .write_with_expect(|dbtx| {
                let mut user_config_tbl = dbtx.open_table(&tables::user_config::TABLE)?;
                user_config_tbl.insert(&(), &config_clone)?;
                Ok(())
            })
            .await;

        // Reload bitcoind if backend configuration changed
        if should_reload_bitcoind {
            if let Err(e) = self.reload_bitcoind().await {
                tracing::warn!(
                    target: LOG_TARGET,
                    err = %e,
                    "Failed to reload bitcoind after configuration change"
                );
                // Don't fail the operation, just warn
            }
        }

        Ok(())
    }
}

impl BitcoinOnchainModule {
    /// Create a bitcoind instance from the current user configuration
    fn create_bitcoind_from_config(&self) -> WhateverResult<Arc<dyn Bitcoind + Send + Sync>> {
        let config = self.user_config.read().unwrap();

        // For now, create a URL from hostname and auth
        let url = format!("http://{}", config.backend_config.hostname);

        let auth = match (&config.backend_config.user, &config.backend_config.password) {
            (Some(user), Some(pass)) => BitcoindAuth::UserPass {
                username: user.clone(),
                password: pass.clone(),
            },
            _ => BitcoindAuth::None,
        };

        let bitcoind_config = BitcoindConfig { url, auth };

        match RealBitcoind::new(bitcoind_config) {
            Ok(real_bitcoind) => Ok(Arc::new(real_bitcoind) as Arc<dyn Bitcoind + Send + Sync>),
            Err(e) => {
                tracing::warn!(
                    target: LOG_TARGET,
                    err = %e,
                    "Failed to create real bitcoind connection, falling back to stub"
                );
                Ok(Arc::new(bfte_module_bitcoin_bitcoind::StubBitcoind)
                    as Arc<dyn Bitcoind + Send + Sync>)
            }
        }
    }

    /// Reload the bitcoind connection with the current configuration
    pub async fn reload_bitcoind(&self) -> WhateverResult<()> {
        let new_bitcoind = self.create_bitcoind_from_config()?;

        // Update the bitcoind instance
        {
            let mut bitcoind_guard = self.bitcoind.write().unwrap();
            *bitcoind_guard = new_bitcoind;
        }

        let config = self.user_config.read().unwrap();
        tracing::info!(
            target: LOG_TARGET,
            hostname = %config.backend_config.hostname,
            username = ?config.backend_config.user,
            "Bitcoind connection reloaded with new configuration"
        );

        Ok(())
    }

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
