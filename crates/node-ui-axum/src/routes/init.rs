use std::str::FromStr as _;
use std::time::Duration;

use axum::Form;
use axum::extract::State;
use axum::response::{IntoResponse, Redirect, Response};
use bfte_derive_secret::DeriveableSecret;
use bfte_invite::InviteString;
use bfte_util_error::{WhateverResult, whatever2};
use maud::{Markup, html};
use serde::Deserialize;
use snafu::ResultExt as _;
use tokio::time::timeout;

use crate::error::{
    ConsensusCreateSnafu, ConsensusJoinSnafu, OtherSnafu, RequestError, RequestResult,
};
use crate::fragments::{labeled_input, labeled_textarea};
use crate::misc::Maud;
use crate::{ArcUiState, ROUTE_INIT_CONSENSUS, ROUTE_UI, UiState, UiStateNode};

pub async fn get(state: State<ArcUiState>) -> RequestResult<impl IntoResponse> {
    Ok(Maud(state.render_consensus_init_page().await?).into_response())
}

#[derive(Deserialize)]
pub struct Input {
    // if invite code is set, we join, otherwise we create
    invite: Option<InviteString>,

    mnemonic: Option<String>,
}

impl Input {
    pub fn root_secret(&self) -> WhateverResult<Option<DeriveableSecret>> {
        Ok(if let Some(mnemonic) = &self.mnemonic {
            if mnemonic.trim().is_empty() {
                return Ok(None);
            }
            Some(DeriveableSecret::from_str(mnemonic).whatever_context("Invalid mnemonic")?)
        } else {
            None
        })
    }
}

pub async fn post(state: State<ArcUiState>, Form(form): Form<Input>) -> RequestResult<Response> {
    if state.node.get().is_some() {
        whatever2!("Already initialized").context(OtherSnafu)?;
    }

    state
        .node
        .get_or_try_init(|| async {
            let node_api = if let Some(invite) = form.invite {
                timeout(Duration::from_secs(30), state.base_api.join(invite.into()))
                    .await
                    .whatever_context("Timeout")
                    .context(ConsensusJoinSnafu)?
                    .context(ConsensusJoinSnafu)?
            } else {
                state
                    .base_api
                    .init(
                        form.root_secret().context(ConsensusJoinSnafu)?,
                        vec![/* TODO */],
                    )
                    .await
                    .context(ConsensusCreateSnafu)?
            };

            let modules = node_api.get_modules().context(OtherSnafu)?;
            Ok::<UiStateNode, RequestError>(UiStateNode { node_api, modules })
        })
        .await?;
    Ok(Redirect::to(ROUTE_UI).into_response())
}

impl UiState {
    pub(crate) async fn render_consensus_init_page(&self) -> RequestResult<Markup> {
        let has_secret = self.base_api.has_root_secret();
        let is_db_ephemeral = self.db.is_ephemeral();
        let content = html! {
            section ."init-consensus-form" {
                div class="grid" {
                    // Create new consensus form
                    div {
                        article {
                            header {
                                h2 { "Create new" }
                            }
                            div role="status" {
                                p id="error-response-form-create";
                            }
                            form
                                method="post"
                                action=(ROUTE_INIT_CONSENSUS)
                                x-target="_top"
                                "x-target.error"="error-response-form-create:error-response"
                            {
                                p { "Start a new federation as the first node." }
                                @if !has_secret {
                                    // Hidden username field to help browsers distinguish secret mnemonics
                                    // from UI passwords - creates separate credential storage
                                    input
                                        type="text"
                                        name="username"
                                        value="peer-secret"
                                        autocomplete="username"
                                        style="display:none";

                                    (
                                        labeled_input()
                                            .name("mnemonic")
                                            .label("Peer Secret Mnemonic")
                                            .r#type("password")
                                            .placeholder("Enter your peer secret mnemonic")
                                            .autocomplete("current-password")
                                            .required(true)
                                            .call()
                                    )
                                    p {
                                        b { "Danger! " }
                                        "Make sure to back up your peer secret mnemonic. Use " code { "--secret-path" } " to unlock your node automatically."
                                    }
                                }
                                @if is_db_ephemeral {
                                    p {
                                        b { "Danger! " }
                                        "This node is using ephemeral database, so everything will be lost when the run is over. Use " code { "--data-dir" } " parameter to ensure the database is persisted."
                                    }
                                }
                                button type="submit" { "Create" }
                            }
                        }
                    }

                    // Join existing consensus form
                    div {
                        article {
                            header {
                                h2 { "Join existing" }
                            }
                            div role="status" {
                                p id="error-response-form-join";
                            }
                            form
                                method="post"
                                action=(ROUTE_INIT_CONSENSUS)
                                x-target="_top"
                                "x-target.error"="error-response-form-join:error-response"
                            {
                                (
                                    labeled_textarea()
                                        .name("invite")
                                        .label(
                                            "Join an existing federation using an invite code"
                                        )
                                        .required(true)
                                        .call()
                                )
                                button type="submit" { "Join" }
                            }
                        }
                    }
                }
            }
        };
        Ok(self
            .render_html_page(None, "Initialize Consensus", content)
            .await)
    }
}
