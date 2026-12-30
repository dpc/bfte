use std::sync::Arc;

use async_trait::async_trait;
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_invite::Invite;
use bfte_node_shared_modules::WeakSharedModules;
use bfte_node_ui::ConsensusHistoryEntry;
use bfte_util_error::WhateverResult;
use snafu::ResultExt as _;
use tokio::sync::watch;

use crate::handle::{NodeHandle, NodeRef};
use crate::{Node, tables};

struct NodeUiApi {
    handle: NodeHandle,
}

impl Node {
    pub fn node_ui_api(&self) -> bfte_node_ui::NodeUiApi {
        Arc::new(NodeUiApi {
            handle: self.handle.clone(),
        })
    }
}
impl NodeUiApi {
    fn node_ref(&self) -> WhateverResult<NodeRef<'_>> {
        self.handle
            .node_ref()
            .whatever_context("Node shutting down")
    }
}

#[async_trait]
impl bfte_node_ui::INodeUiApi for NodeUiApi {
    fn has_root_secret(&self) -> WhateverResult<bool> {
        Ok(self.node_ref()?.root_secret().is_some())
    }

    async fn has_recorded_peer_pubkey(&self) -> WhateverResult<bool> {
        self.handle
            .db()
            .whatever_context("Node shutting down")?
            .read_with(|tx| {
                Ok(tx
                    .open_table(&tables::peer_pubkey::TABLE)?
                    .get(&())?
                    .is_some())
            })
            .await
            .whatever_context("Failed to read recorded peer identity")
    }

    async fn submit_secret(
        &self,
        secret: bfte_derive_secret::DeriveableSecret,
    ) -> WhateverResult<()> {
        Ok(self.node_ref()?.unlock_secret(secret).await?)
    }

    fn get_modules(&self) -> WhateverResult<WeakSharedModules> {
        Ok(self.node_ref()?.weak_shared_modules.clone())
    }

    fn get_round_and_timeout_rx(&self) -> WhateverResult<watch::Receiver<(BlockRound, bool)>> {
        Ok(self.node_ref()?.consensus().current_round_with_timeout_rx())
    }

    fn get_finality_consensus_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        Ok(self.node_ref()?.consensus().finality_consensus_rx())
    }

    fn get_finality_self_vote_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        Ok(self.node_ref()?.consensus().finality_self_vote_rx())
    }

    fn get_node_app_ack_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        Ok(self.node_ref()?.node_app_ack_rx.clone())
    }

    fn get_peer_pubkey(&self) -> WhateverResult<Option<PeerPubkey>> {
        Ok(self.node_ref()?.peer_pubkey())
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
        let consensus = node_ref.consensus();

        let history_data = consensus.get_consensus_history(limit).await;

        let history = history_data
            .into_iter()
            .map(
                |(round, block_header, signatory_peers)| ConsensusHistoryEntry {
                    round,
                    block_header,
                    signatory_peers,
                    timestamps: consensus.get_round_timestamps(round),
                },
            )
            .collect();

        Ok(history)
    }

    async fn verify_peer_ok_to_add(&self, peer_pubkey: &PeerPubkey) -> WhateverResult<()> {
        let node_ref = self.node_ref()?;

        // Try to connect to the peer and make a hello RPC call
        let _conn = node_ref
            .connection_pool()
            .read()
            .await
            .connect(*peer_pubkey)
            .await
            .whatever_context("Failed to verify peer")?;

        Ok(())
    }
}
