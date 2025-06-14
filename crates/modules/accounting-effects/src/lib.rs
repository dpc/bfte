use bfte_consensus_core::module::ModuleKind;
use bfte_module::effect::{EffectId, EffectKind};
use bfte_module::kinds::MODULE_KIND_ACCOUNTING;
use bincode::{Decode, Encode};
use serde::{Deserialize, Serialize};

pub const KIND: ModuleKind = MODULE_KIND_ACCOUNTING;

#[derive(Debug, Clone, Encode, Decode, Serialize, Deserialize)]
pub struct AccountingEffect {
    pub data: Vec<u8>,
}

impl EffectKind for AccountingEffect {
    const MODULE_KIND: ModuleKind = KIND;
    const EFFECT_ID: EffectId = EffectId::new(0);
}