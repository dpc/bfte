use async_trait::async_trait;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_module::module::IModule;
use bfte_module::module::db::{DbResult, ModuleDatabase, ModuleWriteTransactionCtx};
use tracing::info;

use crate::{LOG_TARGET, tables};

pub struct BitcoinOnchainModule {
    #[allow(dead_code)]
    pub(crate) version: ConsensusVersion,
    pub(crate) db: ModuleDatabase,
}

impl BitcoinOnchainModule {
    pub(crate) fn init_db_tx(
        dbtx: &ModuleWriteTransactionCtx,
        new_version: ConsensusVersion,
    ) -> DbResult<()> {
        {
            let mut tbl = dbtx.open_table(&tables::self_version::TABLE)?;

            if let Some(prev_version) = tbl.get(&())?.map(|v| v.value()) {
                if prev_version != new_version {
                    info!(target: LOG_TARGET, %prev_version, %new_version, "Version upgrade");
                    // Potential db migrations go here
                }
            }
            tbl.insert(&(), &new_version)?;
        }
        Ok(())
    }
}

#[async_trait]
impl IModule for BitcoinOnchainModule {}
