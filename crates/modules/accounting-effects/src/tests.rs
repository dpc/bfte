use bfte_module::effect::{EffectKind, EffectKindExt};

use super::{
    AccountingAmount, AccountingAsset, AccountingEquity, AccountingLiability, AccountingUnit,
};

#[test]
fn accounting_effect_ids_are_distinct() {
    assert!(AccountingLiability::EFFECT_ID != AccountingAsset::EFFECT_ID);
    assert!(AccountingLiability::EFFECT_ID != AccountingEquity::EFFECT_ID);
    assert!(AccountingAsset::EFFECT_ID != AccountingEquity::EFFECT_ID);
}

#[test]
fn liability_roundtrips_and_rejects_other_types() {
    let liability = AccountingLiability {
        unit: AccountingUnit(7),
        amount: AccountingAmount(1234),
    };
    let encoded = <AccountingLiability as EffectKindExt>::encode(&liability);
    let decoded = <AccountingLiability as EffectKindExt>::decode(&encoded).unwrap();

    assert_eq!(decoded.unit.0, liability.unit.0);
    assert_eq!(decoded.amount.0, liability.amount.0);
    assert!(<AccountingAsset as EffectKindExt>::decode(&encoded).is_err());
    assert!(<AccountingEquity as EffectKindExt>::decode(&encoded).is_err());
}

#[test]
fn asset_roundtrips_and_rejects_other_types() {
    let asset = AccountingAsset {
        unit: AccountingUnit(7),
        amount: AccountingAmount(1234),
    };
    let encoded = <AccountingAsset as EffectKindExt>::encode(&asset);
    let decoded = <AccountingAsset as EffectKindExt>::decode(&encoded).unwrap();

    assert_eq!(decoded.unit.0, asset.unit.0);
    assert_eq!(decoded.amount.0, asset.amount.0);
    assert!(<AccountingLiability as EffectKindExt>::decode(&encoded).is_err());
    assert!(<AccountingEquity as EffectKindExt>::decode(&encoded).is_err());
}

#[test]
fn equity_roundtrips_and_rejects_other_types() {
    let equity = AccountingEquity {
        unit: AccountingUnit(7),
        amount: AccountingAmount(1234),
    };
    let encoded = <AccountingEquity as EffectKindExt>::encode(&equity);
    let decoded = <AccountingEquity as EffectKindExt>::decode(&encoded).unwrap();

    assert_eq!(decoded.unit.0, equity.unit.0);
    assert_eq!(decoded.amount.0, equity.amount.0);
    assert!(<AccountingLiability as EffectKindExt>::decode(&encoded).is_err());
    assert!(<AccountingAsset as EffectKindExt>::decode(&encoded).is_err());
}
