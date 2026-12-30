mod application_frontier;
mod ctx;
#[cfg(test)]
mod dummy_content_tests;
mod finish_round;
mod getters;
mod handle_finality_vote;
#[cfg(test)]
mod handle_finality_vote_tests;
mod handle_notarized_block;
mod handle_vote;
mod init;
#[cfg(test)]
mod init_tests;
#[cfg(test)]
mod instance_tests;
#[cfg(test)]
mod membership_tests;
mod timestamps;
#[cfg(test)]
mod timestamps_tests;
mod version;

use std::collections::BTreeMap;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::timestamp::Timestamp;
use bfte_db::Database;
use tokio::sync::watch;

pub use self::handle_notarized_block::ProcessNotarizedBlockError;
pub use self::handle_vote::ProcessVoteError;
pub use self::init::*;

const LOG_TARGET: &str = "bfte::consensus";

/// Timestamps for different phases of a block round
#[derive(Debug, Clone, Default)]
pub struct BlockTimestamps {
    /// When the block was first proposed (by us or received)
    pub proposed: Option<Timestamp>,
    /// When the first notarization for this round was observed and committed
    pub notarized: Option<Timestamp>,
    /// When the block round reached finalization
    pub finalized: Option<Timestamp>,
}

impl BlockTimestamps {
    /// Return microseconds between proposal and notarization if both timestamps
    /// exist and are in order.
    pub fn notarization_time_micros(&self) -> Option<u64> {
        self.notarized?
            .to_number()
            .checked_sub(self.proposed?.to_number())
    }

    /// Return microseconds between proposal and finalization if both timestamps
    /// exist and are in order.
    pub fn finalization_time_micros(&self) -> Option<u64> {
        self.finalized?
            .to_number()
            .checked_sub(self.proposed?.to_number())
    }
}

/// Handle of the core consensus processing
pub struct Consensus {
    /// Signature domain committed by the initial parameters, independent of
    /// later committees.
    federation_id: bfte_consensus_core::federation_id::FederationId,
    /// Database the consensus stores its state
    db: Arc<Database>,

    /// Own [`PeerPubkey`].
    ///
    /// Consensus can run without knowing the peer_pubkey, it will just not
    /// vote, but it will fetch blocks and votes and validate things.
    our_peer_pubkey: std::sync::OnceLock<PeerPubkey>,

    /// Channel end used to send notifications about new rounds
    current_round_with_timeout_tx: watch::Sender<(BlockRound, bool)>,
    /// Channel end used to receive notifications about new rounds
    current_round_with_timeout_rx: watch::Receiver<(BlockRound, bool)>,

    /// The consensus on the finality height
    ///
    /// Derived only from an activated certificate and connected available
    /// history.
    finality_consensus_tx: watch::Sender<BlockRound>,
    finality_consensus_rx: watch::Receiver<BlockRound>,

    /// Availability observation only: one past the last notarized block.
    /// This is never a finality attestation or signing authorization.
    finality_self_vote_tx: watch::Sender<BlockRound>,
    finality_self_vote_rx: watch::Receiver<BlockRound>,

    /// Notifications every new vote
    new_votes_tx: watch::Sender<()>,
    new_votes_rx: watch::Receiver<()>,

    /// Notifications every new proposal
    new_proposal_tx: watch::Sender<()>,
    new_proposal_rx: watch::Receiver<()>,

    /// Timestamp tracking for the last 1000 rounds
    /// Protected by mutex for thread-safe access
    round_timestamps: Arc<Mutex<BTreeMap<BlockRound, BlockTimestamps>>>,

    /// Base timeout in milliseconds for round timeouts (local per-node setting)
    base_timeout_millis: AtomicU64,
}
