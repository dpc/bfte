mod getters;
mod init;

use std::convert::Infallible;
use std::option::Option;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::citem::transaction::Transaction;
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::federation_id::FederationId;
use bfte_consensus_core::module::ModuleId;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::peer_set::{InvalidPeerSet, PeerSet};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_db::error::{DbError, DbTxError, TxSnafu};
use bfte_derive_secret::{DeriveableSecret, LevelError};
use bfte_node_app_core::RunNodeAppFn;
use bfte_node_shared_modules::{SharedModules, WeakSharedModules};
use bfte_util_error::fmt::FmtCompact as _;
use bfte_util_error::{Whatever, WhateverResult};
use bfte_util_fmt_opt::AsFmtOption as _;
use connection_pool::{ALPN_BFTE_V2, ConnectionPool};
use derive_secret_ext::DeriveSecretExt as _;
use handle::NodeHandle;
use iroh::protocol::Router;
use n0_future::task::AbortOnDropHandle;
use snafu::{ResultExt as _, Snafu, whatever};
use tokio::sync::{Mutex, watch};
use tokio::task::JoinSet;
use tracing::{debug, info, warn};

use crate::{LOG_TARGET, connection_pool, derive_secret_ext, handle, rpc_server, tables};

/// Things that are set/created when the root_secret is provided
/// and the node gets unlocked.
pub struct NodeUnlocked {
    root_secret: DeriveableSecret,
    pub(crate) peer_pubkey: PeerPubkey,

    #[allow(dead_code /* only for drop */)]
    app_task: Option<AbortOnDropHandle<WhateverResult<Infallible>>>,
}

pub struct Node {
    #[allow(dead_code)]
    /// Weak handle to self
    pub(crate) handle: NodeHandle,
    /// Raw version of [`handle`]
    handle_raw: Weak<Node>,

    /// database everything is in
    db: Arc<Database>,

    unlocked: tokio::sync::OnceCell<NodeUnlocked>,

    /// Iroh router handling rpcs
    #[allow(dead_code /* only for drop */)]
    iroh_router: iroh::protocol::Router,

    /// Consensus database and logic
    consensus: Arc<Consensus>,

    /// Connection pool (wrapped in RwLock for recreation on secret unlock)
    connection_pool: Arc<tokio::sync::RwLock<Arc<ConnectionPool>>>,
    connection_pool_is_permanent: AtomicBool,

    /// When true, allows direct IP connections (exposes IP address).
    /// When false (default), uses relay-only mode for privacy.
    public_mode: bool,

    /// Block round acknowledged by the node app processing
    pub(crate) node_app_ack_rx: watch::Receiver<BlockRound>,
    pub(crate) node_app_ack_tx: watch::Sender<BlockRound>,

    /// First module packed in our previous local module proposal.
    pub(crate) proposal_cursor: std::sync::Mutex<Option<ModuleId>>,

    pub(crate) pending_transactions_rx: watch::Receiver<Vec<Transaction>>,
    pub(crate) pending_transactions_tx: watch::Sender<Vec<Transaction>>,

    /// Serialize bounded ancestry fetches across all peer query tasks.
    pub(crate) history_recovery: Mutex<()>,

    /// `take()`n after node-app is started
    app_fn: std::sync::Mutex<Option<RunNodeAppFn>>,

    /// `take()`n after node-app is started
    pub(crate) shared_modules: std::sync::Mutex<Option<SharedModules>>,

    pub(crate) weak_shared_modules: WeakSharedModules,
}

#[derive(Debug, Snafu)]
pub enum NodeInitError {
    #[snafu(transparent)]
    Clock {
        source: bfte_consensus_core::timestamp::TimestampError,
    },
    #[snafu(transparent)]
    InvalidCommittee {
        source: InvalidPeerSet,
    },
    Db {
        source: DbError,
    },
    #[snafu(transparent)]
    Secret {
        source: LevelError,
    },
    NoSecret,
    IrohEndpoint {
        source: anyhow::Error,
    },
    IrohRouter {
        source: Whatever,
    },
    #[snafu(transparent)]
    ConsensusOpen {
        source: bfte_consensus::consensus::OpenError,
    },
    #[snafu(transparent)]
    ConsensusInit {
        source: bfte_consensus::consensus::InitError,
    },
}

pub type NodeInitResult<T> = Result<T, NodeInitError>;

#[derive(Debug, Snafu)]
pub enum UnlockSecretError {
    PeerPubkeyMismatch {
        stored: PeerPubkey,
        current: PeerPubkey,
    },
}

#[bon::bon]
impl Node {
    pub async fn open_db(db_path: Option<&Path>) -> NodeInitResult<Database> {
        let db = if let Some(db_path) = db_path {
            info!(target: LOG_TARGET, path = %db_path.display(), "Opening redb database…");
            Database::open(db_path).await.context(DbSnafu)?
        } else {
            warn!(target: LOG_TARGET, "Using ephemeral in-memory database!");
            Database::new_in_memory().await.context(DbSnafu)?
        };

        db.write_with_expect(Self::init_tables_tx).await;

        Ok(db)
    }

