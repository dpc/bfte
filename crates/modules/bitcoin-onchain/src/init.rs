use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use bfte_consensus_core::module::ModuleKind;
use bfte_consensus_core::ver::{ConsensusVersion, ConsensusVersionMajor, ConsensusVersionMinor};
use bfte_module::kinds::MODULE_KIND_ACCOUNTING;
use bfte_module::module::{
    IModule, IModuleInit, ModuleInitArgs, ModuleInitResult, UnsupportedVersionSnafu,
};
use bfte_module_bitcoin_onchain_common::BitcoinChainId;
use snafu::ensure;

use super::BitcoinOnchainModule;
use crate::{CURRENT_VERSION_MAJOR, CURRENT_VERSION_MINOR};

pub struct BitcoinOnchainModuleInit {
    #[allow(dead_code)]
    chain_id: BitcoinChainId,
    display_name: String,
}

impl BitcoinOnchainModuleInit {
    pub fn new(chain_id: BitcoinChainId) -> Self {
        let display_name = format!("Bitcoin Onchain ({})", chain_id);
        Self {
            chain_id,
            display_name,
        }
    }
}

#[async_trait]
impl IModuleInit for BitcoinOnchainModuleInit {
    fn kind(&self) -> ModuleKind {
        self.chain_id.to_module_kind()
    }

    fn singleton(&self) -> bool {
        true
    }

    fn display_name(&self) -> &str {
        &self.display_name
    }

    fn dependencies(&self) -> Vec<ModuleKind> {
        vec![MODULE_KIND_ACCOUNTING]
    }

    fn supported_versions(&self) -> BTreeMap<ConsensusVersionMajor, ConsensusVersionMinor> {
        BTreeMap::from([(CURRENT_VERSION_MAJOR, CURRENT_VERSION_MINOR)])
    }

    async fn init(
        &self,
        args: ModuleInitArgs,
    ) -> ModuleInitResult<Arc<dyn IModule + Send + Sync + 'static>> {
        ensure!(
            args.module_consensus_version.major() == CURRENT_VERSION_MAJOR
                && args.module_consensus_version.minor() <= CURRENT_VERSION_MINOR,
            UnsupportedVersionSnafu {
                requested: args.module_consensus_version,
                supported: ConsensusVersion::new(CURRENT_VERSION_MAJOR, CURRENT_VERSION_MINOR),
            }
        );

        args.db
            .write_with_expect(|dbtx| {
                BitcoinOnchainModule::init_db_tx(dbtx, args.module_consensus_version)
            })
            .await;

        // TODO: Get bitcoind instance from configuration or inject it
        let bitcoind = std::sync::Arc::new(bfte_module_bitcoin_bitcoind::StubBitcoind);

        let mut module = BitcoinOnchainModule::new(
            args.module_consensus_version,
            args.db,
            args.peer_pubkey,
            bitcoind,
            self.chain_id,
        );

        // Load configuration from database
        module.load_config().await;

        // Start the blockchain monitoring task
        module.start_blockchain_monitoring();

        Ok(Arc::new(module))
    }
}
