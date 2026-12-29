use std::fmt;
use std::str::FromStr;

use bfte_consensus_core::bincode::CONSENSUS_BINCODE_CONFIG;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::signed::{Hashable, Signable};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_node_core::address::PeerAddress;
use bfte_util_bincode::decode_whole;
use bincode::{Decode, Encode};
use snafu::{ResultExt as _, Whatever};

#[derive(Clone, Debug, Encode, Decode)]
pub struct AddressUpdate {
    pub timestamp: Timestamp,
    pub peer_pubkey: PeerPubkey,
    pub addr: PeerAddress,
}

impl Hashable for AddressUpdate {}

impl Signable for AddressUpdate {
    type Context = ();
    const TAG: [u8; 4] = *b"adup";
}

impl fmt::Display for AddressUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_fmt(format_args!(
            "{}",
            data_encoding::BASE32_NOPAD.encode_display(
                &bincode::encode_to_vec(self, CONSENSUS_BINCODE_CONFIG).expect("Can't fail")
            )
        ))
    }
}

impl FromStr for AddressUpdate {
    type Err = Whatever;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bytes = data_encoding::BASE32_NOPAD
            .decode(s.as_bytes())
            .whatever_context("Failed to decode base32")?;
        decode_whole(&bytes, CONSENSUS_BINCODE_CONFIG).whatever_context("Failed to decode bincode")
    }
}
