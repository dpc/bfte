use std::convert::Infallible;
use std::future;
use std::sync::Arc;

use async_trait::async_trait;
use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::citem::transaction::Transaction;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_db::Database;
use bfte_node_app_core::{INodeAppApi, RunNodeAppFn};
use bfte_node_shared_modules::SharedModules;
use bfte_util_error::WhateverResult;
use bfte_util_error::fmt::FmtCompact as _;
use n0_future::task::AbortOnDropHandle;
use tokio::sync::watch;

use crate::Node;
use crate::handle::{NodeHandle, NodeRef};

struct NodeAppApi {
    handle: NodeHandle,
}

impl NodeAppApi {
    async fn node_ref_wait(&self) -> NodeRef<'_> {
        let Ok(node_ref) = self.handle.node_ref() else {
            future::pending().await
        };

        node_ref
    }
}

#[async_trait]
impl INodeAppApi for NodeAppApi {
    async fn get_consensus(&self) -> Arc<Consensus> {
        self.node_ref_wait().await.consensus().clone()
    }

    async fn ack_and_wait_next_block<'f>(
        &self,
        req_round: BlockRound,
    ) -> (BlockHeader, PeerPubkey, BlockPayloadRaw) {
        // The node owns the app task, so the task must not pin it while idle.
        let (consensus, ack) = {
            let node = self.node_ref_wait().await;
            (node.consensus().clone(), node.node_app_ack_tx.clone())
        };

        assert!(
            req_round <= consensus.application_processed_frontier().await,
            "application acknowledgement must not outrun committed effects"
        );
        ack.send_replace(req_round);
        drop(ack);
        let finalized = consensus.wait_next_finalized_block(req_round).await;
        let block = finalized.block.inner;
        let block_payload = finalized.payload;

        let params = consensus.get_consensus_params(block.round).await;

        let leader_idx = block.round.leader_idx(params.num_peers());

        let peer_pubkey = params
            .peers
            .as_slice()
            .get(leader_idx.as_usize())
            .expect("Must exist");

        (block, *peer_pubkey, block_payload)
    }
}

impl Node {
    pub(crate) fn spawn_app_task(
        handle: NodeHandle,
        db: Arc<Database>,
        peer_pubkey: PeerPubkey,
        app: RunNodeAppFn,
        shared_modules: SharedModules,
        pending_transactions_tx: watch::Sender<Vec<Transaction>>,
    ) -> AbortOnDropHandle<WhateverResult<Infallible>> {
        AbortOnDropHandle::new(tokio::spawn(async move {
            app(
                db,
                peer_pubkey,
                Arc::new(NodeAppApi { handle }),
                shared_modules,
                pending_transactions_tx,
            )
            .await
            .inspect_err(|err| {
                panic!("Node app level processing failed: {}", err.fmt_compact());
            })
        }))
    }
}
