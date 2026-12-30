use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use backon::Retryable as _;
use bfte_consensus::consensus::{Consensus, ProcessNotarizedBlockError};
use bfte_consensus_core::msg::{
    HISTORY_BLOCK_LIMIT, HistoryBlockRequest, WaitFinalityVoteRequest, WaitFinalityVoteResponse,
    WaitNotarizedBlockResponse,
};
use bfte_consensus_core::peer::{PeerIdx, PeerPubkey};
use bfte_consensus_core::signed::Signed;
use bfte_util_error::fmt::FmtCompact as _;
use bfte_util_error::{Whatever, WhateverResult};
use n0_future::task::AbortOnDropHandle;
use snafu::{OptionExt as _, ResultExt as _, whatever};
use tokio::sync::mpsc;
use tracing::{debug, instrument};

use crate::rpc::ClientRpcExt as _;
use crate::run_consensus::{BlockSubmission, PulledBlocks};
use crate::{LOG_TARGET, Node, RPC_BACKOFF};

/// Keep one query worker per peer across rounds, until the driver stops.
pub(crate) type FinalityTasks = BTreeMap<PeerPubkey, AbortOnDropHandle<()>>;

impl Node {
    /// Sign committed local finality decisions and persist them before serving.
    pub(crate) async fn publish_finality_votes(&self) -> WhateverResult<()> {
        if self.peer_pubkey().is_none() {
            return Ok(());
        }
        self.consensus()
            .sign_finality_votes(|vote| {
                Signed::new_sign(
                    self.consensus().federation_id(),
                    vote,
                    self.get_peer_secret_expect(),
                )
            })
            .await
            .whatever_context("Failed to commit local finality votes")
    }

    pub(crate) fn spawn_finality_vote_query_task(
        self: &Arc<Self>,
        tasks: &mut FinalityTasks,
        peer_pubkey: PeerPubkey,
    ) {
        tasks.entry(peer_pubkey).or_insert_with(|| {
            AbortOnDropHandle::new(tokio::spawn(
                self.clone().run_peer_finality_vote_query_task(peer_pubkey),
            ))
        });
    }

