use std::any::Any;

use axum::Form;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Redirect};
use bfte_consensus_core::module::ModuleId;
use bfte_module_meta::MetaModule;
use bfte_node_ui::INodeUiApiExt as _;
use bfte_util_error::fmt::FmtCompact as _;
use maud::html;
use snafu::ResultExt as _;
use tracing::warn;

use super::{MetaKeyRedirectForm, MetaVoteForm};
use crate::error::{OtherSnafu, RequestResult};
use crate::misc::Maud;
use crate::page::NavbarSelector;
use crate::{ArcUiState, LOG_TARGET, UiState};

impl UiState {
    pub(crate) async fn render_meta_module_page(
        &self,
        module_id: bfte_consensus_core::module::ModuleId,
        meta_module_ref: &MetaModule,
    ) -> maud::PreEscaped<String> {
        let consensus_values = meta_module_ref.get_consensus_values().await;

        html! {
            header {
                h1 { "Meta Module" }
                p { "Manage key-value consensus for meta information" }
            }

            section {
                h2 { "Current Consensus Values" }
                @if consensus_values.is_empty() {
                    p { "No consensus values set yet." }
                } @else {
                    table {
                        thead {
                            tr {
                                th { "Key" }
                                th { "Value" }
                            }
                        }
                        tbody {
                            @for (key, value) in &consensus_values {
                                tr {
                                    td { (format!("{}", key)) }
                                    td {
                                        @if let Ok(s) = std::str::from_utf8(value) {
                                            (s)
                                        } @else {
                                            (format!("0x{}", hex::encode(value.as_ref())))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            section {
                h2 { "Vote on Meta Keys" }
                p { "Select a key to vote on:" }

                form method="get" action=(format!("/ui/module/{}/meta_key_redirect", module_id)) {
                    fieldset {
                        label for="key" { "Key:" }
                        select name="key" id="key" required {
                            @for key in 0u8..=255u8 {
                                option value=(key) { (format!("Key {}", key)) }
                            }
                        }
                        input type="submit" value="Go to Key";
                    }
                }
            }
        }
    }

    pub(crate) async fn render_meta_key_voting_page(
        &self,
        module_id: bfte_consensus_core::module::ModuleId,
        meta_module_ref: &MetaModule,
        key: u8,
    ) -> maud::PreEscaped<String> {
        let votes = meta_module_ref.get_votes_for_key(key).await;
        let consensus_values = meta_module_ref.get_consensus_values().await;
        let current_value = consensus_values.get(&key);

        html! {
            header {
                h5 {
                    a href=(format!("/ui/module/{}", module_id)) { "← Back to Meta Module" }
                }
                h1 { "Meta Key " (key) " Voting" }
            }

            @if let Some(current_value) = current_value {
                section {
                    h2 { "Current Consensus Value" }
                    div class="callout" {
                        strong { "Value: " }
                        @if let Ok(s) = std::str::from_utf8(current_value) {
                            (s)
                        } @else {
                            (format!("0x{}", hex::encode(current_value.as_ref())))
                        }
                    }
                }
            }

            section {
                h2 { "Current Votes" }
                @if votes.is_empty() {
                    p { "No votes cast yet for this key." }
                } @else {
                    table {
                        thead {
                            tr {
                                th { "Voter" }
                                th { "Voted Value" }
                            }
                        }
                        tbody {
                            @for (voter, value) in &votes {
                                tr {
                                    td {
                                        div {
                                            (format!("{}", voter.to_short()))
                                        }
                                        form
                                            method="post"
                                            action=(format!("/ui/module/{}/meta_key/{}/vote", module_id, key))
                                        {
                                            input type="hidden" name="value" value={
                                                @if let Ok(s) = std::str::from_utf8(value) {
                                                    (s)
                                                } @else {
                                                    (format!("0x{}", hex::encode(value.as_ref())))
                                                }
                                            };
                                            input type="submit" value="Approve";
                                        }
                                    }
                                    td {
                                        @if let Ok(s) = std::str::from_utf8(value) {
                                            (s)
                                        } @else {
                                            (format!("0x{}", hex::encode(value.as_ref())))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            section {
                h2 { "Submit Your Vote" }
                form
                    method="post"
                    action=(format!("/ui/module/{}/meta_key/{}/vote", module_id, key))
                {
                    fieldset {
                        label for="value" { "Value to vote for:" }
                        input type="text" name="value" id="value" placeholder="Enter value (text or hex with 0x prefix)" required;
                        small { "You can enter plain text or hex values (prefix with 0x)" }
                    }
                    input type="submit" value="Submit Vote";
                }
            }
        }
    }
}

#[axum::debug_handler]
pub async fn get_meta_key(
    Path((module_id, key)): Path<(ModuleId, u8)>,
    state: State<ArcUiState>,
) -> RequestResult<impl IntoResponse> {
    let Some(module) = state.node_expect().modules.get_module(module_id).await else {
        return Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response());
    };

    if module.config.kind == bfte_module_meta::KIND {
        let Some(meta_module_ref) =
            (module.inner.as_ref() as &dyn Any).downcast_ref::<MetaModule>()
        else {
            return Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response());
        };

        let content = state
            .render_meta_key_voting_page(module_id, meta_module_ref, key)
            .await;
        return Ok(Maud(
            state
                .render_html_page(
                    Some(NavbarSelector::Module(module_id)),
                    &format!("Meta Key {}", key),
                    content,
                )
                .await,
        )
        .into_response());
    }

    Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response())
}

#[axum::debug_handler]
pub async fn post_meta_vote(
    Path((module_id, key)): Path<(ModuleId, u8)>,
    state: State<ArcUiState>,
    Form(form): Form<MetaVoteForm>,
) -> RequestResult<impl IntoResponse> {
    let Some(module) = state.node_expect().modules.get_module(module_id).await else {
        return Ok(Redirect::to(&format!("/ui/module/{module_id}/meta_key/{key}")).into_response());
    };

    if module.config.kind == bfte_module_meta::KIND {
        let Some(meta_module_ref) =
            (module.inner.as_ref() as &dyn Any).downcast_ref::<MetaModule>()
        else {
            return Ok(
                Redirect::to(&format!("/ui/module/{module_id}/meta_key/{key}")).into_response(),
            );
        };

        meta_module_ref
            .propose_key_value(key, form.value.0)
            .await
            .inspect_err(|err| {
                warn!(target: LOG_TARGET, err = %err.fmt_compact(), "Could not submit meta vote");
            })
            .context(OtherSnafu)?;

        state
            .node_expect()
            .node_api
            .wait_for_app_ack_stabilized()
            .await;
    }

    Ok(Redirect::to(&format!("/ui/module/{module_id}/meta_key/{key}")).into_response())
}

#[axum::debug_handler]
pub async fn get_meta_key_redirect(
    Path(module_id): Path<ModuleId>,
    Query(form): Query<MetaKeyRedirectForm>,
) -> RequestResult<impl IntoResponse> {
    Ok(Redirect::to(&format!("/ui/module/{module_id}/meta_key/{}", form.key)).into_response())
}
