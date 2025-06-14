use async_trait::async_trait;
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::citem::{CItemRaw, InputRaw, OutputRaw};
use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_module::effect::{CItemEffect, ModuleCItemEffect};
use bfte_module::module::db::{DbResult, DbTxResult, ModuleDatabase, ModuleWriteTransactionCtx};
use bfte_module::module::IModule;
use bfte_util_error::Whatever;
use tokio::sync::watch;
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
impl IModule for BitcoinOnchainModule {
    async fn propose_citems_rx(&self) -> watch::Receiver<Vec<CItemRaw>> {
        todo!()
    }

    fn process_citem(
        &self,
        _dbtx: &ModuleWriteTransactionCtx,
        _round: BlockRound,
        _peer_pubkey: PeerPubkey,
        _peer_set: &PeerSet,
        _citem: &CItemRaw,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        todo!()
    }

    fn process_input(
        &self,
        _dbtx: &ModuleWriteTransactionCtx,
        _input: &InputRaw,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        todo!()
    }

    fn process_output(
        &self,
        _dbtx: &ModuleWriteTransactionCtx,
        _output: &OutputRaw,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        todo!()
    }

    fn process_effects(
        &self,
        _dbtx: &ModuleWriteTransactionCtx,
        _peer_set: &PeerSet,
        _effects: &[ModuleCItemEffect],
    ) -> DbTxResult<(), Whatever> {
        todo!()
    }
}