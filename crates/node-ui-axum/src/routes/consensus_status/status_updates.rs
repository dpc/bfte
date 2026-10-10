use bfte_consensus_core::block::BlockRound;
use bfte_node_ui::INodeUiApi;
use maud::Markup;
use snafu::ResultExt as _;
use tokio::sync::watch;

use super::render_values;
use crate::error::{OtherSnafu, RequestResult};

/// Latest-value subscriptions; slow clients coalesce changes rather than queue.
pub(super) struct StatusUpdates {
    /// Current consensus round and timeout flag.
    round: watch::Receiver<(BlockRound, bool)>,
    /// Local finality vote.
    vote: watch::Receiver<BlockRound>,
    /// Agreed finality round.
    consensus: watch::Receiver<BlockRound>,
    /// Application processing acknowledgement.
    ack: watch::Receiver<BlockRound>,
}

impl StatusUpdates {
    /// Subscribe before rendering so changes cannot be lost between snapshots.
    pub(super) fn new(api: &dyn INodeUiApi) -> RequestResult<Self> {
        Ok(Self {
            round: api.get_round_and_timeout_rx().context(OtherSnafu)?,
            vote: api.get_finality_self_vote_rx().context(OtherSnafu)?,
            consensus: api.get_finality_consensus_rx().context(OtherSnafu)?,
            ack: api.get_node_app_ack_rx().context(OtherSnafu)?,
        })
    }

    /// Render and mark each independently published value as observed.
    pub(super) fn render(&mut self) -> Markup {
        render_values(
            self.round.borrow_and_update().0,
            *self.vote.borrow_and_update(),
            *self.consensus.borrow_and_update(),
            *self.ack.borrow_and_update(),
        )
    }

    /// Wait for a changed value, ending the stream if a source shuts down.
    pub(super) async fn changed(&mut self) -> bool {
        tokio::select! {
            result = self.round.changed() => result.is_ok(),
            result = self.vote.changed() => result.is_ok(),
            result = self.consensus.changed() => result.is_ok(),
            result = self.ack.changed() => result.is_ok(),
        }
    }
}
