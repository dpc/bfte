mod opts;

use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr as _;
use std::sync::Arc;

use async_trait::async_trait;
use bfte_consensus_core::module::ModuleKind;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_derive_secret::DeriveableSecret;
use bfte_invite::Invite;
use bfte_module::module::{DynModuleInit, IModuleInit};
use bfte_node::Node;
use bfte_node::bfte_consensus::consensus::{Consensus, OpenError};
use bfte_node::connection_pool::ConnectionPool;
use bfte_node::derive_secret_ext::DeriveSecretExt as _;
use bfte_node_ui::{IBaseUiApi, NodeUiApi};
use bfte_util_error::WhateverResult;
use clap::Parser as _;
use opts::{Commands, Opts};
use snafu::{OptionExt as _, ResultExt};
use tracing::info;

#[allow(dead_code)]
const LOG_TARGET: &str = "bfte::bin";

/// Builds and runs the BFTE CLI with the caller's modules.
///
/// Configure tracing before calling the builder's `run()` method. Enable
/// `bfte=info` to see the UI bind address and any temporary UI password.
pub struct Bfte {
    _something: u32,
}

pub struct BfteBaseUiApi {
    db: Arc<Database>,
    consensus_ctrl_module_init_consensus_version: ConsensusVersion,
    modules_inits: BTreeMap<ModuleKind, DynModuleInit>,
    public_mode: bool,
}

#[async_trait]
impl IBaseUiApi for BfteBaseUiApi {
    async fn open(
        &self,
        root_secret: Option<DeriveableSecret>,
    ) -> WhateverResult<Option<bfte_node_ui::NodeUiApi>> {
        let consensus = match Consensus::open(self.db.clone()).await {
            Ok(c) => c,
            Err(OpenError::NotInitialized) => return Ok(None),
            Err(error @ OpenError::InvalidStoredParams { .. }) => {
                return Err(error).whatever_context("Invalid consensus database");
            }
            Err(error @ OpenError::UnsupportedOpenDatabase) => {
                return Err(error).whatever_context(
                    "Legacy consensus database is incompatible; start a fresh federation",
                );
            }
        };

        Ok(Some(self.run(consensus, root_secret).await?))
    }

    async fn join(
        &self,
        invite: Invite,
        root_secret: DeriveableSecret,
    ) -> WhateverResult<bfte_node_ui::NodeUiApi> {
        let iroh_endpoint = ConnectionPool::make_iroh_endpoint(None, self.public_mode)
            .await
            .whatever_context("Failed to create iroh endpoint")?;
        let consensus =
            bfte_node::Node::consensus_join_static(self.db.clone(), &invite, iroh_endpoint)
                .await
                .with_whatever_context(|err| err.to_string())?;

        self.run(consensus, Some(root_secret)).await
    }

    async fn init(
        &self,
        root_secret: DeriveableSecret,
        extra_peers: Vec<PeerPubkey>,
    ) -> WhateverResult<NodeUiApi> {
        let consensus = bfte_node::Node::consensus_init_static(
            self.db.clone(),
            root_secret,
            extra_peers,
            self.consensus_ctrl_module_init_consensus_version,
        )
        .await
        .whatever_context("Failed to create consensus")?;

        self.run(consensus, Some(root_secret)).await
    }

    fn is_database_ephemeral(&self) -> bool {
        self.db.is_ephemeral()
    }
}

