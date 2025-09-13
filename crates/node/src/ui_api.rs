use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use async_trait::async_trait;
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_invite::Invite;
use bfte_node_shared_modules::WeakSharedModules;
use bfte_node_ui::{
    BaseUiApi, ConsensusHistoryEntry, IBaseUiApi, INodeUiApi, NodeUiApi as NodeUiApiType, RunUiFn,
};
use bfte_util_error::WhateverResult;
use iroh_dpc_rpc::bincode::RpcExtBincode as _;
use n0_future::task::AbortOnDropHandle;
use snafu::{OptionExt as _, ResultExt as _};
use tokio::sync::watch;

use crate::Node;
use crate::handle::{NodeHandle, NodeRef};

struct NodeUiApi {
    handle: NodeHandle,
}

impl NodeUiApi {
    fn node_ref(&self) -> WhateverResult<NodeRef<'_>> {
        self.handle
            .node_ref()
            .whatever_context("Node shutting down")
    }
}

#[async_trait]
impl IBaseUiApi for NodeUiApi {
    fn get_ui_password_hash(&self) -> WhateverResult<blake3::Hash> {
        Ok(*self
            .node_ref()?
            .ui_pass_hash()
            .lock()
            .expect("Locking failed"))
    }

    async fn change_ui_password(&self, pass: &str) -> WhateverResult<()> {
        self.node_ref()?.change_ui_pass(pass).await;
        Ok(())
    }

    fn is_ui_password_temporary(&self) -> WhateverResult<bool> {
        Ok(self
            .node_ref()?
            .ui_pass_is_temporary()
            .load(Ordering::Relaxed))
    }

    async fn submit_secret(
        &self,
        _secret: bfte_derive_secret::DeriveableSecret,
    ) -> WhateverResult<()> {
        Err("Secret submission not supported in normal mode")
            .whatever_context("Not in secret unlock mode")
    }
}

#[async_trait]
impl INodeUiApi for NodeUiApi {
    fn has_root_secret(&self) -> WhateverResult<bool> {
        Ok(self.node_ref()?.root_secret().is_some())
    }

    fn is_consensus_initialized(&self) -> WhateverResult<bool> {
        Ok(self.node_ref()?.consensus().is_some())
    }

    async fn consensus_init(&self, extra_peers: Vec<PeerPubkey>) -> WhateverResult<()> {
        Ok(self
            .node_ref()?
            .consensus_init(extra_peers)
            .await
            .whatever_context("Failed to init consensus")?)
    }
    async fn consensus_join(&self, invite: &Invite) -> WhateverResult<()> {
        Ok(self
            .node_ref()?
            .consensus_join(invite)
            .await
            .whatever_context("Failed to join consensus")?)
    }

    fn get_round_and_timeout_rx(&self) -> WhateverResult<watch::Receiver<(BlockRound, bool)>> {
        Ok(self
            .node_ref()?
            .consensus()
            .as_ref()
            .whatever_context("Consensus not initialized")?
            .current_round_with_timeout_rx())
    }

    fn get_finality_consensus_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        Ok(self
            .node_ref()?
            .consensus()
            .as_ref()
            .whatever_context("Consensus not initialized")?
            .finality_consensus_rx())
    }

    fn get_finality_self_vote_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        Ok(self
            .node_ref()?
            .consensus()
            .as_ref()
            .whatever_context("Consensus not initialized")?
            .finality_self_vote_rx())
    }

    fn get_node_app_ack_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        Ok(self.node_ref()?.node_app_ack_rx.clone())
    }

    fn get_peer_pubkey(&self) -> WhateverResult<Option<PeerPubkey>> {
        Ok(self.node_ref()?.peer_pubkey)
    }

    fn is_database_ephemeral(&self) -> WhateverResult<bool> {
        Ok(self.node_ref()?.db().is_ephemeral())
    }

    async fn generate_invite_code(&self) -> WhateverResult<Invite> {
        self.node_ref()?.generate_invite_code().await
    }

    async fn get_consensus_history(
        &self,
        limit: usize,
    ) -> WhateverResult<Vec<ConsensusHistoryEntry>> {
        let node_ref = self.node_ref()?;
        let consensus_option = node_ref.consensus();
        let consensus = consensus_option
            .as_ref()
            .whatever_context("Consensus not initialized")?;

        let history_data = consensus.get_consensus_history(limit).await;

        let history = history_data
            .into_iter()
            .map(
                |(round, block_header, signatory_peers)| ConsensusHistoryEntry {
                    round,
                    is_dummy: block_header.is_none(),
                    block_header,
                    signatory_peers,
                },
            )
            .collect();

        Ok(history)
    }

    async fn verify_peer_ok_to_add(&self, peer_pubkey: &PeerPubkey) -> WhateverResult<()> {
        let node_ref = self.node_ref()?;

        // Get our federation ID to send to the peer
        let consensus = node_ref.consensus();
        let consensus = consensus
            .as_ref()
            .whatever_context("Consensus not initialized")?;
        let (our_federation_id, _) = consensus.get_init_params_hash_and_len().await;

        // Try to connect to the peer and make a hello RPC call
        let mut conn = node_ref
            .connection_pool()
            .connect(*peer_pubkey)
            .await
            .whatever_context("Failed to connect to peer")?;

        // Send a hello RPC with our federation ID
        let request = crate::rpc::HelloRequest {
            federation_id: our_federation_id,
        };
        let response: crate::rpc::HelloResponse = conn
            .make_request_response_bincode(crate::rpc::RPC_ID_HELLO, request)
            .await
            .whatever_context("Failed to send hello RPC to peer")?;

        // Check if the peer's consensus params match ours
        match response.status {
            crate::rpc::HelloResponse::STATUS_MATCH => Ok(()),
            crate::rpc::HelloResponse::STATUS_NO_MATCH => {
                Err("Consensus parameters do not match - peer may be on a different federation")
                    .whatever_context("Consensus parameter mismatch")
            }
            status => Err(format!("Unknown status code from peer: {}", status))
                .whatever_context("Invalid hello response"),
        }
    }
}

impl Node {
    pub(crate) fn spawn_ui_task(
        handle: NodeHandle,
        ui: RunUiFn,
        shared_modules: WeakSharedModules,
    ) -> AbortOnDropHandle<WhateverResult<Infallible>> {
        let api = Arc::new(NodeUiApi { handle });
        let base_api: BaseUiApi = api.clone();
        let node_api: NodeUiApiType = api;

        AbortOnDropHandle::new(tokio::spawn(ui(base_api, node_api, shared_modules)))
    }
}
