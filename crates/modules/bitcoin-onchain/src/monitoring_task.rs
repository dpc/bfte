use std::sync::{Arc, Weak};
use std::time::Duration;

use bfte_module_bitcoin_bitcoind::IBitcoinBackend;
use bfte_util_error::WhateverResult;
use bfte_util_error::fmt::FmtCompact as _;
use bitcoin::hashes::Hash as _;
use n0_future::task::AbortOnDropHandle;
use snafu::ResultExt as _;
use tracing::{debug, trace, warn};

use crate::{BitcoinOnchainModule, BlockHeightHash, LOG_TARGET, tables};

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
            let (refresh_duration, bitcoind_instance, latest_block_state, last_fetch_result) = {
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
                let latest_block_state = module.latest_block_state.clone();
                let last_fetch_result = module.last_fetch_result.clone();

                (
                    refresh_duration,
                    bitcoind_instance,
                    latest_block_state,
                    last_fetch_result,
                )
            }; // module is dropped here

            // Sleep for the configured duration
            tokio::time::sleep(refresh_duration).await;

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

                    // Check if this differs from our previous vote and update pending proposal
                    if let Some(module) = handle.upgrade() {
                        let should_refresh = module.record_current_pending_vote(block_info).await;

                        // Use the standard refresh proposal logic
                        if should_refresh {
                            module.refresh_consensus_proposals().await;
                        }
                    }
                }
                Err(e) => {
                    warn!(target: LOG_TARGET, "Failed to get onchain info: {}", e.fmt_compact());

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
        bitcoind: &Arc<dyn IBitcoinBackend + Send + Sync>,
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

        trace!(target: LOG_TARGET,
            height = ?current_height,
            hash = ?current_hash,
            "Retrieved current Bitcoin block"
        );

        Ok(BlockHeightHash::new(current_height, current_hash))
    }

    /// Record the current block as a pending vote if it differs from our
    /// existing vote and is not already established as consensus.
    /// Returns true if a pending vote was recorded (indicating consensus
    /// refresh is needed).
    pub(crate) async fn record_current_pending_vote(&self, block_info: BlockHeightHash) -> bool {
        self.db.write_with_expect(|dbtx| {
            // Check if this block is already established as consensus
            let consensus_tbl = dbtx.open_table(&tables::consensus_blocks::TABLE)?;
            if let Some(consensus_hash) = consensus_tbl.get(&block_info.height)? {
                if consensus_hash.value() == block_info.hash {
                    // This block is already consensus, no need to propose
                    return Ok(false);
                }
            }

            // Check our current vote in the database
            let votes_tbl = dbtx.open_table(&tables::blocks_votes::TABLE)?;
            let current_vote = votes_tbl.get(&self.peer_pubkey)?.map(|v| v.value());

            // Compare with the new block info
            let should_refresh_proposals = current_vote != Some(block_info);

            if should_refresh_proposals {
                // Update pending proposal
                let mut pending_tbl = dbtx.open_table(&tables::pending_block_proposal::TABLE)?;
                pending_tbl.insert(&(), &block_info)?;
                debug!(target: LOG_TARGET, "Updated pending block proposal due to block change");
            }

            Ok(should_refresh_proposals)
        }).await
    }
}
