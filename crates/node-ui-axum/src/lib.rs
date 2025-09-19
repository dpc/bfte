// SPDX-License-Identifier: MIT

#![doc = include_str!("../README.md")]

mod assets;
mod error;
mod fragments;
mod middleware;
mod misc;
mod page;
mod pass;
mod routes;
pub(crate) mod state;
mod tables;

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

use assets::WithStaticRoutesExt as _;
use axum::Extension;
use bfte_consensus_core::module::ModuleKind;
use bfte_db::Database;
use bfte_module::module::DynModuleInit;
use bfte_node_ui::BaseUiApi;
use bfte_util_error::WhateverResult;
use listenfd::ListenFd;
use routes::make_router;
use snafu::ResultExt as _;
use state::UiState;
use tokio::net::{TcpListener, TcpSocket};
use tower::ServiceBuilder;
use tower_http::CompressionLevel;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::SizeAbove;
use tower_sessions::{Expiry, MemoryStore, SessionManagerLayer};
use tracing::info;

pub(crate) use self::state::*;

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

pub async fn run(
    db: Arc<Database>,
    modules_inits: BTreeMap<ModuleKind, DynModuleInit>,
    base_api: BaseUiApi,
    bind_ui: SocketAddr,
    force_ui_password: Option<&str>,
    db_path: Option<std::path::PathBuf>,
) -> WhateverResult<Infallible> {
    let listener = get_listener(bind_ui, true).await?;

    let session_store = MemoryStore::default();
    let session_layer = SessionManagerLayer::new(session_store)
        .with_expiry(Expiry::OnInactivity(time::Duration::minutes(2 * 24 * 60)));

    // TODO: fold into constructor
    UiState::init_static(&db).await;

    let (ui_pass_hash, ui_pass_is_temporary) =
        UiState::get_or_generate_ui_pass_hash(&db, force_ui_password).await;

    let state = Arc::new(UiState {
        base_api,
        node: Arc::new(tokio::sync::OnceCell::new()),
        pending_root_secret: Arc::new(std::sync::Mutex::new(None)),
        ui_pass_hash: Arc::new(RwLock::new(ui_pass_hash)),
        ui_pass_is_temporary: Arc::new(AtomicBool::new(ui_pass_is_temporary)),
        db,
        db_path,
        modules_inits,
    });

    if let Some(node_api) = state.base_api.open().await? {
        state
            .node
            .set(UiStateNode {
                modules: node_api.get_modules()?,
                node_api,
            })
            .map_err(|_| panic!("Must be unset at this point"))
            .expect("");
    }
    let router = make_router()
        .layer(
            ServiceBuilder::new()
                .layer(Extension(state.clone()))
                .layer(axum::middleware::from_fn(middleware::cache_control))
                .layer(axum::middleware::from_fn(middleware::require_auth))
                .layer(axum::middleware::from_fn(middleware::require_secret))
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
        addr = format!("http://{listen}"),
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
