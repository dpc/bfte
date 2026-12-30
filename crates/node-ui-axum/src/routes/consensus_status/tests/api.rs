use async_trait::async_trait;
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_derive_secret::DeriveableSecret;
use bfte_invite::Invite;
use bfte_node_shared_modules::WeakSharedModules;
use bfte_node_ui::{ConsensusHistoryEntry, INodeUiApi};
use bfte_util_error::WhateverResult;
use tokio::sync::watch;

/// Mutable watch sources exercising the same snapshot reader as both routes.
pub(super) struct StatusApi {
    pub round: watch::Sender<(BlockRound, bool)>,
    pub vote: watch::Sender<BlockRound>,
    pub consensus: watch::Sender<BlockRound>,
    pub ack: watch::Sender<BlockRound>,
}

impl StatusApi {
    pub fn new() -> Self {
        Self {
            round: watch::channel((10.into(), false)).0,
            vote: watch::channel(9.into()).0,
            consensus: watch::channel(8.into()).0,
            ack: watch::channel(7.into()).0,
        }
    }

    pub fn advance(&self) {
        self.round.send_replace((20.into(), true));
        self.vote.send_replace(19.into());
        self.consensus.send_replace(18.into());
        self.ack.send_replace(17.into());
    }
}

#[async_trait]
impl INodeUiApi for StatusApi {
    fn get_round_and_timeout_rx(&self) -> WhateverResult<watch::Receiver<(BlockRound, bool)>> {
        Ok(self.round.subscribe())
    }
    fn get_finality_self_vote_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        Ok(self.vote.subscribe())
    }
    fn get_finality_consensus_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        Ok(self.consensus.subscribe())
    }
    fn get_node_app_ack_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>> {
        Ok(self.ack.subscribe())
    }
    fn get_modules(&self) -> WhateverResult<WeakSharedModules> {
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
