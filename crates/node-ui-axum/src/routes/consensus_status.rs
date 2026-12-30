use std::any::Any;
use std::convert::Infallible;
use std::time::Duration;

use axum::extract::State;
use axum::http::header::CACHE_CONTROL;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::module::ModuleId;
use bfte_module_consensus_ctrl::ConsensusCtrlModule;
use bfte_node_ui::INodeUiApi;
use bfte_util_error::WhateverResult;
use maud::{Markup, html};
use snafu::OptionExt as _;

use crate::error::RequestResult;
use crate::misc::Maud;
use crate::page::NavbarSelector;
use crate::{ArcUiState, ROUTE_STATUS, ROUTE_UI};

mod status_updates;
use status_updates::StatusUpdates;

#[cfg(test)]
mod tests;

/// Stream watch updates behind the same middleware as Overview.
pub(crate) async fn get_status(state: State<ArcUiState>) -> RequestResult<impl IntoResponse> {
    status_response(
        state.node_expect().node_api.as_ref(),
        Duration::from_secs(60),
    )
}

fn status_response(node_api: &dyn INodeUiApi, lease_duration: Duration) -> RequestResult<Response> {
    let mut updates = StatusUpdates::new(node_api)?;
    let stream = async_stream::stream! {
        // Bound stream lifetime so reconnects recheck the session and node gates.
        let lease = tokio::time::sleep(lease_duration);
        tokio::pin!(lease);
        loop {
            yield Ok::<_, Infallible>(Event::default().data(updates.render().into_string()));
            tokio::select! {
                _ = &mut lease => {
                    yield Ok(Event::default().event("renew").data("lease expired"));
                    break;
                },
                changed = updates.changed() => if !changed { break; },
            }
        }
    };
    Ok((
        [
            (CACHE_CONTROL, "no-store"),
            (
                axum::http::header::HeaderName::from_static("x-accel-buffering"),
                "no",
            ),
        ],
        Sse::new(stream).keep_alive(KeepAlive::default()),
    )
        .into_response())
}

fn read_values(node_api: &dyn INodeUiApi) -> RequestResult<Markup> {
    Ok(StatusUpdates::new(node_api)?.render())
}

fn render_values(
    round: BlockRound,
    vote: BlockRound,
    consensus: BlockRound,
    ack: BlockRound,
) -> Markup {
    html! {
        div id="consensus-status-values" {
            div { "Current Round: " span { (round) } }
            div { "Finality Vote: " span { (vote) } }
            div { "Finality Consensus: " span { (consensus) } }
            div { "Node App Ack: " span { (ack) } }
        }
    }
}

fn render_status(values: Markup) -> Markup {
    html! {
        section
            x-data="consensusStatus"
            data-status-url=(ROUTE_STATUS)
            "x-on:pagehide.window"="stop()"
            "x-on:pageshow.window"="start()"
            "x-on:visibilitychange.document"="document.hidden ? stop() : start()"
        {
            h3 { "Status" }
            (values)
            p role="status" {
                span x-text="message" { "Live updates require JavaScript." }
                " "
                a href=(ROUTE_UI) { "Reload Overview" }
            }
        }
    }
}

pub(crate) async fn root() -> Redirect {
    Redirect::permanent(ROUTE_UI)
}

async fn get_peer_set(
    state: &ArcUiState,
) -> WhateverResult<bfte_consensus_core::peer_set::PeerSet> {
    let module = state
        .node_expect()
        .modules
        .get_module(ModuleId::new(0))
        .await
        .whatever_context("Missing ConsensusCtrl module")?;
    let consensus_module_ref = (module.as_ref() as &dyn Any)
        .downcast_ref::<ConsensusCtrlModule>()
        .whatever_context("ConsensusCtrl module of the wrong kind")?;
    let peer_set = consensus_module_ref.get_peer_set().await;
    Ok(peer_set)
}

async fn get_peer_pubkey(state: &ArcUiState) -> WhateverResult<String> {
    let peer_pubkey = state.node_expect().node_api.get_peer_pubkey()?;
    Ok(match peer_pubkey {
        Some(pubkey) => format!("{}", pubkey),
        None => "Not available".to_string(),
    })
}

async fn get_database_status(state: &ArcUiState) -> WhateverResult<(String, bool, Option<String>)> {
    let is_ephemeral = state.node_expect().node_api.is_database_ephemeral()?;
    let status = if is_ephemeral {
        "In-memory (ephemeral)".to_string()
    } else {
        "Persistent".to_string()
    };
    let path = state.db_path.as_ref().map(|p| p.display().to_string());
    Ok((status, is_ephemeral, path))
}

pub async fn get(state: State<ArcUiState>) -> RequestResult<impl IntoResponse> {
    let peer_set = get_peer_set(&state).await;
    let peer_pubkey = get_peer_pubkey(&state)
        .await
        .unwrap_or_else(|_| "Not available".to_string());
    let (database_status, is_ephemeral, db_path) = get_database_status(&state)
        .await
        .unwrap_or_else(|_| ("Unknown".to_string(), false, None));

    let values = read_values(state.node_expect().node_api.as_ref())?;

    let content = html! {
        div {
            h2 { "Overview" }

            (render_status(values))

            section {
                h3 { "Peers" }
                @if let Ok(peer_set) = peer_set {
                    ul {
                        @for peer in &peer_set {
                            li { (format!("{peer}")) }
                        }
                    }
                } @else {
                    p { "No peers connected." }
                }
            }

            section {
                h3 { "Node Information" }
                p {
                    "Own peer public key: "
                    code style="word-break: break-all;" { (peer_pubkey) }
                }
                p {
                    "Database: "
                    @if is_ephemeral {
                        span style="color: red; font-weight: bold;" { (database_status) }
                    } @else {
                        span { (database_status) }
                    }
                }
                @if let Some(path) = db_path {
                    p {
                        "Database path: "
                        code style="word-break: break-all;" { (path) }
                    }
                }
            }

        }
    };
    Ok(Maud(
        state
            .render_html_page(Some(NavbarSelector::General), "Consensus Status", content)
            .await,
    ))
}