    async fn create_initial_connection_pool(
        db: Arc<Database>,
        federation_id: FederationId,
        root_secret: Option<DeriveableSecret>,
        public_mode: bool,
    ) -> NodeInitResult<(Arc<ConnectionPool>, AtomicBool)> {
        let iroh_secret = if let Some(root_secret) = root_secret {
            Some(root_secret.get_iroh_secret()?)
        } else {
            None
        };
        let iroh_endpoint = ConnectionPool::make_iroh_endpoint(iroh_secret.clone(), public_mode)
            .await
            .context(IrohEndpointSnafu)?;
        Ok((
            ConnectionPool::new(db, iroh_endpoint, federation_id).await,
            AtomicBool::new(iroh_secret.is_some()),
        ))
    }

    async fn recreate_connection_pool(
        db: Arc<Database>,
        federation_id: FederationId,
        root_secret: DeriveableSecret,
        public_mode: bool,
    ) -> WhateverResult<Arc<ConnectionPool>> {
        let iroh_secret = Some(
            root_secret
                .get_iroh_secret()
                .whatever_context("Failed to derive Iroh secret")?,
        );
        let iroh_endpoint = ConnectionPool::make_iroh_endpoint(iroh_secret, public_mode)
            .await
            .whatever_context("Failed to create secret-derived Iroh endpoint")?;

        Ok(ConnectionPool::new(db, iroh_endpoint, federation_id).await)
    }

    #[builder]
    pub async fn open(
        consensus: Consensus,
        app_fn: Option<RunNodeAppFn>,
        root_secret: Option<DeriveableSecret>,
        /// When true, allows direct IP connections (exposes IP address).
        /// When false (default), uses relay-only mode for privacy.
        #[builder(default = false)]
        public_mode: bool,
    ) -> NodeInitResult<Arc<Self>> {
        let federation_id = consensus.federation_id();
        let db = consensus.db().clone();
        Self::init_static(&db).await;

        let (connection_pool, connection_pool_is_permanent) = Self::create_initial_connection_pool(
            db.clone(),
            federation_id,
            root_secret,
            public_mode,
        )
        .await?;

        let node = Self::with_connection_pool(
            consensus,
            app_fn,
            public_mode,
            connection_pool,
            connection_pool_is_permanent,
        );

        // If root_secret is provided, unlock the node immediately
        if let Some(root_secret) = root_secret {
            node.unlock_secret(root_secret)
                .await
                .context(IrohRouterSnafu)?;
        }

        Ok(node)
    }
}

impl Node {
    /// Attach the RPC router to the pool's endpoint before starting node
    /// workers. Initialize the node tables first and use a pool backed by the
    /// same database and federation ID as consensus.
    pub(crate) fn with_connection_pool(
        consensus: Consensus,
        app_fn: Option<RunNodeAppFn>,
        public_mode: bool,
        connection_pool: Arc<ConnectionPool>,
        connection_pool_is_permanent: AtomicBool,
    ) -> Arc<Self> {
        Arc::new_cyclic(|weak| {
            let shared_modules = SharedModules::default();

            let handle = NodeHandle::from(weak.clone());
            let iroh_router =
                Self::make_iroh_router(handle.clone(), connection_pool.endpoint().clone());

            let (pending_transactions_tx, pending_transactions_rx) = watch::channel(vec![]);
            let (node_app_ack_tx, node_app_ack_rx) = watch::channel(BlockRound::ZERO);

            Node {
                handle: handle.clone(),
                handle_raw: weak.clone(),
                iroh_router,
                db: consensus.db().clone(),
                connection_pool: Arc::new(tokio::sync::RwLock::new(connection_pool)),
                connection_pool_is_permanent,
                public_mode,
                unlocked: tokio::sync::OnceCell::new(),
                consensus: Arc::new(consensus),
                history_recovery: Mutex::new(()),
                app_fn: std::sync::Mutex::new(app_fn),
                weak_shared_modules: shared_modules.downgrade(),
                shared_modules: std::sync::Mutex::new(Some(shared_modules)),
                node_app_ack_rx,
                node_app_ack_tx,
                proposal_cursor: Default::default(),
                pending_transactions_rx,
                pending_transactions_tx,
            }
        })
    }

    pub(crate) async fn init_static(db: &Database) {
        db.write_with_expect(|ctx| {
            Self::init_tables_tx(ctx)?;
            Ok(())
        })
        .await;
    }

