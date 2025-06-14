use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use bfte_consensus_core::module::ModuleKind;
use bfte_consensus_core::ver::{ConsensusVersion, ConsensusVersionMajor, ConsensusVersionMinor};
use bfte_module::module::{
    IModule, IModuleInit, ModuleInitArgs, ModuleInitResult, UnsupportedVersionSnafu,
};
use snafu::ensure;

use super::AccountingModule;
use crate::{CURRENT_VERSION_MAJOR, CURRENT_VERSION_MINOR, KIND};

pub struct AccountingModuleInit;

#[async_trait]
impl IModuleInit for AccountingModuleInit {
    fn kind(&self) -> ModuleKind {
        KIND
    }

    fn singleton(&self) -> bool {
        true
    }

    fn display_name(&self) -> &'static str {
        "Accounting"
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
                AccountingModule::init_db_tx(dbtx, args.module_consensus_version)
            })
            .await;

        let module = AccountingModule {
            db: args.db,
            version: args.module_consensus_version,
        };

        Ok(Arc::new(module))
    }
}
