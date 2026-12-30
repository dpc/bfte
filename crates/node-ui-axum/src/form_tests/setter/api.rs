use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_derive_secret::DeriveableSecret;
use bfte_invite::Invite;
use bfte_node_shared_modules::{SharedModules, WeakSharedModules};
use bfte_node_ui::{ConsensusHistoryEntry, INodeUiApi};
use bfte_util_error::WhateverResult;
use tokio::sync::watch;

/// Retain isolated modules and observe entry into the real stabilization wait.
pub(in crate::form_tests) struct SetterApi {
    /// Strong owner of the fixture modules.
    pub modules: SharedModules,
    /// Number of stabilization subscriptions.
    pub waits: AtomicUsize,
    /// Stable round source, held open until the handler times out.
    pub round: watch::Sender<(BlockRound, bool)>,
    /// Stable acknowledgement source.
    pub ack: watch::Sender<BlockRound>,
}

#[async_trait]
impl INodeUiApi for SetterApi {
    fn get_modules(&self) -> WhateverResult<WeakSharedModules> {
        Ok(self.modules.downgrade())
    }
    fn get_node_app_ack_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        self.waits.fetch_add(1, Ordering::SeqCst);
        Ok(self.ack.subscribe())
    }
    fn get_round_and_timeout_rx(&self) -> WhateverResult<watch::Receiver<(BlockRound, bool)>> {
        Ok(self.round.subscribe())
    }
    fn get_finality_self_vote_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        unreachable!()
    }
    fn get_finality_consensus_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        unreachable!()
    }
    fn has_root_secret(&self) -> WhateverResult<bool> {
        unreachable!()
    }
    async fn has_recorded_peer_pubkey(&self) -> WhateverResult<bool> {
        unreachable!()
    }
    async fn submit_secret(&self, _secret: DeriveableSecret) -> WhateverResult<()> {
        unreachable!()
    }
    fn is_database_ephemeral(&self) -> WhateverResult<bool> {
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
