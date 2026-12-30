//! Local demand both starts proposals and arms timeouts against silent leaders.

use std::future;
use std::sync::Arc;
use std::time::Duration;

use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::citem::CItem;
use bfte_consensus_core::citem::transaction::Transaction;
use bfte_consensus_core::module::ModuleId;
use bfte_consensus_core::proposal::check_citem;
use bfte_node_shared_modules::WeakSharedModules;
use bfte_util_core::is_env_var_set;
use tokio::sync::watch;
use tokio::time::sleep;
use tracing::debug;

use crate::{LOG_TARGET, Node};

#[cfg(test)]
mod tests;

/// Inputs to the leader and timeout tasks, independent of peer transport.
pub(super) struct RoundDemand {
    /// Round and finality state.
    consensus: Arc<Consensus>,
    /// Local module proposals.
    modules: WeakSharedModules,
    /// Read-only priority snapshot, including for timeout probes.
    start_after: Option<ModuleId>,
    /// Completed application effects, including parameter schedules.
    ack: watch::Receiver<BlockRound>,
    /// Pending local transactions.
    transactions: watch::Receiver<Vec<Transaction>>,
    /// Negative schedule probes completed by the waiters under test.
    #[cfg(test)]
    probes: Option<watch::Sender<usize>>,
}

impl RoundDemand {
    /// Subscribe before testing for local work.
    pub(super) fn new(node: &Node) -> Self {
        Self {
            consensus: node.consensus().clone(),
            modules: node.weak_shared_modules.clone(),
            start_after: *node.proposal_cursor.lock().unwrap(),
            ack: node.node_app_ack_rx.clone(),
            transactions: node.pending_transactions_rx.clone(),
            #[cfg(test)]
            probes: None,
        }
    }

    /// Advance past the first pick, not the last: small trailing items
    /// could otherwise keep a skipped large module behind the same winner.
    pub(super) fn record_proposal(cursor: &std::sync::Mutex<Option<ModuleId>>, items: &[CItem]) {
        if let Some(CItem::PeerCItem(first)) = items.first() {
            *cursor.lock().unwrap() = Some(first.module_id());
        }
    }

    /// Wait for either protocol evidence or our own reason to advance.
    pub(super) async fn wait_for_timeout_trigger(&self, round: BlockRound) {
        let mut state = self.consensus.current_round_with_timeout_rx();
        tokio::select! {
            Ok(_) = state.wait_for(|(r, enabled)| {
                *r == round && (*enabled || is_env_var_set("BFTE_FORCE_TIMEOUT"))
            }) => debug!(target: LOG_TARGET, %round, "Starting timeout due to consensus state"),
            _ = self.wait_for_round_demand(round) =>
                debug!(target: LOG_TARGET, %round, "Starting timeout due to local demand"),
        }
    }

    /// Pack ready module work ahead of pending transactions on the leader.
    pub(super) async fn wait_for_proposal_items(&self, round: BlockRound) -> Vec<CItem> {
        let mut items = self.wait_for_round_demand(round).await;
        items.extend(
            self.transactions
                .borrow()
                .iter()
                .cloned()
                .map(CItem::Transaction),
        );
        items
    }

    /// Return fresh module items if they triggered demand. Only the leader
    /// needs to append the pending transaction snapshot and pack the block.
    pub(super) async fn wait_for_round_demand(&self, round: BlockRound) -> Vec<CItem> {
        let mut transactions = self.transactions.clone();
        let mut finality = self.consensus.finality_consensus_rx();
        let self_vote = self.consensus.finality_self_vote_rx();
        let eligible = |txs: &[Transaction]| {
            txs.iter()
                .any(|tx| check_citem(&CItem::Transaction(tx.clone())).is_ok())
        };
        loop {
            finality.mark_unchanged();
            let module_finality = finality.clone();
            tokio::select! {
                biased;
                Ok(()) = finality.changed() => continue,
                items = self.modules.wait_fresh_consensus_proposal(module_finality, self.ack.clone(), self.start_after) => return items,
                Ok(_) = transactions.wait_for(|txs| eligible(txs)) => return vec![],
                _ = async {
                    sleep(Duration::from_millis(1)).await;
                    if round <= *self_vote.borrow() {
                        future::pending().await
                    }
                } => return vec![],
                _ = self.wait_for_pending_params(round) => return vec![],
            }
        }
    }

    async fn wait_for_pending_params(&self, round: BlockRound) {
        sleep(Duration::from_millis(20)).await;
        let mut ack = self.ack.clone();
        loop {
            // A schedule may commit after the initial probe without another
            // finality update. Observe the ack before reading the database.
            ack.mark_unchanged();
            if self
                .consensus
                .has_pending_consensus_params_change(round)
                .await
            {
                return;
            }
            #[cfg(test)]
            if let Some(probes) = &self.probes {
                probes.send_modify(|n| *n += 1);
            }
            if ack.changed().await.is_err() {
                future::pending().await
            }
        }
    }
}
