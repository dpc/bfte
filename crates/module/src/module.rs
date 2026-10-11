pub mod config;
pub mod db;

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use async_trait::async_trait;
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::citem::{CItemRaw, InputRaw, OutputRaw};
use bfte_consensus_core::module::{ModuleId, ModuleKind};
use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::ver::{ConsensusVersion, ConsensusVersionMajor, ConsensusVersionMinor};
use bfte_db::Database;
use bfte_db::error::{DbTxResult, TxSnafu};
use bfte_util_error::{Whatever, WhateverResult};
use bon::Builder;
use config::ModuleConfig;
use db::{ModuleDatabase, ModuleWriteTransactionCtx};
use derive_more::Deref;
pub use iroh_dpc_rpc;
use iroh_dpc_rpc::{RpcRead, RpcWrite};
use snafu::{OptionExt as _, ResultExt as _, Snafu, whatever};
use tokio::sync::watch;

use crate::effect::{CItemEffect, ModuleCItemEffect};

#[derive(Deref)]
pub struct DynModuleWithConfig {
    pub config: ModuleConfig,
    #[deref]
    pub inner: DynModule,
}

#[non_exhaustive]
pub struct ModuleInitArgs {
    pub db: ModuleDatabase,
    pub module_consensus_version: ConsensusVersion,
    pub peer_pubkey: PeerPubkey,
    /// Only ConsensusCtrl module should use this
    #[doc(hidden)]
    pub modules_inits: BTreeMap<ModuleKind, DynModuleInit>,
}

pub type DynModuleInit = Arc<dyn IModuleInit + Send + Sync>;

impl ModuleInitArgs {
    pub fn new(
        module_id: ModuleId,
        db: Arc<Database>,
        module_consensus_version: ConsensusVersion,
        modules_inits: BTreeMap<ModuleKind, DynModuleInit>,
        peer_pubkey: PeerPubkey,
    ) -> Self {
        Self {
            db: ModuleDatabase::new(module_id, db),
            module_consensus_version,
            peer_pubkey,
            modules_inits,
        }
    }
}

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum ModuleInitError {
    InvalidConfig,
    UnsupportedVersion {
        requested: ConsensusVersion,
        supported: ConsensusVersion,
    },
    Other,
}

pub type ModuleInitResult<T> = Result<T, ModuleInitError>;

pub type ModuleSupportedConsensusVersions = BTreeMap<ConsensusVersionMajor, ConsensusVersionMinor>;

/// Module "constructor"
#[async_trait]
pub trait IModuleInit: Any {
    fn kind(&self) -> ModuleKind;

    /// If true, this module kind can be installed only once in the federation
    fn singleton(&self) -> bool;

    fn display_name(&self) -> &str;

    /// All major consensus version supported by the module, with latest
    /// supported minor version for each
    fn supported_versions(&self) -> ModuleSupportedConsensusVersions;

    /// Module kinds that must be initialized before this module can be added
    fn dependencies(&self) -> Vec<ModuleKind> {
        vec![]
    }

    /// Max supported module consensus consesus version
    fn max_supported_version(&self) -> ConsensusVersion {
        let (major, minor) = self
            .supported_versions()
            .into_iter()
            .next_back()
            .expect("Must have at least one supported major version");

        ConsensusVersion::new(major, minor)
    }

    /// Create an instance of module for given arguments
    ///
    /// Note that in principle this might be called multiple times during the
    /// runtime, e.g. because the version changed.
    async fn init(
        &self,
        args: ModuleInitArgs,
    ) -> ModuleInitResult<Arc<dyn IModule + Send + Sync + 'static>>;
}

pub type DynModule = Arc<dyn IModule + Send + Sync>;

pub struct UiRpcInfo {
    /// Djot description of the rpc
    pub description_djot: String,

    /// A template to use for the arguments value
    pub args_template: serde_json::Value,
}

#[derive(Builder)]
pub struct UiValueInfo {
    /// Djot description of the rpc
    pub description_djot: String,

