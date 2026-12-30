use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, RwLock, Weak};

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
use bfte_module_bitcoin_bitcoind::{
    BitcoindAuth, BitcoindBackend, BitcoindConfig, IBitcoinBackend,
};
use bfte_module_bitcoin_onchain_common::BitcoinChainId;
use bfte_util_db::redb_bincode::ReadableTable as _;
use bfte_util_error::{Whatever, WhateverResult};
use bitcoin::hashes::Hash as _;
use n0_future::task::AbortOnDropHandle;
use snafu::{OptionExt as _, ResultExt as _, whatever};
#[cfg(test)]
use tokio::sync::oneshot;
use tokio::sync::{Mutex as AsyncMutex, watch};
use tracing::{debug, info};

use crate::citem::BitcoinOnchainCitem;
use crate::{BitcoinBlockHash, BitcoinHeight, LOG_TARGET, tables};

// UI group names
const GROUP_CHAIN: &str = "Chain Configuration";
const GROUP_BACKEND: &str = "Backend Configuration";
const GROUP_MONITORING: &str = "Monitoring Configuration";
const GROUP_DIAGNOSTIC: &str = "Diagnostic";
const GROUP_CONSENSUS: &str = "Consensus";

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
    pub(crate) bitcoind: Arc<RwLock<Arc<dyn IBitcoinBackend + Send + Sync>>>,
    pub(crate) propose_citems_rx: watch::Receiver<Vec<CItemRaw>>,
    pub(crate) propose_citems_tx: watch::Sender<Vec<CItemRaw>>,
    pub(crate) blockchain_task: Mutex<Option<AbortOnDropHandle<()>>>,
    /// Background task updates this value periodically
    pub(crate) latest_block_state: SharedBlockState,
    pub(crate) chain_id: BitcoinChainId,
    pub(crate) user_config: Arc<RwLock<UserConfig>>,
    /// Serializes local configuration mutation, persistence, and backend
    /// reload.
    pub(crate) config_update: AsyncMutex<()>,
    /// Allows tests to pause an update after its snapshot, before persistence.
    #[cfg(test)]
    pub(crate) config_before_persist: Mutex<Option<oneshot::Receiver<()>>>,
    /// Pauses an explicit refresh after constructing its snapshot in tests.
    #[cfg(test)]
    pub(crate) proposals_after_snapshot: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Pauses a refresh after its database operation has returned in tests.
    #[cfg(test)]
    pub(crate) proposals_after_transaction: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Stores the result of the last blockchain fetch attempt for diagnostics
    pub(crate) last_fetch_result: Arc<RwLock<String>>,
    /// Weak reference to self for passing to background tasks
    pub(crate) handle: Weak<Self>,
}

