use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use bfte_consensus_core::module::ModuleKind;
use bfte_consensus_core::ver::{ConsensusVersion, ConsensusVersionMajor, ConsensusVersionMinor};
use bfte_db::error::DbResult;
use bfte_module::kinds::MODULE_KIND_ACCOUNTING;
use bfte_module::module::db::ModuleWriteTransactionCtx;
use bfte_module::module::{
    IModule, IModuleInit, ModuleInitArgs, ModuleInitResult, UnsupportedVersionSnafu,
};
use bfte_module_bitcoin_onchain_common::BitcoinChainId;
use snafu::ensure;
use tracing::info;

use super::BitcoinOnchainModule;
use crate::{CURRENT_VERSION_MAJOR, CURRENT_VERSION_MINOR, LOG_TARGET, tables};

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
            .write_with_expect(|dbtx| Self::init_db_tx(dbtx, args.module_consensus_version))
            .await;

        // Initialize with stub bitcoind initially, will be replaced after config load
        let initial_bitcoind = std::sync::Arc::new(bfte_module_bitcoin_bitcoind::StubBitcoind)
            as std::sync::Arc<dyn bfte_module_bitcoin_bitcoind::Bitcoind + Send + Sync>;
        let bitcoind = std::sync::Arc::new(std::sync::RwLock::new(initial_bitcoind));

        let mut module = BitcoinOnchainModule::new(
            args.module_consensus_version,
            args.db,
            args.peer_pubkey,
            bitcoind,
            self.chain_id,
        )
        .await;

        // Initialize bitcoind with the loaded configuration
        if let Err(e) = module.reload_bitcoind().await {
            tracing::warn!(
                target: "bitcoin-onchain",
                err = %e,
                "Failed to initialize bitcoind with configuration, using stub"
            );
        }

        // Start the blockchain monitoring task
        module.start_blockchain_monitoring();

        Ok(Arc::new(module))
    }
}

impl BitcoinOnchainModuleInit {
    pub(crate) fn init_db_tx(
        dbtx: &ModuleWriteTransactionCtx,
        new_version: ConsensusVersion,
    ) -> DbResult<()> {
        dbtx.open_table(&tables::blocks_votes::TABLE)?;
        dbtx.open_table(&tables::pending_block_proposals::TABLE)?;
        dbtx.open_table(&tables::consensus_blocks::TABLE)?;
        dbtx.open_table(&tables::user_config::TABLE)?;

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
