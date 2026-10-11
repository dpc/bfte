use bfte_consensus_core::module::ModuleKind;
use bfte_module::effect::{EffectId, EffectKind};
use bfte_module::kinds::MODULE_KIND_ACCOUNTING;
use bincode::{Decode, Encode};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

pub const KIND: ModuleKind = MODULE_KIND_ACCOUNTING;

/// An unit of account
///
/// Since federation can deal with multiple units of accounting,
/// each has an unique identifier.
#[derive(Debug, Clone, Encode, Decode, Serialize, Deserialize)]
pub struct AccountingUnit(u64);

/// An amount of given [`AccountingUnit`]
#[derive(Debug, Clone, Encode, Decode, Serialize, Deserialize)]
pub struct AccountingAmount(u64);

/// A new liability was created
///
/// Unlike most effects this effect is supposed to be emitted by
/// other modules, for the `accounting` module to handle.
///
/// Modules suppose to emit this (and similar) effects so the
/// accounting module can verify accounting and reject transactions
/// which are invalid due to unbalanced inputs/outputs.
#[derive(Debug, Clone, Encode, Decode, Serialize, Deserialize)]
pub struct AccountingLiability {
    pub unit: AccountingUnit,
    pub amount: AccountingAmount,
}

/// A new asset was created
///
/// See [`AccountingLiability`] for more info.
#[derive(Debug, Clone, Encode, Decode, Serialize, Deserialize)]
pub struct AccountingAsset {
    pub unit: AccountingUnit,
    pub amount: AccountingAmount,
}

/// Equity (funds belonging to Federation itself) was created
///
/// See [`AccountingLiability`] for more info.
#[derive(Debug, Clone, Encode, Decode, Serialize, Deserialize)]
pub struct AccountingEquity {
    pub unit: AccountingUnit,
    pub amount: AccountingAmount,
}

impl EffectKind for AccountingLiability {
    const MODULE_KIND: ModuleKind = KIND;
    const EFFECT_ID: EffectId = EffectId::new(0);
}

impl EffectKind for AccountingAsset {
    const MODULE_KIND: ModuleKind = KIND;
    const EFFECT_ID: EffectId = EffectId::new(1);
}

impl EffectKind for AccountingEquity {
    const MODULE_KIND: ModuleKind = KIND;
    const EFFECT_ID: EffectId = EffectId::new(2);
}
