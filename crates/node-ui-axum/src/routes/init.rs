use std::time::Duration;

use axum::Form;
use axum::extract::State;
use axum::response::{IntoResponse, Redirect, Response};
use bfte_invite::InviteString;
use bfte_util_error::whatever2;
use maud::{Markup, html};
use serde::Deserialize;
use snafu::{OptionExt as _, ResultExt as _};
use tokio::time::timeout;

use crate::error::{
    ConsensusCreateSnafu, ConsensusJoinSnafu, OtherSnafu, RequestError, RequestResult,
};
use crate::fragments::labeled_textarea;
use crate::misc::Maud;
use crate::{ArcUiState, ROUTE_INIT_CONSENSUS, ROUTE_UI, UiState, UiStateNode};

pub async fn get(state: State<ArcUiState>) -> RequestResult<impl IntoResponse> {
    Ok(Maud(state.render_consensus_init_page().await?).into_response())
}

#[derive(Deserialize)]
pub struct Input {
    // if invite code is set, we join, otherwise we create
    invite: Option<InviteString>,
}

pub async fn post(state: State<ArcUiState>, Form(form): Form<Input>) -> RequestResult<Response> {
    let mut initialized_here = false;
    state
        .node
        .get_or_try_init(|| {
            initialized_here = true;
            let state = &state;
            async move {
                let pending_secret = state
                    .pending_root_secret
                    .lock()
                    .expect("Mutex poisoned")
                    .whatever_context("No secret was supplied")
                    .context(OtherSnafu)?;

                let node_api = if let Some(invite) = form.invite {
                    timeout(
                        Duration::from_secs(30),
                        state.base_api.join(invite.into(), pending_secret),
                    )
                    .await
                    .whatever_context("Timeout")
                    .context(ConsensusJoinSnafu)?
                    .context(ConsensusJoinSnafu)?
                } else {
                    state
                        .base_api
                        .init(pending_secret, vec![/* TODO */])
                        .await
                        .context(ConsensusCreateSnafu)?
                };

                let modules = node_api.get_modules().context(OtherSnafu)?;
                Ok::<UiStateNode, RequestError>(UiStateNode { node_api, modules })
            }
        })
        .await?;

    if !initialized_here {
        whatever2!("Already initialized").context(OtherSnafu)?;
    }

    // Keep the pending secret visible to middleware until the node is published.
    state
        .pending_root_secret
        .lock()
        .expect("Mutex poisoned")
        .take();

    Ok(Redirect::to(ROUTE_UI).into_response())
}

impl UiState {
    pub(crate) async fn render_consensus_init_page(&self) -> RequestResult<Markup> {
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
                                p id="error-response-form-create" x-merge="update";
                            }
                            form
                                method="post"
                                action=(ROUTE_INIT_CONSENSUS)
                                x-target="_top"
                                "x-target.error"="error-response-form-create:error-response"
                            {
                                p { "Start a new federation as the first node." }
                                @if is_db_ephemeral {
                                    p {
                                        b { "Danger! " }
                                        "This node's in-memory database is lost on shutdown. For persistent storage, remove "
                                        code { "--ephemeral" } ", unset " code { "BFTE_EPHEMERAL" }
                                        " and restart before creating the federation. Optionally use "
                                        code { "--data-dir" } " to choose the storage location."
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
                                p id="error-response-form-join" x-merge="update";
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
