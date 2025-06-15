use bfte_consensus_core::module::ModuleKind;
use bfte_module::kinds::{
    MODULE_KIND_BITCOIN_ONCHAIN_MAINNET, MODULE_KIND_BITCOIN_ONCHAIN_MUTINYNET,
    MODULE_KIND_BITCOIN_ONCHAIN_REGTEST, MODULE_KIND_BITCOIN_ONCHAIN_SIGNET4,
    MODULE_KIND_BITCOIN_ONCHAIN_TESTNET4,
};
use bincode::{Decode, Encode};
use serde::{Deserialize, Serialize};
use strum::Display;

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Display,
    Encode,
    Decode,
    Serialize,
    Deserialize,
)]
pub enum BitcoinChainId {
    Mainnet,
    Testnet4,
    Signet4,
    Mutinynet,
    Regtest,
}

impl BitcoinChainId {
    pub fn to_module_kind(self) -> ModuleKind {
        match self {
            BitcoinChainId::Mainnet => MODULE_KIND_BITCOIN_ONCHAIN_MAINNET,
            BitcoinChainId::Testnet4 => MODULE_KIND_BITCOIN_ONCHAIN_TESTNET4,
            BitcoinChainId::Signet4 => MODULE_KIND_BITCOIN_ONCHAIN_SIGNET4,
            BitcoinChainId::Mutinynet => MODULE_KIND_BITCOIN_ONCHAIN_MUTINYNET,
            BitcoinChainId::Regtest => MODULE_KIND_BITCOIN_ONCHAIN_REGTEST,
        }
    }
}