impl BitcoinOnchainModule {
    pub async fn new(
        version: ConsensusVersion,
        db: ModuleDatabase,
        peer_pubkey: PeerPubkey,
        bitcoind: Arc<RwLock<Arc<dyn IBitcoinBackend + Send + Sync>>>,
        chain_id: BitcoinChainId,
    ) -> Arc<Self> {
        let (propose_citems_tx, propose_citems_rx) = watch::channel(vec![]);
        let latest_block_state = Arc::new(Mutex::new(None));

        // Load config from database
        let user_config = Self::load_config_static(&db).await;

        let module = Arc::new_cyclic(|handle| Self {
            version,
            db,
            peer_pubkey,
            bitcoind,
            propose_citems_rx,
            propose_citems_tx,
            blockchain_task: Mutex::new(None),
            latest_block_state,
            chain_id,
            user_config: Arc::new(RwLock::new(user_config)),
            config_update: AsyncMutex::new(()),
            #[cfg(test)]
            config_before_persist: Mutex::new(None),
            #[cfg(test)]
            proposals_after_snapshot: Mutex::new(None),
            #[cfg(test)]
            proposals_after_transaction: Mutex::new(None),
            last_fetch_result: Arc::new(RwLock::new("Not attempted yet".to_string())),
            handle: handle.clone(),
        });

        // Initialize bitcoind with the loaded configuration
        if let Err(e) = module.reload_bitcoind().await {
            tracing::warn!(
                target: "bitcoin-onchain",
                err = %e,
                "Failed to initialize bitcoind with configuration, using stub"
            );
        }

        // Start the blockchain monitoring task
        module.start_blockchain_monitoring();

        module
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

    /// Replace live configuration from storage, ordered with local updates.
    pub async fn load_config(&self) {
        let _update = self.config_update.lock().await;
        let config = Self::load_config_static(&self.db).await;
        *self.user_config.write().unwrap() = config;
    }

    /// Get the latest block state from the shared monitoring task
    pub fn get_latest_block_state(&self) -> Option<BlockHeightHash> {
        *self.latest_block_state.lock().expect("Mutex poisoned")
    }

    /// Publish current proposals in commit order with citem and effect hooks.
    pub(crate) async fn refresh_consensus_proposals(&self) {
        #[cfg(test)]
        let after_transaction = self.proposals_after_transaction.lock().unwrap().take();
        self.db
            .write_with_expect(|dbtx| {
                let proposals = self.refresh_consensus_proposals_dbtx(dbtx)?;
                #[cfg(test)]
                {
                    let hook = self.proposals_after_snapshot.lock().unwrap().take();
                    if let Some(hook) = hook {
                        hook();
                    }
                }
                let tx = self.propose_citems_tx.clone();
                dbtx.on_commit(move || {
                    tx.send_replace(proposals);
                });
                Ok(())
            })
            .await;
        #[cfg(test)]
        if let Some(hook) = after_transaction {
            hook();
        }
    }

    /// Refresh consensus proposals in a database transaction
    pub(crate) fn refresh_consensus_proposals_dbtx<'dbtx>(
        &self,
        dbtx: &impl ModuleReadableTransaction<'dbtx>,
    ) -> DbResult<Vec<CItemRaw>> {
        let mut proposals: Vec<CItemRaw> = vec![];

        let pending_tbl = dbtx.open_table(&tables::pending_block_proposal::TABLE)?;
        let pending = pending_tbl.get(&())?.map(|v| v.value());

        if let Some(tip) = self.current_proposal_tip(dbtx, pending)? {
            let citem = BitcoinOnchainCitem::VoteBlock {
                height: tip.height,
                block_hash: tip.hash,
            };
            proposals.push(citem.encode_to_raw());

            debug!(target: LOG_TARGET,
                height = ?tip.height,
                hash = ?tip.hash,
                "Generated block vote proposal"
            );
        }

        Ok(proposals)
    }