    /// Current value
    pub value: String,

    /// If the value should be grouped together in a section of some kind,
    /// they will have the same `group`.
    pub group: Option<String>,

    /// Can this value be modified using
    #[builder(default = false)]
    pub writable: bool,

    /// Should this value not be shown by default
    #[builder(default = false)]
    pub sensitive: bool,

    /// Possible values
    ///
    /// If non-empty, the user should choose only from these values.
    #[builder(default)]
    pub possible_values: BTreeSet<String>,
}

#[async_trait]
pub trait IModule: Any {
    /// Handle network rpc call
    async fn handle_network_rpc(&self, _send: RpcWrite, _recv: RpcRead) {}

    /// List rpcs available in this module
    ///
    /// The key is the name, and the value is the
    fn list_ui_rpcs(&self) -> BTreeMap<String, String> {
        BTreeMap::new()
    }

    /// Handle an rpc with `name` passing `args` and returning some value
    async fn handle_ui_rpc(
        &self,
        _name: &str,
        _args: serde_json::Value,
    ) -> WhateverResult<serde_json::Value> {
        whatever!("Unknown ui rpc")
    }

    /// Get values/info of all ui-values exposed by the module for the purpose
    /// of displaying in the UI
    async fn get_ui_values(&self) -> BTreeMap<String, UiValueInfo> {
        BTreeMap::new()
    }

    /// Attempt to change the value of of one the ui-values
    async fn set_ui_value(&self, _name: &str, _val: &str) -> WhateverResult<()> {
        whatever!("Unknown/unsettable ui value")
    }

    /// Get receiver of consensus item proposals
    ///
    /// Module should set this watch channel to the current consensus
    /// items it wishes to be published.
    ///
    /// The driver may select an order-preserving subset of whole items to fit
    /// the local block budget. This snapshot is not an atomic batch or a queue:
    /// selection does not acknowledge items, and deferred items must remain
    /// desired until application processing or an explicit local replacement.
    /// Encode operations requiring atomic inclusion in one item/transaction.
    /// Submission APIs must check `proposal::check_module_citem` from
    /// `bfte-consensus-core` before persisting new variable-size work.
    async fn propose_citems_rx(&self) -> Option<watch::Receiver<Vec<CItemRaw>>> {
        None
    }

    /// Process some consensus item
    ///
    /// If this function returns an error, it means that the transaction/citem
    /// is invalid and is ignored / should be discarded.
    ///
    /// Returns a list of effects caused by this citem
    fn process_citem(
        &self,
        _dbtx: &ModuleWriteTransactionCtx,
        _round: BlockRound,
        _peer_pubkey: PeerPubkey,
        _peer_set: &PeerSet,
        _citem: &CItemRaw,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        None.whatever_context("Does not support citems")
            .context(TxSnafu)
    }

    /// Process some transaction input
    ///
    /// Like [`Self::process_citem`], but for transaction inputs.
    fn process_input(
        &self,
        _dbtx: &ModuleWriteTransactionCtx,
        _input: &InputRaw,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        None.whatever_context("Does not support inputs")
            .context(TxSnafu)
    }

    /// Process some transaction input
    ///
    /// Like [`Self::process_citem`], but for transaction outputs.
    fn process_output(
        &self,
        _dbtx: &ModuleWriteTransactionCtx,
        _output: &OutputRaw,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        None.whatever_context("Does not support outputs")
            .context(TxSnafu)
    }

    /// Process all the effects generated by a processing of consensus items
    ///
    /// If this function returns an error, the whole transaction will be
    /// considered invalid, and the database transaction will NOT be
    /// committed.
    fn process_effects(
        &self,
        _dbtx: &ModuleWriteTransactionCtx,
        _peer_set: &PeerSet,
        _effects: &[ModuleCItemEffect],
    ) -> DbTxResult<(), Whatever> {
        Ok(())
    }
}
