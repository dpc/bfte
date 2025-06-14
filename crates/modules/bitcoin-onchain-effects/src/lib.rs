use bfte_consensus_core::module::ModuleKind;
use bfte_module::effect::{EffectId, EffectKind};
use bfte_module::kinds::MODULE_KIND_BITCOIN_ONCHAIN_GENERAL;
use bfte_module_bitcoin_onchain_common::BitcoinChainId;
use bincode::{Decode, Encode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Encode, Decode, Serialize, Deserialize)]
pub struct BitcoinOnchainEffect {
    pub chain_id: BitcoinChainId,
}

impl EffectKind for BitcoinOnchainEffect {
    const MODULE_KIND: ModuleKind = MODULE_KIND_BITCOIN_ONCHAIN_GENERAL;
    const EFFECT_ID: EffectId = EffectId::new(0);
}