    #[instrument(
        name = "peer_finality_vote_query"
        target = LOG_TARGET,
        skip_all,
        fields(peer_pubkey = %peer_pubkey)
    )]
    async fn run_peer_finality_vote_query_task(self: Arc<Self>, peer_pubkey: PeerPubkey) {
        if self.peer_pubkey() == Some(peer_pubkey) {
            // No point querring oneself
            return;
        }

        debug!(
            target: LOG_TARGET,
            %peer_pubkey,
            "Starting finality query task"
        );
        loop {
            { || async { self.peer_finality_vote_query(peer_pubkey).await } }
                .retry(RPC_BACKOFF)
                .notify(|err: &Whatever, dur: Duration| {
                    debug!(target:
                        LOG_TARGET,
                        dur_millis = %dur.as_millis(),
                        err = %err.fmt_compact(),
                        "Retrying failed finality query rpc"
                    );
                })
                .await
                .expect("Always retry")
        }
    }

    async fn peer_finality_vote_query(&self, peer_pubkey: PeerPubkey) -> WhateverResult<()> {
        let mut conn = {
            let pool = self.connection_pool().read().await.clone();
            pool.connect(peer_pubkey).await
        }
        .whatever_context("Failed to query finality vote")?;

        let history_conn = conn.clone();
        Self::query_finality(
            self.consensus(),
            &self.history_recovery,
            peer_pubkey,
            |request| async move {
                conn.rpc_wait_finality_vote(self.consensus().federation_id(), peer_pubkey, request)
                    .await
            },
            |request| {
                let mut conn = history_conn.clone();
                async move { conn.rpc_get_history_block(request).await }
            },
        )
        .await
    }

    /// One connected request. Subscribe before sampling cursors or checking
    /// recovery so a concurrent commit can interrupt the long poll.
    async fn query_finality<
        W: Future<Output = WhateverResult<WaitFinalityVoteResponse>> + Send,
        F: Future<Output = WhateverResult<Option<WaitNotarizedBlockResponse>>> + Send,
    >(
        consensus: &Consensus,
        recovery: &tokio::sync::Mutex<()>,
        peer_pubkey: PeerPubkey,
        wait: impl FnOnce(WaitFinalityVoteRequest) -> W + Send,
        fetch: impl FnMut(HistoryBlockRequest) -> F + Send,
    ) -> WhateverResult<()> {
        let mut changed = consensus.new_votes_rx();
        changed.mark_unchanged();
        let prev_vote = consensus.get_finality_vote(peer_pubkey).await;
        let before = consensus.authenticated_round_limit().await;
        let certificates_after = consensus.get_finality_certificate_cursor(peer_pubkey).await;

        {
            let _recovery = recovery.lock().await;
            if let Some(target) = consensus.pending_finality_history_target().await {
                let history =
                    Self::fetch_history(consensus, HistoryBlockRequest::Round(target), fetch)
                        .await?;
                consensus
                    .install_finality_history(history)
                    .await
                    .whatever_context("Failed to install certified suffix")?;
                return Ok(());
            }
        }

        let resp = tokio::select! {
            response = wait(WaitFinalityVoteRequest {
                after: prev_vote, certificates_after, before,
            }) => response?,
            _ = async {
                loop {
                    if changed.changed().await.is_err() { std::future::pending::<()>().await; }
                    if consensus.authenticated_round_limit().await != before
                        || consensus.pending_finality_history_target().await.is_some()
                    { break; }
                }
            } => return Ok(()),
        };

        debug!(
            target: LOG_TARGET,
            %peer_pubkey,
            ?resp,
            "Finality update response"
        );
        consensus
            .process_finality_vote_update_response(peer_pubkey, resp)
            .await
            .whatever_context("Failed to process finality vote update")?;
        Ok(())
    }

    /// Process a live pull first, staging history only for a verified newer
    /// tip that cannot be attached directly. Re-fetch by hash rather than
    /// retaining a second copy of every peer's payload while waiting.
    pub(super) async fn process_block_pull<
        F: Future<Output = WhateverResult<Option<WaitNotarizedBlockResponse>>> + Send,
    >(
        consensus: &Consensus,
        recovery: &tokio::sync::Mutex<()>,
        submissions: &mpsc::Sender<BlockSubmission>,
        peer: PeerIdx,
        response: WaitNotarizedBlockResponse,
        fetch: impl FnMut(HistoryBlockRequest) -> F + Send,
    ) -> WhateverResult<()> {
        let tip = response.block.inner;
        match PulledBlocks::Live(peer, response)
            .submit(submissions)
            .await?
        {
            Err(ProcessNotarizedBlockError::WrongParent) => {
                let _guard = recovery.lock().await;
                let history =
                    Self::fetch_history(consensus, HistoryBlockRequest::Hash(tip.hash()), fetch)
                        .await?;
                PulledBlocks::Tentative(history)
                    .submit(submissions)
                    .await?
                    .whatever_context("Failed to install tentative history")
            }
            result => result.whatever_context("Failed to process notarized block"),
        }
    }

    // A round selects a retained finality target. An exact hash selects a
    // tentative tip. Both walks authenticate each child before following it.
    async fn fetch_history<
        F: Future<Output = WhateverResult<Option<WaitNotarizedBlockResponse>>> + Send,
    >(
        consensus: &Consensus,
        target: HistoryBlockRequest,
        mut fetch: impl FnMut(HistoryBlockRequest) -> F + Send,
    ) -> WhateverResult<Vec<WaitNotarizedBlockResponse>> {
        let anchor = consensus.finalized_history_anchor().await;
        let mut request = target;
        let mut history: Vec<WaitNotarizedBlockResponse> = Vec::new();
        loop {
            if history.len() == HISTORY_BLOCK_LIMIT {
                whatever!("History exceeds authenticated suffix limit");
            }
            // Bound each request rather than imposing a shorter whole-suffix
            // deadline on larger valid histories. At most 32 requests hold the
            // shared stage; failed peers release it before retry backoff.
            let response = tokio::time::timeout(Duration::from_secs(30), fetch(request))
                .await
                .whatever_context("History request timed out")??
                .whatever_context("Peer does not retain the requested history")?;
            // The transport peer need not belong to the historical committee.
            // Authenticate before following any remotely supplied parent hash.
            consensus
                .verify_history_block(&response)
                .await
                .whatever_context("Invalid certified ancestor")?;
            let block = response.block.inner;
            let matches = match request {
                HistoryBlockRequest::Round(round) => block.round == round,
                HistoryBlockRequest::Hash(hash) => block.hash() == hash,
            };
            if !matches {
                whatever!("Peer returned the wrong history target");
            }
            if anchor.is_some_and(|anchor| block.round <= anchor.round) {
                whatever!("History does not descend toward the activated anchor");
            }
            if let Some(child) = history.last() {
                if !child.block.does_directly_extend(Some(block)) {
                    whatever!("Disconnected certified ancestor");
                }
            }
            let connected = block.does_directly_extend(anchor);
            request = HistoryBlockRequest::Hash(block.prev_block_hash);
            history.push(response);
            if connected {
                history.reverse();
                return Ok(history);
            }
        }
    }
}

#[cfg(test)]
mod tests;
