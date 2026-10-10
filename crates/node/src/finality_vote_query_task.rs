use std::sync::Arc;
use std::time::Duration;

use backon::Retryable as _;
use bfte_consensus_core::msg::WaitFinalityVoteRequest;
use bfte_consensus_core::peer::{PeerIdx, PeerPubkey};
use bfte_consensus_core::signed::Signed;
use bfte_util_error::fmt::FmtCompact as _;
use bfte_util_error::{Whatever, WhateverResult};
use n0_future::task::AbortOnDropHandle;
use snafu::ResultExt as _;
use tracing::{debug, instrument};

use crate::rpc::ClientRpcExt as _;
use crate::{LOG_TARGET, Node, RPC_BACKOFF};

impl Node {
    /// Sign committed local finality decisions and persist them before serving.
    pub(crate) async fn publish_finality_votes(&self) -> WhateverResult<()> {
        if self.peer_pubkey().is_none() {
            return Ok(());
        }
        self.consensus()
            .sign_finality_votes(|vote| Signed::new_sign(vote, self.get_peer_secret_expect()))
            .await
            .whatever_context("Failed to commit local finality votes")
    }
    pub(crate) async fn spawn_finality_vote_query_task(self: &Arc<Self>, peer_pubkey: PeerPubkey) {
        let mut write = self.finality_tasks.lock().await;

        if write.contains_key(&peer_pubkey) {
            return;
        }

        write.insert(
            peer_pubkey,
            AbortOnDropHandle::new(tokio::spawn(
                self.clone().run_peer_finality_vote_query_task(peer_pubkey),
            )),
        );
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
        let mut changed = self.consensus().new_votes_rx();
        changed.mark_unchanged();
        let prev_vote = self.consensus().get_finality_vote(peer_pubkey).await;
        let before = self.consensus().authenticated_round_limit().await;
        let certificates_after = self
            .consensus()
            .get_finality_certificate_cursor(peer_pubkey)
            .await;

        let mut conn = self
            .connection_pool()
            .read()
            .await
            .connect(peer_pubkey)
            .await
            .whatever_context("Failed to query finality vote")?;

        if let Some(request) = self.consensus().pending_finality_history_request().await {
            let response = tokio::select! {
                response = conn.rpc_wait_notarized_block(request.cur_round, request.min_notarized_round) => response?,
                _ = changed.changed() => return Ok(()),
            };
            // The transport peer need not belong to this historical committee;
            // the core verifies every signature against the block's own round.
            self.consensus()
                .process_notarized_block_response(PeerIdx::MIN, response)
                .await
                .whatever_context("Failed to install finality certificate history")?;
            return Ok(());
        }

        let resp = tokio::select! {
            response = conn.rpc_wait_finality_vote(peer_pubkey, WaitFinalityVoteRequest {
                after: prev_vote, certificates_after, before,
            }) => response?,
            _ = async {
                loop {
                    if changed.changed().await.is_err() { std::future::pending::<()>().await; }
                    if self.consensus().authenticated_round_limit().await != before
                        || self.consensus().pending_finality_history_request().await.is_some()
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
        self.consensus()
            .process_finality_vote_update_response(peer_pubkey, resp)
            .await
            .whatever_context("Failed to process finality vote update")?;
        Ok(())
    }
}
