use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_util_db::def_table;

use crate::module::{BlockHeightHash, UserConfig};

def_table! {
    /// Own current consensus version
    ///
    /// This is used to detect version change, for the purpose
    /// of database migration.
    self_version: () => ConsensusVersion
}

def_table! {
    /// Latest current-tip vote of each peer, including votes for the agreed tip.
    ///
    /// Retaining accepted votes lets a peer replace its previous opinion rather
    /// than leaving stale dissent behind when it returns to the agreed tip.
    blocks_votes: PeerPubkey  => BlockHeightHash
}

def_table! {
    /// Tracks pending block proposals that this node wants to submit
    /// () -> block info we want to propose
    pending_block_proposal: () => BlockHeightHash
}

def_table! {
    /// The single current Bitcoin tip agreed by a quorum.
    ///
    /// A new quorum may skip heights, replace the hash at the same height, or
    /// move to a lower height. This is not block history or an ancestry proof.
    consensus_tip: () => BlockHeightHash
}

def_table! {
    /// User provided configuration
    user_config: () => UserConfig
}
