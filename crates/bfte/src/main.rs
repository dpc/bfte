use std::sync::Arc;

use bfte::Bfte;
use bfte_module_accounting::AccountingModuleInit;
use bfte_module_bitcoin_onchain::{BitcoinChainId, BitcoinOnchainModuleInit};
use bfte_module_meta::MetaModuleInit;
use bfte_util_error::{BoxedError, WhateverResult};
use snafu::Snafu;

#[derive(Debug, Snafu)]
#[snafu(transparent)]
struct CliError {
    source: BoxedError,
}

#[tokio::main]
#[snafu::report]
async fn main() -> WhateverResult<()> {
    Bfte::builder()
        .with_module_init(Arc::new(MetaModuleInit::new()))
        .with_module_init(Arc::new(AccountingModuleInit))
        .with_module_init(Arc::new(BitcoinOnchainModuleInit::new(
            BitcoinChainId::Mainnet,
        )))
        .with_module_init(Arc::new(BitcoinOnchainModuleInit::new(
            BitcoinChainId::Testnet4,
        )))
        .with_module_init(Arc::new(BitcoinOnchainModuleInit::new(
            BitcoinChainId::Signet4,
        )))
        .with_module_init(Arc::new(BitcoinOnchainModuleInit::new(
            BitcoinChainId::Mutinynet,
        )))
        .with_module_init(Arc::new(BitcoinOnchainModuleInit::new(
            BitcoinChainId::Regtest,
        )))
        .run()
        .await?;
    Ok(())
}
