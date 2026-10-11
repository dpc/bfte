use std::sync::Arc;

use bfte_consensus_core::bincode::CONSENSUS_BINCODE_CONFIG;
use bfte_consensus_core::citem::CItemRaw;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_util_bincode::decode_whole;
use bfte_util_error::WhateverResult;
use bincode::{Decode, Encode};
use serde::{Deserialize, Serialize};
use snafu::ResultExt as _;

use crate::value_digest::ValueDigest;

#[derive(Debug, Clone, Encode, Decode, Serialize, Deserialize)]
pub enum MetaCitem {
    /// A peer votes for a specific value for a given key
    ProposeValue { key: u8, value: Arc<[u8]> },
    /// Approve another peer's vote only while it contains the intended bytes.
    ApproveVote {
        /// Metadata key being approved.
        key: u8,
        /// Peer whose replicated vote supplies the value bytes.
        peer_pubkey: PeerPubkey,
        /// Commitment to the value authorized by the approving peer.
        value_digest: ValueDigest,
    },
}

impl MetaCitem {
    pub fn encode_to_raw(&self) -> CItemRaw {
        let serialized = bincode::encode_to_vec(self, CONSENSUS_BINCODE_CONFIG)
            .expect("encoding should not fail");
        CItemRaw(serialized.into())
    }

    pub fn decode_from_raw(citem_raw: &CItemRaw) -> WhateverResult<Self> {
        decode_whole(citem_raw, CONSENSUS_BINCODE_CONFIG)
            .whatever_context("Failed to decode CoreConsensusCitem")
    }
}
