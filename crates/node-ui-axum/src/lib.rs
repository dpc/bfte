// SPDX-License-Identifier: MIT

#![doc = include_str!("../README.md")]

mod assets;
mod error;
mod fragments;
mod middleware;
mod misc;
mod page;
mod routes;
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;

use assets::WithStaticRoutesExt as _;
use async_trait::async_trait;
use axum::Extension;
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::module::ModuleKind;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_derive_secret::DeriveableSecret;
use bfte_invite::Invite;
use bfte_module::module::DynModuleInit;
use bfte_node_shared_modules::{SharedModules, WeakSharedModules};
use bfte_node_ui::{BaseUiApi, ConsensusHistoryEntry, IBaseUiApi, INodeUiApi, NodeUiApi};
use bfte_util_error::WhateverResult;
use listenfd::ListenFd;
use routes::{make_router, make_secret_unlock_router};
use snafu::ResultExt as _;
use tokio::net::{TcpListener, TcpSocket};
use tokio::sync::oneshot;
use tower::ServiceBuilder;
use tower_http::CompressionLevel;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::SizeAbove;
use tower_sessions::{Expiry, MemoryStore, SessionManagerLayer};
use tracing::info;

const LOG_TARGET: &str = "bfte::node::ui";
const ROUTE_UI: &str = "/ui";
const ROUTE_EXPLORER: &str = "/ui/explorer";
const ROUTE_LOGIN: &str = "/ui/login";
const ROUTE_MODULE: &str = "/ui/module/{module-id}";
const ROUTE_MODULE_ADD_PEER_VOTE: &str = "/ui/module/{module-id}/add_peer_vote";
const ROUTE_MODULE_REMOVE_PEER_VOTE: &str = "/ui/module/{module-id}/remove_peer_vote";
const ROUTE_MODULE_ADD_MODULE_VOTE: &str = "/ui/module/{module-id}/add_module_vote";
const ROUTE_MODULE_META_KEY: &str = "/ui/module/{module-id}/meta_key/{key}";
const ROUTE_MODULE_META_KEY_REDIRECT: &str = "/ui/module/{module-id}/meta_key_redirect";
const ROUTE_MODULE_META_VOTE: &str = "/ui/module/{module-id}/meta_key/{key}/vote";
const ROUTE_INIT_CONSENSUS: &str = "/ui/init";
const ROUTE_INVITE: &str = "/ui/invite";
const ROUTE_DS_CURRENT_ROUND: &str = "/datastar/current-round";
const ROUTE_SECRET_UNLOCK: &str = "/ui/secret_unlock";

#[derive(Clone)]
pub(crate) struct UiState {
    pub(crate) base_api: BaseUiApi,
    pub(crate) node_api: NodeUiApi,
    pub(crate) modules: WeakSharedModules,
    pub(crate) modules_inits: BTreeMap<ModuleKind, DynModuleInit>,
}
pub(crate) type ArcUiState = Arc<UiState>;

