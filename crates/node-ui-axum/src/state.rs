use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bfte_consensus_core::module::ModuleKind;
use bfte_db::Database;
use bfte_db::ctx::WriteTransactionCtx;
use bfte_db::error::DbResult;
use bfte_derive_secret::DeriveableSecret;
use bfte_module::module::DynModuleInit;
use bfte_node_shared_modules::WeakSharedModules;
use bfte_node_ui::{BaseUiApi, NodeUiApi};
use bfte_util_error::WhateverResult;

use crate::pass::PassHash;
use crate::tables;

mod getters;

pub(crate) struct UiStateNode {
    pub(crate) node_api: NodeUiApi,
    pub(crate) modules: WeakSharedModules,
}

#[derive(Clone)]
pub(crate) struct UiState {
    pub(crate) modules_inits: BTreeMap<ModuleKind, DynModuleInit>,
    pub(crate) base_api: BaseUiApi,
    pub(crate) node: Arc<tokio::sync::OnceCell<UiStateNode>>,
    pub(crate) pending_root_secret: Arc<std::sync::Mutex<Option<DeriveableSecret>>>,
    pub(crate) db: Arc<Database>,
    pub(crate) db_path: Option<PathBuf>,
    pub(crate) ui_pass_hash: Arc<std::sync::RwLock<PassHash>>,
    pub(crate) ui_pass_is_temporary: Arc<AtomicBool>,
    /// Serializes initial enrollment through persistence and publication.
    pub(crate) ui_pass_enrollment: Arc<tokio::sync::Mutex<()>>,
}

pub(crate) type ArcUiState = Arc<UiState>;

impl UiState {
    pub(crate) async fn new(
        db: Arc<Database>,
        modules_inits: BTreeMap<ModuleKind, DynModuleInit>,
        base_api: BaseUiApi,
        node_api: Option<NodeUiApi>,
        db_path: Option<std::path::PathBuf>,
        force_ui_password: Option<&str>,
        root_secret: Option<DeriveableSecret>,
    ) -> WhateverResult<Self> {
        // Initialize static tables
        Self::init_static(&db).await;

        // Get or generate UI password
        let (ui_pass_hash, ui_pass_is_temporary) =
            Self::get_or_generate_ui_pass_hash(&db, force_ui_password).await;

        let state = Self {
            base_api,
            node: Arc::new(tokio::sync::OnceCell::new()),
            pending_root_secret: Arc::new(std::sync::Mutex::new(root_secret)),
            ui_pass_hash: Arc::new(std::sync::RwLock::new(ui_pass_hash)),
            ui_pass_is_temporary: Arc::new(AtomicBool::new(ui_pass_is_temporary)),
            ui_pass_enrollment: Arc::new(tokio::sync::Mutex::new(())),
            db,
            db_path,
            modules_inits,
        };

        if let Some(node_api) = node_api {
            state
                .node
                .set(UiStateNode {
                    modules: node_api.get_modules()?,
                    node_api,
                })
                .map_err(|_| () /* Does not impl fmt::Debug */)
                .expect("Must be unset at this point");
        }

        Ok(state)
    }

    pub(crate) async fn init_static(db: &Database) {
        db.write_with_expect(|ctx| {
            Self::init_tables_tx(ctx)?;
            Ok(())
        })
        .await;
    }

    fn init_tables_tx(tx: &WriteTransactionCtx) -> DbResult<()> {
        tx.open_table(&tables::ui_pass_hash::TABLE)?;
        Ok(())
    }

    /// Check if node secret needs to be provided
    ///
    /// Returns false if we have a pending secret or if node is already
    /// initialized
    pub(crate) fn needs_secret_unlock(&self) -> WhateverResult<bool> {
        // If we have a pending root secret, no unlock needed
        if self
            .pending_root_secret
            .lock()
            .expect("Mutex poisoned")
            .is_some()
        {
            return Ok(false);
        }

        // If node is already initialized, no unlock needed
        if let Some(node) = self.node.get()
            && node.node_api.has_root_secret()?
        {
            return Ok(false);
        }

        // Otherwise, we need secret unlock
        Ok(true)
    }
}