    /// Use the durable pending tip only until the first successful observation.
    pub(crate) fn current_proposal_tip<'dbtx>(
        &self,
        dbtx: &impl ModuleReadableTransaction<'dbtx>,
        pending: Option<BlockHeightHash>,
    ) -> DbResult<Option<BlockHeightHash>> {
        if let Some(tip) = self.get_latest_block_state().or(pending)
            && self.should_vote_for_tip(dbtx, tip)?
        {
            return Ok(Some(tip));
        }
        Ok(None)
    }

    /// Suppress unchanged tips, but replace a stale vote even when the backend
    /// returns to the already agreed tip.
    pub(crate) fn should_vote_for_tip<'dbtx>(
        &self,
        dbtx: &impl ModuleReadableTransaction<'dbtx>,
        tip: BlockHeightHash,
    ) -> DbResult<bool> {
        let votes = dbtx.open_table(&tables::blocks_votes::TABLE)?;
        if let Some(vote) = votes.get(&self.peer_pubkey)? {
            return Ok(vote.value() != tip);
        }
        let consensus = dbtx.open_table(&tables::consensus_tip::TABLE)?;
        Ok(consensus.get(&())?.map(|v| v.value()) != Some(tip))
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
        let mut votes_tbl = dbtx.open_table(&tables::blocks_votes::TABLE)?;
        let block_info = BlockHeightHash::new(height, block_hash);
        votes_tbl.insert(&voter_pubkey, &block_info)?;
        drop(votes_tbl);
        self.update_consensus_tip(dbtx, peer_set)?;
        Ok(vec![])
    }

    /// Get the single agreed current Bitcoin tip, if a quorum has established
    /// one.
    pub async fn get_consensus_tip(&self) -> Option<BlockHeightHash> {
        self.db
            .read_with_expect(|dbtx| {
                let tbl = dbtx.open_table(&tables::consensus_tip::TABLE)?;
                Ok(tbl.get(&())?.map(|v| v.value()))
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
        if effects
            .iter()
            .any(|effect| effect.module_kind() == bfte_module_consensus_ctrl::KIND)
        {
            self.update_consensus_tip(dbtx, peer_set)?;
            let proposals = self.refresh_consensus_proposals_dbtx(dbtx)?;
            let tx = self.propose_citems_tx.clone();
            dbtx.on_commit(move || {
                tx.send_replace(proposals);
            });
        }
        Ok(())
    }

    async fn get_ui_values(&self) -> BTreeMap<String, UiValueInfo> {
        let mut values = BTreeMap::new();

        // Clone config data to avoid holding the lock across await points
        let (backend_type, backend_hostname, backend_user, backend_password, refresh_rate_millis) = {
            let config = self.user_config.read().unwrap();
            (
                config.backend_type.clone(),
                config.backend_config.hostname.clone(),
                config.backend_config.user.clone(),
                config.backend_config.password.clone(),
                config.refresh_rate_millis,
            )
        };

        // Chain information (read-only)
        values.insert(
            "chain_id".to_string(),
            UiValueInfo::builder()
                .description_djot(
                    "The Bitcoin chain ID this module is tracking. Mainnet, Testnet4 and Regtest \
                     observations check backend genesis as a configuration sanity check, not \
                     independent chain validation. Signet4 and Mutinynet identities are unchecked \
                     and remain the operator's responsibility."
                        .to_string(),
                )
                .value(self.chain_id.to_string())
                .group(GROUP_CHAIN.to_string())
                .build(),
        );

        // Backend configuration (writable)
        values.insert(
            "backend_type".to_string(),
            UiValueInfo::builder()
                .description_djot("The type of Bitcoin backend to use".to_string())
                .value(backend_type.to_string())
                .group(GROUP_BACKEND.to_string())
                .writable(true)
                .possible_values(["Bitcoind".to_string()].into_iter().collect())
                .build(),
        );

        values.insert(
            "backend_hostname".to_string(),
            UiValueInfo::builder()
                .description_djot("Hostname and port of the Bitcoin backend".to_string())
                .value(backend_hostname)
                .group(GROUP_BACKEND.to_string())
                .writable(true)
                .build(),
        );

        values.insert(
            "backend_user".to_string(),
            UiValueInfo::builder()
                .description_djot("Username for Bitcoin backend authentication".to_string())
                .value(backend_user.unwrap_or_default())
                .group(GROUP_BACKEND.to_string())
                .writable(true)
                .build(),
        );

        values.insert(
            "backend_password".to_string(),
            UiValueInfo::builder()
                .description_djot("Password for Bitcoin backend authentication".to_string())
                .value(backend_password.unwrap_or_default())
                .group(GROUP_BACKEND.to_string())
                .writable(true)
                .sensitive(true)
                .build(),
        );

        values.insert(
            "refresh_rate_millis".to_string(),
            UiValueInfo::builder()
                .description_djot("How often to check for new blocks (in milliseconds)".to_string())
                .value(refresh_rate_millis.to_string())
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

        // Consensus information (read-only)
        let consensus_value = match self.get_consensus_tip().await {
            None => "No consensus tip".to_string(),
            Some(tip) => format!(
                "{}: {}",
                u32::from(tip.height),
                hex::encode(tip.hash.to_byte_array())
            ),
        };

        values.insert(
            "consensus".to_string(),
            UiValueInfo::builder()
                .description_djot("Current Bitcoin tip agreed by the federation".to_string())
                .value(consensus_value)
                .group(GROUP_CONSENSUS.to_string())
                .build(),
        );

        let votes = self.get_block_votes().await;
        let votes_json = serde_json::to_string(&votes).unwrap_or_else(|_| "{}".to_string());

        values.insert(
            "votes".to_string(),
            UiValueInfo::builder()
                .description_djot("Current votes from peers as a JSON object mapping peer public keys to their votes".to_string())
                .value(votes_json)
                .group(GROUP_CONSENSUS.to_string())
                .build(),
        );

        values
    }

    async fn set_ui_value(&self, name: &str, val: &str) -> WhateverResult<()> {
        let _update = self.config_update.lock().await;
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

        #[cfg(test)]
        {
            let pause = self.config_before_persist.lock().unwrap().take();
            if let Some(pause) = pause {
                pause.await.unwrap();
            }
        }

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
            if let Err(e) = self.reload_bitcoind_locked() {
                // Don't fail the operation, just warn
                tracing::warn!(
                    target: LOG_TARGET,
                    err = %e,
                    "Failed to reload bitcoind after configuration change"
                );
            }
        }

        Ok(())
    }
}

impl BitcoinOnchainModule {
    /// Create a bitcoind instance from the current user configuration
    fn create_bitcoind_from_config(
        &self,
    ) -> WhateverResult<Arc<dyn IBitcoinBackend + Send + Sync>> {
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

        let bitcoin = BitcoindBackend::new(bitcoind_config)?;
        Ok(Arc::new(bitcoin) as Arc<dyn IBitcoinBackend + Send + Sync>)
    }

    /// Reload the bitcoind connection with the current configuration
    pub async fn reload_bitcoind(&self) -> WhateverResult<()> {
        let _update = self.config_update.lock().await;
        self.reload_bitcoind_locked()
    }

    /// Caller holds config_update through backend replacement.
    fn reload_bitcoind_locked(&self) -> WhateverResult<()> {
        let new_bitcoind = self.create_bitcoind_from_config()?;

        // Update the bitcoind instance
        {
            let mut bitcoind_guard = self.bitcoind.write().unwrap();
            *bitcoind_guard = new_bitcoind;
        }

        let config = self.user_config.read().unwrap();
        info!(
            target: LOG_TARGET,
            hostname = %config.backend_config.hostname,
            username = ?config.backend_config.user,
            "Bitcoind connection reloaded with new configuration"
        );

        Ok(())
    }

    /// Recalculate the current tip from one latest vote per current member.
    ///
    /// A strict quorum means at most one candidate can qualify. If none does,
    /// retain the last agreed tip. Removed peers lose their votes permanently,
    /// so rejoining cannot revive an opinion from an earlier membership.
    fn update_consensus_tip(
        &self,
        dbtx: &ModuleWriteTransactionCtx,
        peer_set: &PeerSet,
    ) -> DbTxResult<(), Whatever> {
        let mut votes_tbl = dbtx.open_table(&tables::blocks_votes::TABLE)?;
        votes_tbl.retain(|voter, _| peer_set.contains(voter))?;
        let mut counts = BTreeMap::<BlockHeightHash, usize>::new();
        for entry in votes_tbl.range(..)? {
            let (_, vote) = entry?;
            *counts.entry(vote.value()).or_default() += 1;
        }
        drop(votes_tbl);

        let threshold = peer_set.to_num_peers().threshold();
        if let Some((tip, _)) = counts.into_iter().find(|(_, count)| threshold <= *count) {
            let mut consensus_tbl = dbtx.open_table(&tables::consensus_tip::TABLE)?;
            if consensus_tbl.get(&())?.map(|v| v.value()) != Some(tip) {
                consensus_tbl.insert(&(), &tip)?;
                info!(target: LOG_TARGET, ?tip, "Consensus reached for current Bitcoin tip");
            }
        }

        Ok(())
    }
}