pub async fn run(
    base_api: BaseUiApi,
    node_api: NodeUiApi,
    bind_ui: SocketAddr,
    shared_modules: WeakSharedModules,
    modules_inits: BTreeMap<ModuleKind, DynModuleInit>,
) -> WhateverResult<Infallible> {
    let listener = get_listener(bind_ui, true).await?;

    let session_store = MemoryStore::default();
    let session_layer = SessionManagerLayer::new(session_store)
        .with_expiry(Expiry::OnInactivity(time::Duration::minutes(2 * 24 * 60)));

    let state = Arc::new(UiState {
        base_api,
        node_api,
        modules: shared_modules,
        modules_inits,
    });
    let router = make_router()
        .layer(
            ServiceBuilder::new()
                .layer(Extension(state.clone()))
                .layer(axum::middleware::from_fn(middleware::cache_control))
                .layer(axum::middleware::from_fn(middleware::require_auth))
                .layer(axum::middleware::from_fn(middleware::consensus_init))
                .layer(axum::middleware::from_fn(middleware::hypermedia_errors)),
        )
        .layer(session_layer)
        .with_static_routes()
        .with_state(state);
    let listen = listener
        .local_addr()
        .whatever_context("Failed to get local addr")?;

    info!(
        target: LOG_TARGET,
        addr = %listen,
        // origin = %self.opts.cors_origin_url_str(listen),
        "Starting web UI server..."
    );

    axum::serve(
        listener,
        router
            .layer(compression_layer())
            .into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .whatever_context("Failed to run axum server")?;

    todo!()
}

pub async fn run_secret_unlock(
    bind_ui: SocketAddr,
    ui_password_hash: blake3::Hash,
    ui_password_is_temporary: bool,
) -> WhateverResult<(DeriveableSecret, Option<String>)> {
    let listener = get_listener(bind_ui, true).await?;

    let session_store = MemoryStore::default();
    let session_layer = SessionManagerLayer::new(session_store)
        .with_expiry(Expiry::OnInactivity(time::Duration::minutes(2 * 24 * 60)));

    let (secret_tx, secret_rx) = oneshot::channel::<(DeriveableSecret, Option<String>)>();
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

    let base_api: BaseUiApi = Arc::new(SecretUnlockBaseApi {
        ui_password_hash,
        ui_password_is_temporary,
        secret_tx: Arc::new(tokio::sync::Mutex::new(Some(secret_tx))),
        new_ui_password: Arc::new(tokio::sync::Mutex::new(None)),
    });
    let node_api: NodeUiApi = Arc::new(SecretUnlockStubNodeApi);

    let state = Arc::new(UiState {
        base_api,
        node_api,
        modules: SharedModules::new().downgrade(), // Empty for secret unlock
        modules_inits: BTreeMap::new(),            // Empty for secret unlock
    });

    let router = make_secret_unlock_router()
        .layer(
            ServiceBuilder::new()
                .layer(Extension(state.clone()))
                .layer(axum::middleware::from_fn(middleware::cache_control))
                .layer(axum::middleware::from_fn(middleware::require_auth))
                .layer(axum::middleware::from_fn(middleware::hypermedia_errors)),
        )
        .layer(session_layer)
        .with_static_routes()
        .with_state(state);
    let listen = listener
        .local_addr()
        .whatever_context("Failed to get local addr")?;

    info!(
        target: LOG_TARGET,
        addr = %listen,
        "Starting secret unlock web UI server..."
    );

    // Create graceful shutdown signal that triggers when secret is received
    let shutdown_signal = async move {
        let _ = shutdown_rx.await;
    };

    let server = axum::serve(
        listener,
        router
            .layer(compression_layer())
            .into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal);

    tokio::select! {
        result = server => {
            result.whatever_context("Failed to run axum server")?;
            unreachable!("Server should not exit normally in secret unlock mode");
        }
        result = secret_rx => {
            let (secret, new_password) = result.whatever_context("Secret channel closed unexpectedly")?;

            // Signal graceful shutdown - this allows in-flight requests to complete
            let _ = shutdown_tx.send(());

            Ok((secret, new_password))
        }
    }
}

// Secret unlock implementations
#[derive(Clone)]
struct SecretUnlockBaseApi {
    ui_password_hash: blake3::Hash,
    ui_password_is_temporary: bool,
    #[allow(clippy::type_complexity)]
    secret_tx: Arc<tokio::sync::Mutex<Option<oneshot::Sender<(DeriveableSecret, Option<String>)>>>>,
    new_ui_password: Arc<tokio::sync::Mutex<Option<String>>>,
}

#[async_trait]
impl IBaseUiApi for SecretUnlockBaseApi {
    fn get_ui_password_hash(&self) -> WhateverResult<blake3::Hash> {
        Ok(self.ui_password_hash)
    }

    fn is_ui_password_temporary(&self) -> WhateverResult<bool> {
        Ok(self.ui_password_is_temporary)
    }

    async fn change_ui_password(&self, pass: &str) -> WhateverResult<()> {
        let mut new_password = self.new_ui_password.lock().await;
        *new_password = Some(pass.to_string());
        Ok(())
    }

    async fn submit_secret(&self, secret: DeriveableSecret) -> WhateverResult<()> {
        let secret_tx = self.secret_tx.lock().await.take();
        if let Some(tx) = secret_tx {
            let new_password = self.new_ui_password.lock().await.clone();
            let _ = tx.send((secret, new_password));
            Ok(())
        } else {
            use snafu::prelude::*;
            Err("Secret channel already used or unavailable")
                .whatever_context("Secret submission failed")
        }
    }
}

// Stub implementation for INodeUiApi during secret unlock
#[derive(Clone)]
struct SecretUnlockStubNodeApi;

#[async_trait]
impl INodeUiApi for SecretUnlockStubNodeApi {
    fn has_root_secret(&self) -> WhateverResult<bool> {
        use snafu::prelude::*;
        Err("Node operations not available during secret unlock")
            .whatever_context("Secret unlock mode")
    }

    fn is_consensus_initialized(&self) -> WhateverResult<bool> {
        use snafu::prelude::*;
        Err("Node operations not available during secret unlock")
            .whatever_context("Secret unlock mode")
    }

    async fn consensus_init(&self, _extra_peers: Vec<PeerPubkey>) -> WhateverResult<()> {
        use snafu::prelude::*;
        Err("Node operations not available during secret unlock")
            .whatever_context("Secret unlock mode")
    }

    async fn consensus_join(&self, _invite: &Invite) -> WhateverResult<()> {
        use snafu::prelude::*;
        Err("Node operations not available during secret unlock")
            .whatever_context("Secret unlock mode")
    }

    fn get_round_and_timeout_rx(
        &self,
    ) -> WhateverResult<tokio::sync::watch::Receiver<(BlockRound, bool)>> {
        use snafu::prelude::*;
        Err("Node operations not available during secret unlock")
            .whatever_context("Secret unlock mode")
    }

    fn get_finality_consensus_rx(
        &self,
    ) -> WhateverResult<tokio::sync::watch::Receiver<BlockRound>> {
        use snafu::prelude::*;
        Err("Node operations not available during secret unlock")
            .whatever_context("Secret unlock mode")
    }

    fn get_finality_self_vote_rx(
        &self,
    ) -> WhateverResult<tokio::sync::watch::Receiver<BlockRound>> {
        use snafu::prelude::*;
        Err("Node operations not available during secret unlock")
            .whatever_context("Secret unlock mode")
    }

    fn get_node_app_ack_rx(&self) -> WhateverResult<tokio::sync::watch::Receiver<BlockRound>> {
        use snafu::prelude::*;
        Err("Node operations not available during secret unlock")
            .whatever_context("Secret unlock mode")
    }

    fn get_peer_pubkey(&self) -> WhateverResult<Option<PeerPubkey>> {
        use snafu::prelude::*;
        Err("Node operations not available during secret unlock")
            .whatever_context("Secret unlock mode")
    }

    fn is_database_ephemeral(&self) -> WhateverResult<bool> {
        use snafu::prelude::*;
        Err("Node operations not available during secret unlock")
            .whatever_context("Secret unlock mode")
    }

    async fn generate_invite_code(&self) -> WhateverResult<Invite> {
        use snafu::prelude::*;
        Err("Node operations not available during secret unlock")
            .whatever_context("Secret unlock mode")
    }

    async fn get_consensus_history(
        &self,
        _limit: usize,
    ) -> WhateverResult<Vec<ConsensusHistoryEntry>> {
        use snafu::prelude::*;
        Err("Node operations not available during secret unlock")
            .whatever_context("Secret unlock mode")
    }

    async fn verify_peer_ok_to_add(&self, _peer_pubkey: &PeerPubkey) -> WhateverResult<()> {
        use snafu::prelude::*;
        Err("Node operations not available during secret unlock")
            .whatever_context("Secret unlock mode")
    }
}

pub async fn get_listener(bind_ui: SocketAddr, reuseport: bool) -> WhateverResult<TcpListener> {
    if let Some(listener) = ListenFd::from_env()
        .take_tcp_listener(0)
        .whatever_context("Failed to take listenfd tcp listener")?
    {
        listener
            .set_nonblocking(true)
            .whatever_context("Failed to set socket to non-blocking")?;
        return TcpListener::from_std(listener)
            .whatever_context("Failed to convert listenfd listener");
    }
    let socket = {
        let addr = bind_ui;

        let socket = if addr.is_ipv4() {
            TcpSocket::new_v4().whatever_context("Failed to get tcpv4 socket")?
        } else {
            TcpSocket::new_v6().whatever_context("Failed to get tcpv6 socket")?
        };
        if reuseport {
            #[cfg(unix)]
            socket
                .set_reuseport(true)
                .whatever_context("Failed to set reuseport")?;
        }
        socket
            .set_nodelay(true)
            .whatever_context("Failed to set nodelay")?;

        socket.bind(addr).whatever_context("Failed to bind")?;

        socket
    };

    socket
        .listen(1024)
        .whatever_context("Failed to listen on socket")
}

fn compression_layer() -> CompressionLayer<SizeAbove> {
    CompressionLayer::new()
        .quality(CompressionLevel::Fastest)
        .br(true)
        .compress_when(SizeAbove::new(512))
}
