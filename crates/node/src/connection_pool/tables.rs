use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::signed::Signed;
use bfte_util_db::def_table;

use crate::peer_address::AddressUpdate;

def_table! {
    /// Table to track latest address updates for given `PeerPubkey`
    peer_addresses: PeerPubkey => Signed<AddressUpdate>
}

def_table! {
    peer_addresses_we_track: PeerPubkey => ()
}

def_table! {
    peer_addresses_we_need: PeerPubkey => ()
}
