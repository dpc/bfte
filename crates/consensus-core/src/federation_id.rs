use bincode::{Decode, Encode};
use serde::{Deserialize, Serialize};

use crate::consensus_params::ConsensusParamsHash;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode, Serialize, Deserialize)]
pub struct FederationId(pub ConsensusParamsHash);

impl FederationId {
    pub fn new(consensus_params_hash: ConsensusParamsHash) -> Self {
        Self(consensus_params_hash)
    }

    pub fn consensus_params_hash(&self) -> ConsensusParamsHash {
        self.0
    }
}

impl From<ConsensusParamsHash> for FederationId {
    fn from(hash: ConsensusParamsHash) -> Self {
        Self(hash)
    }
}

impl From<FederationId> for ConsensusParamsHash {
    fn from(federation_id: FederationId) -> Self {
        federation_id.0
    }
}