impl BfteBaseUiApi {
    pub async fn run(
        &self,
        consensus: Consensus,
        root_secret: Option<DeriveableSecret>,
    ) -> WhateverResult<bfte_node_ui::NodeUiApi> {
        let modules_inits = self.modules_inits.clone();
        let node = bfte_node::Node::open()
            .consensus(consensus)
            .maybe_root_secret(root_secret)
            .public_mode(self.public_mode)
            .app_fn(Box::new(
                move |db, peer_pubkey, api, shared_modules, pending_transactions_tx| {
                    Box::pin({
                        async move {
                            bfte_node_app::NodeApp::new(
                                db,
                                api,
                                peer_pubkey,
                                modules_inits,
                                shared_modules,
                                pending_transactions_tx,
                            )
                            .await
                            .run()
                            .await
                        }
                    })
                },
            ))
            .call()
            .await
            .whatever_context("Failed to build node")?;

        let node_ui_api = node.node_ui_api();

        tokio::spawn(async move { node.run().await.expect("Failed to run node") });

        Ok(node_ui_api)
    }
}
#[bon::bon]
impl Bfte {
    #[builder(finish_fn = run, start_fn = builder)]
    pub async fn build(
        #[builder(field)] mut modules_inits: BTreeMap<
            ModuleKind,
            Arc<dyn IModuleInit + Send + Sync>,
        >,
    ) -> WhateverResult<()> {
        let _ = modules_inits
            .insert(
                bfte_module_consensus_ctrl::KIND,
                Arc::new(bfte_module_consensus_ctrl::init::ConsensusCtrlModuleInit),
            )
            .is_none_or(|_| {
                panic!("Bfte has a redundant ConsensusCtrlModuleInit already inserted")
            });

        let opts = Opts::parse();

        if matches!(opts.command, Some(Commands::GenSecret)) {
            let root_seckey = DeriveableSecret::generate();
            let peer_seckey = root_seckey.get_peer_seckey().expect("Just generated");
            eprintln!("PeerId: {}", peer_seckey.pubkey());
            eprintln!();
            println!("{}", root_seckey.reveal_display());
            eprintln!();
            eprintln!(
                "This mnemonic is irrecoverable if lost. Please make a back up before using it!",
            );
            return Ok(());
        }

        let root_secret = if let Some(path) = opts.secret_path.as_ref() {
            info!(target: LOG_TARGET, path = %path.display(), "Secret provided from file");
            Some(Self::read_secret_from_file(path).await?)
        } else {
            None
        };

        let db_path = if opts.ephemeral {
            None
        } else if let Some(data_dir) = opts.data_dir {
            tokio::fs::create_dir_all(&data_dir)
                .await
                .whatever_context("Failed to create/open data dir")?;

            Some(data_dir.join("bfte.redb"))
        } else {
            // Default to home-relative state directory
            let state_dir = dirs::state_dir()
                .whatever_context("Failed to get user state directory")?
                .join("bfte");

            tokio::fs::create_dir_all(&state_dir)
                .await
                .whatever_context("Failed to create default state dir")?;

            Some(state_dir.join("bfte.redb"))
        };

        let consensus_ctrl_module_init_consensus_version = modules_inits
            .get(&bfte_module_consensus_ctrl::KIND)
            .expect("Must have ConsensusCtrlModuleInit")
            .max_supported_version();

        let db = match opts.command.unwrap_or(Commands::Run) {
            Commands::GenSecret => unreachable!("Handled before node setup"),

            Commands::Join { invite, run } => {
                let db = Arc::new(
                    Node::open_db(db_path.as_deref())
                        .await
                        .whatever_context("Failed to open database")?,
                );

                let iroh_endpoint = ConnectionPool::make_iroh_endpoint(None, opts.public)
                    .await
                    .whatever_context("Failed to create iroh endpoint")?;

                bfte_node::Node::consensus_join_static(db.clone(), &invite, iroh_endpoint)
                    .await
                    .whatever_context("Failed to join consensus")?;

                if !run {
                    return Ok(());
                }

                db
            }

            Commands::Init { extra_peers, run } => {
                let db = Arc::new(
                    Node::open_db(db_path.as_deref())
                        .await
                        .whatever_context("Failed to open database")?,
                );

                bfte_node::Node::consensus_init_static(
                    db.clone(),
                    root_secret
                        .whatever_context("Secret must be provided to create a new federation")?,
                    extra_peers,
                    consensus_ctrl_module_init_consensus_version,
                )
                .await
                .whatever_context("Failed to create consensus")?;

                if !run {
                    return Ok(());
                }

                db
            }

            Commands::Run => Arc::new(
                Node::open_db(db_path.as_deref())
                    .await
                    .whatever_context("Failed to open database")?,
            ),
        };

        let base_ui_api = Arc::new(BfteBaseUiApi {
            modules_inits: modules_inits.clone(),
            db: db.clone(),
            consensus_ctrl_module_init_consensus_version,
            public_mode: opts.public,
        });

        bfte_node_ui_axum::run(
            db,
            modules_inits,
            base_ui_api,
            opts.bind_ui,
            opts.force_ui_password.as_deref(),
            db_path,
            root_secret,
        )
        .await?;

        Ok(())
    }

    async fn read_secret_from_file(path: &Path) -> WhateverResult<DeriveableSecret> {
        DeriveableSecret::from_str(
            tokio::fs::read_to_string(path)
                .await
                .whatever_context("Failed to read secret file")?
                .trim(),
        )
        .whatever_context("Failed to parse secret")
    }
}

impl<BS: bfte_build_builder::State> BfteBuildBuilder<BS> {
    pub fn with_module_init(mut self, module_init: DynModuleInit) -> Self {
        let kind = module_init.kind();
        if self.modules_inits.insert(kind, module_init).is_some() {
            panic!("Multiple module inits of the same kind {kind}")
        }
        self
    }
}
