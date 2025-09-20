use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_util_db::def_table;

use crate::module::{BlockHeightHash, UserConfig};
use crate::{BitcoinBlockHash, BitcoinHeight};

def_table! {
    /// Own current consensus version
    ///
    /// This is used to detect version change, for the purpose
    /// of database migration.
    self_version: () => ConsensusVersion
}

def_table! {
    /// Votes of each peer on the next block (height and hash)
    blocks_votes: PeerPubkey  => BlockHeightHash
}

def_table! {
    /// Tracks pending block proposals that this node wants to submit
    /// () -> block info we want to propose
    pending_block_proposals: () => BlockHeightHash
}

def_table! {
    /// Consensus on the block hash for each block height
    ///
    /// After consensus on the first block is established, every new block
    /// added to this table must be contiguous.
    consensus_blocks: BitcoinHeight => BitcoinBlockHash
}

def_table! {
    /// User provided configuration
    user_config: () => UserConfig
}
