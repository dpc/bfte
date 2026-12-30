use std::ops;

use bincode::error::DecodeError;
use bincode::{Decode, Encode};
use serde::{Deserialize, Serialize};

use crate::num_peers::{NumPeers, ToNumPeers, TooManyPeers};
use crate::peer::{InvalidPubkeyError, PeerPubkey};

/// A nonempty committee of usable voting keys in strictly increasing order.
#[derive(Debug, Clone, Encode, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<PeerPubkey>")]
pub struct PeerSet(Vec<PeerPubkey>);

/// A committee cannot assign exactly one index to each voting identity.
#[derive(Debug, snafu::Snafu)]
pub enum InvalidPeerSet {
    #[snafu(display("A committee needs at least one peer"))]
    Empty,
    #[snafu(display("Peer keys must be distinct and sorted"))]
    Noncanonical,
    #[snafu(transparent)]
    Capacity { source: TooManyPeers },
    #[snafu(display("Cannot use peer {key} as a committee voting key"))]
    InvalidKey {
        key: PeerPubkey,
        source: InvalidPubkeyError,
    },
}

/// Validate the original order without changing signed or persisted data.
impl TryFrom<Vec<PeerPubkey>> for PeerSet {
    type Error = InvalidPeerSet;

    fn try_from(keys: Vec<PeerPubkey>) -> Result<Self, Self::Error> {
        if keys.is_empty() {
            return Err(InvalidPeerSet::Empty);
        }
        NumPeers::check_capacity(keys.len())?;
        if !keys.is_sorted_by(|a, b| a < b) {
            return Err(InvalidPeerSet::Noncanonical);
        }
        for &key in &keys {
            key.check_committee_key()
                .map_err(|source| InvalidPeerSet::InvalidKey { key, source })?;
        }
        Ok(Self(keys))
    }
}

impl<C> Decode<C> for PeerSet {
    fn decode<D: bincode::de::Decoder<Context = C>>(decoder: &mut D) -> Result<Self, DecodeError> {
        let count = usize::decode(decoder)?;
        if !(1..=crate::num_peers::MAX_PEERS).contains(&count) {
            return Err(DecodeError::Other("Invalid committee size"));
        }
        let mut keys = Vec::with_capacity(count);
        for _ in 0..count {
            keys.push(PeerPubkey::decode(decoder)?);
        }
        Self::try_from(keys).map_err(|err| DecodeError::OtherString(err.to_string()))
    }
}

bincode::impl_borrow_decode!(PeerSet);

impl ops::Deref for PeerSet {
    type Target = [PeerPubkey];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl PeerSet {
    /// Build a committee from local input, counting repeated keys only once.
    pub fn new(peers: impl IntoIterator<Item = PeerPubkey>) -> Result<Self, InvalidPeerSet> {
        let mut keys: Vec<_> = peers.into_iter().collect();
        keys.sort_unstable();
        keys.dedup();
        Self::try_from(keys)
    }

    /// Return voting identities in peer-index order.
    pub fn as_slice(&self) -> &[PeerPubkey] {
        &self.0
    }
}

impl ToNumPeers for PeerSet {
    fn to_num_peers(&self) -> NumPeers {
        self.0.to_num_peers()
    }
}

impl IntoIterator for PeerSet {
    type Item = PeerPubkey;

    type IntoIter = <Vec<PeerPubkey> as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a> IntoIterator for &'a PeerSet {
    type Item = &'a PeerPubkey;

    type IntoIter = <&'a [PeerPubkey] as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.0.as_slice().iter()
    }
}

#[cfg(test)]
mod tests;
