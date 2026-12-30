// SPDX-License-Identifier: MIT

#![doc = include_str!("../README.md")]

mod assets;
mod error;
mod fragments;
mod login_destination;
mod middleware;
mod misc;
mod page;
mod pass;
mod routes;
pub(crate) mod state;
mod tables;

#[cfg(test)]
mod form_tests;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;

use assets::WithStaticRoutesExt as _;
use axum::{Extension, Router};
use bfte_consensus_core::module::ModuleKind;
use bfte_db::Database;
use bfte_derive_secret::DeriveableSecret;
use bfte_module::module::DynModuleInit;
use bfte_node_ui::BaseUiApi;
use bfte_util_bind_addr::BindAddr;
use bfte_util_error::WhateverResult;
use listenfd::ListenFd;
use routes::make_router;
use snafu::ResultExt as _;
use state::UiState;
use tokio::net::{TcpListener, TcpSocket, UnixListener};
use tower::ServiceBuilder;
use tower_http::CompressionLevel;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{NotForContentType, Predicate as _, SizeAbove};
use tower_sessions::{Expiry, MemoryStore, SessionManagerLayer};
use tracing::info;

pub(crate) use self::state::*;

const LOG_TARGET: &str = "bfte::node::ui";
const ROUTE_UI: &str = "/ui";
const ROUTE_STATUS: &str = "/ui/status";
const ROUTE_EXPLORER: &str = "/ui/explorer";
const ROUTE_LOGIN: &str = "/ui/login";
const ROUTE_MODULE: &str = "/ui/module/{module-id}";
const ROUTE_MODULE_ADD_PEER_VOTE: &str = "/ui/module/{module-id}/add_peer_vote";
const ROUTE_MODULE_REMOVE_PEER_VOTE: &str = "/ui/module/{module-id}/remove_peer_vote";
const ROUTE_MODULE_ADD_MODULE_VOTE: &str = "/ui/module/{module-id}/add_module_vote";
const ROUTE_MODULE_META_KEY: &str = "/ui/module/{module-id}/meta_key/{key}";
const ROUTE_MODULE_META_KEY_REDIRECT: &str = "/ui/module/{module-id}/meta_key_redirect";
const ROUTE_MODULE_META_VOTE: &str = "/ui/module/{module-id}/meta_key/{key}/vote";
const ROUTE_MODULE_SET_UI_VALUE: &str = "/ui/module/{module-id}/set_ui_value";
const ROUTE_MODULE_CALL_RPC: &str = "/ui/module/{module-id}/call_rpc";
const ROUTE_INIT_CONSENSUS: &str = "/ui/init";
const ROUTE_INVITE: &str = "/ui/invite";
const ROUTE_SECRET_UNLOCK: &str = "/ui/secret_unlock";

pub async fn run(
    db: Arc<Database>,
    modules_inits: BTreeMap<ModuleKind, DynModuleInit>,
    base_api: BaseUiApi,
    bind_ui: BindAddr,
    force_ui_password: Option<&str>,
    db_path: Option<std::path::PathBuf>,
    root_secret: Option<DeriveableSecret>,
) -> WhateverResult<()> {
    let (node_api, root_secret) = if let Some(node_api) = base_api.open(root_secret).await? {
        (
            Some(node_api),
            // secret used up, don't hold on to it
            None,
        )
    } else {
        (None, root_secret)
    };

    let state = Arc::new(
        UiState::new(
            db,
            modules_inits,
            base_api,
            node_api,
            db_path,
            force_ui_password,
            root_secret,
        )
        .await?,
    );

    let router = router(state).layer(compression_layer());
    let mut inherited = ListenFd::from_env();

    match bind_ui {
        BindAddr::Tcp(addr) => {
            let listener = tcp_listener(addr, &mut inherited)?;
            let listen_addr = listener
                .local_addr()
                .whatever_context("Failed to get local addr")?;

            info!(
                target: LOG_TARGET,
                addr = format!("http://{listen_addr}"),
                "Starting plain-HTTP web UI backend on TCP; remote browser access requires operator-managed HTTPS termination"
            );

            let tcp = axum::serve(
                listener,
                router
                    .clone()
                    .into_make_service_with_connect_info::<SocketAddr>(),
            );

            let dev_socket = if std::env::var_os("BFTE_DEV_MODE").is_some() {
                take_unix_listener(&mut inherited, 1)?
            } else {
                None
            };

            if let Some(listener) = dev_socket {
                let local_addr = listener
                    .local_addr()
                    .whatever_context("Failed to get local Unix socket address")?;
                info!(target: LOG_TARGET, addr = ?local_addr, "Starting development web UI on Unix socket");
                let unix = axum::serve(listener, router);
                tokio::try_join!(async { tcp.await }, async { unix.await })
                    .whatever_context("Failed to run axum server")?;
            } else {
                tcp.await.whatever_context("Failed to run axum server")?;
            }
        }
        BindAddr::Unix(path) => {
            let listener = unix_listener(&path, &mut inherited)?;

            info!(
                target: LOG_TARGET,
                path = %path.display(),
                "Starting plain-HTTP web UI backend on Unix socket; remote browser access requires operator-managed HTTPS termination"
            );

            axum::serve(listener, router)
                .await
                .whatever_context("Failed to run axum server")?;
        }
    }

    Ok(())
}

fn router(state: ArcUiState) -> Router {
    let session_store = MemoryStore::default();
    let session_layer = SessionManagerLayer::new(session_store)
        .with_expiry(Expiry::OnInactivity(time::Duration::minutes(2 * 24 * 60)));

    make_router()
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
        .with_state(state)
}

/// Take the inherited TCP listener, or bind a new one at the requested address.
pub async fn get_tcp_listener(bind_ui: SocketAddr) -> WhateverResult<TcpListener> {
    tcp_listener(bind_ui, &mut ListenFd::from_env())
}

fn tcp_listener(bind_ui: SocketAddr, inherited: &mut ListenFd) -> WhateverResult<TcpListener> {
    if let Some(listener) = inherited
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
        #[cfg(unix)]
        socket
            .set_reuseaddr(true)
            .whatever_context("Failed to set reuseaddr")?;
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

/// Take the inherited Unix listener, or bind without replacing the socket path.
pub async fn get_unix_listener(path: &std::path::Path) -> WhateverResult<UnixListener> {
    unix_listener(path, &mut ListenFd::from_env())
}

fn unix_listener(path: &std::path::Path, inherited: &mut ListenFd) -> WhateverResult<UnixListener> {
    if let Some(listener) = take_unix_listener(inherited, 0)? {
        return Ok(listener);
    }
    UnixListener::bind(path).whatever_context("Failed to bind Unix socket")
}

fn take_unix_listener(
    inherited: &mut ListenFd,
    index: usize,
) -> WhateverResult<Option<UnixListener>> {
    let Some(listener) = inherited
        .take_unix_listener(index)
        .whatever_context("Failed to take listenfd Unix listener")?
    else {
        return Ok(None);
    };

    listener
        .set_nonblocking(true)
        .whatever_context("Failed to set socket to non-blocking")?;
    UnixListener::from_std(listener)
        .map(Some)
        .whatever_context("Failed to convert listenfd listener")
}

fn compression_layer() -> CompressionLayer<impl tower_http::compression::Predicate> {
    CompressionLayer::new()
        .quality(CompressionLevel::Fastest)
        .br(true)
        .compress_when(SizeAbove::new(512).and(NotForContentType::new("text/event-stream")))
}
