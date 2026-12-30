// SPDX-License-Identifier: MIT

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bfte_consensus::consensus::BlockTimestamps;
use bfte_consensus_core::block::{BlockHeader, BlockRound};
use bfte_consensus_core::peer::PeerPubkey;
use bfte_derive_secret::DeriveableSecret;
use bfte_invite::Invite;
use bfte_node_shared_modules::WeakSharedModules;
use bfte_util_error::WhateverResult;
use tokio::select;
use tokio::sync::watch;
use tokio::time::timeout;

pub type RunUiFn = Box<
    dyn Fn(
            BaseUiApi,
            NodeUiApi,
            WeakSharedModules,
        ) -> Pin<Box<dyn Future<Output = WhateverResult<Infallible>> + Send>>
        + Send
        + Sync
        + 'static,
>;

pub type BaseUiApi = Arc<dyn IBaseUiApi + Send + Sync + 'static>;
pub type NodeUiApi = Arc<dyn INodeUiApi + Send + Sync + 'static>;

#[derive(Debug, Clone)]
pub struct ConsensusHistoryEntry {
    pub round: BlockRound,
    pub block_header: Option<BlockHeader>,
    /// Proposal signers when a block header is present; otherwise locally
    /// retained dummy voters.
    pub signatory_peers: Vec<PeerPubkey>,
    pub timestamps: Option<BlockTimestamps>,
}

/// Base UI API for authentication and basic UI functionality
#[async_trait]
pub trait IBaseUiApi {
    /// Open existing consensus
    ///
    /// ### Returns:
    ///
    /// None if not initialized.
    async fn open(
        &self,
        root_secret: Option<DeriveableSecret>,
    ) -> WhateverResult<Option<NodeUiApi>>;

    /// Join consensus using invite code
    async fn join(
        &self,
        invite: Invite,
        root_secret: DeriveableSecret,
    ) -> WhateverResult<NodeUiApi>;

    /// Initialize new consensus
    async fn init(
        &self,
        root_secret: DeriveableSecret,
        extra_peers: Vec<PeerPubkey>,
    ) -> WhateverResult<NodeUiApi>;

    fn is_database_ephemeral(&self) -> bool;
}

/// Full node UI API for node operations and consensus
#[async_trait]
pub trait INodeUiApi {
    fn get_modules(&self) -> WhateverResult<WeakSharedModules>;

    fn has_root_secret(&self) -> WhateverResult<bool>;
    async fn submit_secret(
        &self,
        secret: bfte_derive_secret::DeriveableSecret,
    ) -> WhateverResult<()>;
    fn is_database_ephemeral(&self) -> WhateverResult<bool>;

    fn get_round_and_timeout_rx(&self) -> WhateverResult<watch::Receiver<(BlockRound, bool)>>;
    fn get_finality_consensus_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>>;
    fn get_finality_self_vote_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>>;
    fn get_node_app_ack_rx(&self) -> WhateverResult<watch::Receiver<BlockRound>>;

    fn get_peer_pubkey(&self) -> WhateverResult<Option<PeerPubkey>>;
    async fn generate_invite_code(&self) -> WhateverResult<Invite>;

    async fn get_consensus_history(
        &self,
        limit: usize,
    ) -> WhateverResult<Vec<ConsensusHistoryEntry>>;

    async fn verify_peer_ok_to_add(&self, peer_pubkey: &PeerPubkey) -> WhateverResult<()>;
}

#[async_trait]
pub trait INodeUiApiExt {
    /// Wait for the app round processing to stabilize
    ///
    /// This is a loossy-goosy helper so that UI waits a little bit
    /// for consensus processing so it can display up to date results
    /// of user actions immediately.
    async fn wait_for_app_ack_stabilized(&self);
}

#[async_trait]
impl<T> INodeUiApiExt for T
where
    T: INodeUiApi + Sync + ?Sized,
{
    async fn wait_for_app_ack_stabilized(&self) {
        let Ok(mut app_ack_rx) = self.get_node_app_ack_rx() else {
            return;
        };
        let Ok(mut round_rx) = self.get_round_and_timeout_rx() else {
            return;
        };

        let start_ack_round = *app_ack_rx.borrow();

        loop {
            let cur_ack_round = *app_ack_rx.borrow();
            // If enough rounds was processed, we're most probably OK, and the thresholds
            // here are a bit loosey-goosy for the UI purposes anyway
            if start_ack_round.checked_add(50).expect("Can't fail") < cur_ack_round {
                return;
            }

            let timeout = timeout(Duration::from_millis(400), async {
                app_ack_rx.mark_unchanged();
                round_rx.mark_unchanged();
                select! {
                     res = app_ack_rx.changed() => { res.is_ok() }
                     res = round_rx.changed() => { res.is_ok() }
                }
            })
            .await;

            match timeout {
                // Round changed, we keep waiting
                Ok(true) => {}
                Err(_) | Ok(false) => return,
            }
        }
    }
}