    pub async fn unlock_secret(&self, root_secret: DeriveableSecret) -> WhateverResult<()> {
        if let Some(unlocked) = self.unlocked.get() {
            if unlocked
                .root_secret
                .get_peer_seckey()
                .whatever_context("Invalid seckey")?
                .pubkey()
                == root_secret
                    .get_peer_seckey()
                    .whatever_context("Invalid seckey")?
                    .pubkey()
            {
                return Ok(());
            }
            whatever!("Already unlocked")
        }

        let peer_pubkey = root_secret
            .get_peer_seckey()
            .whatever_context("Invalid seckey")?
            .pubkey();

        // Record or verify peer pubkey in database atomically
        self.db
            .write_with_expect_falliable(|tx: &bfte_db::ctx::WriteTransactionCtx| -> Result<(), DbTxError<UnlockSecretError>> {
                let mut tbl = tx.open_table(&tables::peer_pubkey::TABLE)?;

                if let Some(stored_pubkey) = tbl.get(&())? {
                    let stored_pubkey = stored_pubkey.value();
                    if stored_pubkey != peer_pubkey {
                        return PeerPubkeyMismatchSnafu {
                            stored: stored_pubkey,
                            current: peer_pubkey,
                        }.fail().context(TxSnafu);
                    }
                    debug!(
                        target: LOG_TARGET,
                        %peer_pubkey,
                        "Verified peer pubkey matches stored value"
                    );
                } else {
                    tbl.insert(&(), &peer_pubkey)?;
                    info!(
                        target: LOG_TARGET,
                        %peer_pubkey,
                        "Recorded new peer pubkey"
                    );
                }
                Ok(())
            })
            .await
            .whatever_context("Failed to record/verify peer pubkey")?;

        self.unlocked
            .get_or_try_init(|| async {
                self.consensus.set_peer_pubkey(peer_pubkey).await?;
                let app_task = self
                    .app_fn
                    .lock()
                    .expect("Lock poisoned")
                    .take()
                    .map(|app_fn| {
                        Self::spawn_app_task(
                            self.handle.clone(),
                            self.db.clone(),
                            peer_pubkey,
                            app_fn,
                            self.shared_modules
                                .lock()
                                .expect("Lock poisoned")
                                .take()
                                .expect("Must be taken only once"),
                            self.pending_transactions_tx.clone(),
                        )
                    });

                Ok(NodeUnlocked {
                    root_secret,
                    peer_pubkey,
                    app_task,
                })
            })
            .await?;

        if !self.connection_pool_is_permanent.load(Ordering::Relaxed) {
            let federation_id = {
                let old_pool = self.connection_pool.read().await;
                old_pool.federation_id()
            };

            let new_connection_pool = Self::recreate_connection_pool(
                self.db.clone(),
                federation_id,
                root_secret,
                self.public_mode,
            )
            .await?;

            // Replace the connection pool with the new secret-derived one
            {
                let mut pool_lock = self.connection_pool.write().await;
                *pool_lock = new_connection_pool;
            }
            self.connection_pool_is_permanent
                .store(true, Ordering::Relaxed);
        }

        if let Err(err) = self
            .connection_pool()
            .read()
            .await
            .insert_own_address_update(&self.get_peer_secret_expect())
            .await
        {
            warn!(
                target: LOG_TARGET,
                err = %err.fmt_compact(),
                "Failed to insert own address update"
            );
        }

        Ok(())
    }

    pub async fn consensus_init_static(
        db: Arc<Database>,
        root_secret: DeriveableSecret,
        extra_peers: Vec<PeerPubkey>,
        init_core_module_cons_version: ConsensusVersion,
    ) -> NodeInitResult<Consensus> {
        let pubkey = root_secret.get_peer_seckey()?.pubkey();

        let params = ConsensusParams {
            prev_mid_block: None,
            peers: PeerSet::new(std::iter::once(pubkey).chain(extra_peers))?,
            consensus_params_format_version: ConsensusParams::FORMAT_VERSION,
            init_core_module_cons_version,
            timestamp: Timestamp::now()?,
            schedule_round: 0.into(),
            apply_round: 0.into(),
        };

        Ok(Consensus::init(&params, db, None).await?)
    }

    pub(crate) fn clone_strong(&self) -> Arc<Self> {
        self.handle_raw.upgrade().expect("Can't fail")
    }

    fn make_iroh_router(
        handle: NodeHandle,
        iroh_endpoint: iroh::Endpoint,
    ) -> iroh::protocol::Router {
        let rpc = rpc_server::RpcServer::new(handle.clone()).into_iroh_protocol_handler();

        Router::builder(iroh_endpoint)
            .accept(ALPN_BFTE_V2, rpc)
            .spawn()
    }

    pub async fn run(self: Arc<Self>) -> WhateverResult<()> {
        info!(
            target: LOG_TARGET,
            peer_pubkey = %self.peer_pubkey().fmt_option(),
            "Starting node…"
        );
        let invite = self.generate_invite_code().await?;
        info!(target: LOG_TARGET, %invite, "Invite code");

        let mut tasks = JoinSet::new();

        tasks.spawn(self.clone().run_consensus());

        tasks
            .join_next()
            .await
            .expect("At least one task is there")
            .whatever_context("Task failed")
    }
}
