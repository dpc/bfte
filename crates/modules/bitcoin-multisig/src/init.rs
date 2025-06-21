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

use super::BitcoinMultisigModule;
use crate::{CURRENT_VERSION_MAJOR, CURRENT_VERSION_MINOR};

pub struct BitcoinMultisigModuleInit {
    #[allow(dead_code)]
    chain_id: BitcoinChainId,
    display_name: String,
}

impl BitcoinMultisigModuleInit {
    pub fn new(chain_id: BitcoinChainId) -> Self {
        let display_name = format!("Bitcoin Multisig ({})", chain_id);
        Self {
            chain_id,
            display_name,
        }
    }
}

#[async_trait]
impl IModuleInit for BitcoinMultisigModuleInit {
    fn kind(&self) -> ModuleKind {
        // Use a different module kind for multisig - add offset to distinguish from
        // onchain We'll use a higher range (1000+) to avoid conflicts with
        // existing module kinds
        match self.chain_id {
            BitcoinChainId::Mainnet => ModuleKind::new(1017),
            BitcoinChainId::Testnet4 => ModuleKind::new(1019),
            BitcoinChainId::Signet4 => ModuleKind::new(1018),
            BitcoinChainId::Mutinynet => ModuleKind::new(1021),
            BitcoinChainId::Regtest => ModuleKind::new(1020),
        }
    }

    fn singleton(&self) -> bool {
        true
    }

    fn display_name(&self) -> &str {
        &self.display_name
    }

    fn dependencies(&self) -> Vec<ModuleKind> {
        vec![
            MODULE_KIND_ACCOUNTING,
            self.chain_id.to_module_kind(), // Depends on bitcoin-onchain
        ]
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
                BitcoinMultisigModule::init_db_tx(dbtx, args.module_consensus_version)
            })
            .await;

        let module = BitcoinMultisigModule {
            db: args.db,
            version: args.module_consensus_version,
        };

        Ok(Arc::new(module))
    }
}
