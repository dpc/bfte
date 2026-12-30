use axum::extract::State;
use axum::response::IntoResponse;
use bfte_util_error::WhateverResult;
use maud::html;
use snafu::OptionExt as _;

use crate::ArcUiState;
use crate::error::RequestResult;
use crate::misc::Maud;
use crate::page::NavbarSelector;

async fn get_invite_code(state: &ArcUiState) -> WhateverResult<String> {
    let invite = state
        .node
        .get()
        .whatever_context("Node initialized")?
        .node_api
        .generate_invite_code()
        .await?;
    Ok(format!("{}", invite))
}

pub async fn get(state: State<ArcUiState>) -> RequestResult<impl IntoResponse> {
    let invite_code = get_invite_code(&state)
        .await
        .unwrap_or_else(|_| "Not available".to_string());

    let content = html! {
        div {
            h2 { "Invite Code" }

            section {
                p {
                    "Share this bootstrap invite code to let another node join and follow this federation:"
                }
                code style="display: block; padding: 1em; background: var(--pico-code-background-color); word-break: break-all; margin: 1em 0;" {
                    (invite_code)
                }
                p ."text-muted" {
                    "This code lets a node sync federation data, so share it only with trusted parties. It does not grant voting rights. To admit a new voting peer, existing peers vote on its public key under Modules → Consensus Ctrl → Membership → Add Peer."
                }
            }
        }
    };

    Ok(Maud(
        state
            .render_html_page(Some(NavbarSelector::Invite), "Invite Code", content)
            .await,
    ))
}
