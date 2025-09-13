mod logging;
mod opts;

use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr as _;
use std::sync::Arc;

use bfte_consensus_core::module::ModuleKind;
use bfte_derive_secret::DeriveableSecret;
use bfte_module::module::{DynModuleInit, IModuleInit};
use bfte_node::Node;
use bfte_node::derive_secret_ext::DeriveSecretExt as _;
use bfte_util_error::WhateverResult;
use clap::Parser as _;
use opts::{Commands, Opts};
use snafu::{OptionExt as _, ResultExt};

#[allow(dead_code)]
const LOG_TARGET: &str = "bfte::bin";

pub struct Bfte {
    _something: u32,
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
        logging::init_logging()?;

        let _ = modules_inits
            .insert(
                bfte_module_consensus_ctrl::KIND,
                Arc::new(bfte_module_consensus_ctrl::init::ConsensusCtrlModuleInit),
            )
            .is_none_or(|_| {
                panic!("Bfte has a redundant ConsensusCtrlModuleInit already inserted")
            });

        let mut opts = Opts::parse();

        let secret = if let Some(path) = opts.secret_path.as_ref() {
            Some(Self::read_secret_from_file(path).await?)
        } else {
            None
        };

        let peer_pubkey = secret.map(|root_secret| {
            root_secret
                .get_peer_seckey()
                .expect("Just created, must be root")
                .pubkey()
        });

        let db_path = if let Some(data_dir) = opts.data_dir {
            tokio::fs::create_dir_all(&data_dir)
                .await
                .whatever_context("Failed to create/open data dir")?;
            Some(data_dir.join("bfte.redb"))
        } else {
            None
        };

        let consensus_ctrl_module_init_consensus_version = modules_inits
            .get(&bfte_module_consensus_ctrl::KIND)
            .expect("Must have ConsensusCtrlModuleInit")
            .max_supported_version();

        let db = match opts.command {
            Commands::GenSecret => {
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

            Commands::Join { invite, run } => {
                let db = Arc::new(
                    Node::open_db(db_path)
                        .await
                        .whatever_context("Failed to open database")?,
                );

                bfte_node::Node::consensus_join_static(db.clone(), &invite, peer_pubkey)
                    .await
                    .whatever_context("Failed to join consensus")?;

                if !run {
                    return Ok(());
                }

                db
            }

            Commands::Init { extra_peers, run } => {
                let db = Arc::new(
                    Node::open_db(db_path)
                        .await
                        .whatever_context("Failed to open database")?,
                );

                bfte_node::Node::consensus_init_static(
                    db.clone(),
                    secret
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
                Node::open_db(db_path)
                    .await
                    .whatever_context("Failed to open database")?,
            ),
        };

        let secret = if let Some(secret) = secret {
            Some(secret)
        } else if opts.secret_ui_unlock {
            let (ui_pass_hash, is_temporary) = bfte_node::Node::get_or_generate_ui_pass_hash(
                &db,
                opts.force_ui_password.as_deref(),
            )
            .await;
            let (secret, new_password) =
                bfte_node_ui_axum::run_secret_unlock(opts.bind_ui, ui_pass_hash, is_temporary)
                    .await?;

            if let Some(new_pass) = new_password {
                opts.force_ui_password = Some(new_pass);
            }
            Some(secret)
        } else {
            None
        };

        bfte_node::Node::builder()
            .maybe_root_secret(secret)
            .maybe_force_ui_password(opts.force_ui_password)
            .db(db)
            .consensus_ctrl_module_init_consensus_version(
                consensus_ctrl_module_init_consensus_version,
            )
            .ui(Box::new({
                let modules_inits = modules_inits.clone();
                move |base_api, node_api, weak_shared_modules| {
                    Box::pin({
                        let modules_inits = modules_inits.clone();
                        async move {
                            bfte_node_ui_axum::run(
                                base_api,
                                node_api,
                                opts.bind_ui,
                                weak_shared_modules,
                                modules_inits,
                            )
                            .await
                        }
                    })
                }
            }))
            .app(Box::new(
                move |db, api, shared_modules, pending_transactions_tx| {
                    Box::pin({
                        let modules_inits = modules_inits.clone();
                        async move {
                            bfte_node_app::NodeApp::new(
                                db,
                                api,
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
            .build()
            .await
            .whatever_context("Failed to build node")?
            .run()
            .await
            .whatever_context("Failed to run node")?;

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
