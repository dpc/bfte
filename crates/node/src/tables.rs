use bfte_consensus_core::peer::PeerPubkey;
use bfte_util_db::def_table;

def_table! {
    /// Tracks pubkey used in the past
    peer_pubkey: () => PeerPubkey
}
