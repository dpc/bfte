use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_util_db::def_table;
use bincode::{Decode, Encode};

use crate::Secp256k1PublicKey;

def_table! {
    /// Own current consensus version
    ///
    /// This is used to detect version change, for the purpose
    /// of database migration.
    self_version: () => ConsensusVersion
}

def_table! {
    /// secp256k1 of peeers used for bitcoin onchain signing
    secp_pubkeys: PeerPubkey => Secp256k1PublicKey
}

/// A numeric (sequential) identifier for a group of peers (and their bitcoin
/// pubkeys) forming a multi-sig wallet where the Federation stores funds.
#[derive(Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct KeysetId(u64);

def_table! {
    /// Information about keysets
    ///
    /// When a new keyset is created, information about group of peers that will control
    /// Bitcoin onchain multisig wallet is written to this table.
    ///
    /// The latest (highest `KeysetId`) is said to be the "current" one.
    keysets: (KeysetId, PeerPubkey) => Secp256k1PublicKey
}

def_table! {
    /// Append only table of all utxos deposited into the federation
    txo_created: (KeysetId, Secp256k1PublicKey /* tweak_id */ ) => ()
}

def_table! {
    /// Append only table of all utxo already spent by the federation
    txo_spent: (KeysetId, Secp256k1PublicKey /* tweak_id */ ) => ()
}

def_table! {
    /// Mutable table of current state of all spendable
    txo_spendable: (KeysetId, Secp256k1PublicKey /* tweak_id */ ) => ()
}
