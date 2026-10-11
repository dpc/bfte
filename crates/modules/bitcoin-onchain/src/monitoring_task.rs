use std::sync::{Arc, Weak};
use std::time::Duration;

use bfte_module_bitcoin_bitcoind::IBitcoinBackend;
use bfte_util_error::WhateverResult;
use bfte_util_error::fmt::FmtCompact as _;
use bitcoin::hashes::Hash as _;
use n0_future::task::AbortOnDropHandle;
use snafu::ResultExt as _;
use tracing::{debug, trace, warn};

use crate::{BitcoinChainId, BitcoinOnchainModule, BlockHeightHash, LOG_TARGET, tables};

impl BitcoinOnchainModule {
    /// Start the background task to monitor Bitcoin blockchain
    pub(crate) fn start_blockchain_monitoring(self: &Arc<Self>) {
        let handle = self.handle.clone();

        let task = AbortOnDropHandle::new(tokio::spawn(async move {
            Self::blockchain_monitoring_task(handle).await;
        }));

        *self.blockchain_task.lock().expect("Mutex poisoned") = Some(task);
    }

    /// Background task to monitor Bitcoin blockchain
    async fn blockchain_monitoring_task(handle: Weak<Self>) {
        loop {
            // Try to upgrade the weak handle - exit if module is gone
            let (refresh_duration, bitcoind_instance, chain_id) = {
                let module = match handle.upgrade() {
                    Some(module) => module,
                    None => {
                        debug!(target: LOG_TARGET, "Module dropped, exiting blockchain monitoring task");
                        return;
                    }
                };

                // Clone what we need and drop the module handle immediately
                let refresh_duration = {
                    let config = module.user_config.read().unwrap();
                    Duration::from_millis(config.refresh_rate_millis)
                };
                let bitcoind_instance = module.bitcoind.read().unwrap().clone();
                (refresh_duration, bitcoind_instance, module.chain_id)
            }; // module is dropped here

            // Sleep for the configured duration
            tokio::time::sleep(refresh_duration).await;

            let result = Self::get_current_block_info(chain_id, &bitcoind_instance).await;
            if let Some(module) = handle.upgrade() {
                module.record_backend_result(result).await;
            }
        }
    }

    /// Publish only successfully checked observations; retain prior state on
    /// errors.
    pub(crate) async fn record_backend_result(&self, result: WhateverResult<BlockHeightHash>) {
        match result {
            Ok(block_info) => {
                // Update the shared latest block state
                {
                    let mut state = self.latest_block_state.lock().expect("Mutex poisoned");
                    *state = Some(block_info);
                }

                // Update diagnostic info with success
                {
                    let mut diagnostic = self.last_fetch_result.write().unwrap();
                    *diagnostic = format!(
                        "{}: {}",
                        u32::from(block_info.height),
                        hex::encode(block_info.hash.to_byte_array())
                    );
                }

                // Check if this differs from our previous vote and update pending proposal
                let should_refresh = self.record_current_pending_vote(block_info).await;

                // Use the standard refresh proposal logic
                if should_refresh {
                    self.refresh_consensus_proposals().await;
                }
            }
            Err(e) => {
                warn!(target: LOG_TARGET, "Failed to get onchain info: {}", e.fmt_compact());

                // Update diagnostic info with error
                {
                    let mut diagnostic = self.last_fetch_result.write().unwrap();
                    *diagnostic = format!("error: {}", e.fmt_compact());
                }
            }
        }
    }

    /// Check the backend's declared network before fetching each current tip.
    ///
    /// This catches configuration mistakes, not dishonest backends or invalid
    /// chains. Signet4 and Mutinynet have no pinned identity here:
    /// operators must check them.
    pub(crate) async fn get_current_block_info(
        chain_id: BitcoinChainId,
        bitcoind: &Arc<dyn IBitcoinBackend + Send + Sync>,
    ) -> WhateverResult<BlockHeightHash> {
        let network = match chain_id {
            BitcoinChainId::Mainnet => Some(bitcoin::Network::Bitcoin),
            BitcoinChainId::Testnet4 => Some(bitcoin::Network::Testnet4),
            BitcoinChainId::Regtest => Some(bitcoin::Network::Regtest),
            BitcoinChainId::Signet4 | BitcoinChainId::Mutinynet => None,
        };
        if let Some(network) = network {
            let expected = bitcoin::blockdata::constants::genesis_block(network).block_hash();
            let actual = bitcoind
                .get_block_hash(0.into())
                .await
                .with_whatever_context(|_| {
                    format!("Failed to check {chain_id:?} backend genesis")
                })?;
            snafu::ensure_whatever!(
                *actual == expected,
                "Backend genesis mismatch for {chain_id:?}: expected {expected}, got {}",
                *actual
            );
        }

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

        trace!(target: LOG_TARGET,
            height = ?current_height,
            hash = ?current_hash,
            "Retrieved current Bitcoin block"
        );

        Ok(BlockHeightHash::new(current_height, current_hash))
    }

    /// Reconcile the pending proposal with the latest backend observation.
    /// Returns whether proposal publication needs refreshing.
    pub(crate) async fn record_current_pending_vote(&self, block_info: BlockHeightHash) -> bool {
        self.db
            .write_with_expect(|dbtx| {
                let pending = self
                    .should_vote_for_tip(dbtx, block_info)?
                    .then_some(block_info);
                let mut pending_tbl = dbtx.open_table(&tables::pending_block_proposal::TABLE)?;
                let previous = pending_tbl.get(&())?.map(|v| v.value());
                if previous == pending {
                    return Ok(false);
                }
                match pending {
                    Some(tip) => {
                        pending_tbl.insert(&(), &tip)?;
                    }
                    None => {
                        pending_tbl.remove(&())?;
                    }
                }
                Ok(true)
            })
            .await
    }
}
