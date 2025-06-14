use bfte_consensus_core::module::ModuleKind;

pub const MODULE_KIND_CONSENSUS_CTRL: ModuleKind = ModuleKind::new(0);
pub const MODULE_KIND_META: ModuleKind = ModuleKind::new(1);
pub const MODULE_KIND_ACCOUNTING: ModuleKind = ModuleKind::new(2);

pub const MODULE_KIND_BITCOIN_ONCHAIN_GENERAL: ModuleKind = ModuleKind::new(16);
pub const MODULE_KIND_BITCOIN_ONCHAIN_MAINNET: ModuleKind = ModuleKind::new(17);
pub const MODULE_KIND_BITCOIN_ONCHAIN_SIGNET4: ModuleKind = ModuleKind::new(18);
pub const MODULE_KIND_BITCOIN_ONCHAIN_TESTNET4: ModuleKind = ModuleKind::new(19);
pub const MODULE_KIND_BITCOIN_ONCHAIN_REGTEST: ModuleKind = ModuleKind::new(20);
pub const MODULE_KIND_BITCOIN_ONCHAIN_MUTINYNET: ModuleKind = ModuleKind::new(21);
