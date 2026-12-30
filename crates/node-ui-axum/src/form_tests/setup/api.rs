use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_derive_secret::DeriveableSecret;
use bfte_invite::Invite;
use bfte_node_shared_modules::{SharedModules, WeakSharedModules};
use bfte_node_ui::{ConsensusHistoryEntry, IBaseUiApi, INodeUiApi, NodeUiApi};
use bfte_util_error::{WhateverResult, whatever2};
use tokio::sync::{oneshot, watch};

/// A test node with an independent recorded-identity flag and a locked runtime.
#[derive(Default)]
pub(super) struct SetupNode {
    /// Whether a previous unlock recorded the peer identity.
    pub(super) recorded: bool,
    /// The mnemonic received through the published-node API.
    pub(super) submitted: Mutex<Option<DeriveableSecret>>,
    /// Keeps the UI's weak module view alive.
    pub(super) modules: SharedModules,
}

#[async_trait]
impl INodeUiApi for SetupNode {
    fn get_modules(&self) -> WhateverResult<WeakSharedModules> {
        Ok(self.modules.downgrade())
    }

    fn has_root_secret(&self) -> WhateverResult<bool> {
        Ok(self.submitted.lock().unwrap().is_some())
    }

    async fn has_recorded_peer_pubkey(&self) -> WhateverResult<bool> {
        Ok(self.recorded)
    }

    async fn submit_secret(&self, secret: DeriveableSecret) -> WhateverResult<()> {
        *self.submitted.lock().unwrap() = Some(secret);
        Ok(())
    }

    fn is_database_ephemeral(&self) -> WhateverResult<bool> {
        unreachable!()
    }

    fn get_round_and_timeout_rx(&self) -> WhateverResult<watch::Receiver<(BlockRound, bool)>> {
        unreachable!()
    }

    fn get_finality_consensus_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        unreachable!()
    }

    fn get_finality_self_vote_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        unreachable!()
    }

    fn get_node_app_ack_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        unreachable!()
    }

    fn get_peer_pubkey(&self) -> WhateverResult<Option<PeerPubkey>> {
        unreachable!()
    }

    async fn generate_invite_code(&self) -> WhateverResult<Invite> {
        unreachable!()
    }

    async fn get_consensus_history(
        &self,
        _limit: usize,
    ) -> WhateverResult<Vec<ConsensusHistoryEntry>> {
        unreachable!()
    }

    async fn verify_peer_ok_to_add(&self, _peer_pubkey: &PeerPubkey) -> WhateverResult<()> {
        unreachable!()
    }
}

/// Blocks the first Create call so another request can arrive before
/// publication.
pub(super) struct GatedInit {
    /// Consumed on the first call; a retry gets to run without a gate.
    pub(super) gate: Mutex<Option<oneshot::Receiver<bool>>>,
}

#[async_trait]
impl IBaseUiApi for GatedInit {
    async fn open(
        &self,
        _root_secret: Option<DeriveableSecret>,
    ) -> WhateverResult<Option<NodeUiApi>> {
        unreachable!()
    }

    async fn join(
        &self,
        _invite: Invite,
        _root_secret: DeriveableSecret,
    ) -> WhateverResult<NodeUiApi> {
        unreachable!()
    }

    async fn init(
        &self,
        root_secret: DeriveableSecret,
        _extra_peers: Vec<PeerPubkey>,
    ) -> WhateverResult<NodeUiApi> {
        let gate = self.gate.lock().unwrap().take();
        if let Some(gate) = gate
            && !gate.await.unwrap()
        {
            return whatever2!("Fixture initialization failed");
        }
        Ok(Arc::new(SetupNode {
            recorded: true,
            submitted: Mutex::new(Some(root_secret)),
            ..SetupNode::default()
        }))
    }

    fn is_database_ephemeral(&self) -> bool {
        true
    }
}
