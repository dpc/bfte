use std::any::Any;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Form;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect};
use bfte_consensus_core::module::ModuleId;
use bfte_module_meta::MetaModule;
use bfte_node_ui::INodeUiApiExt as _;
use bfte_util_error::fmt::FmtCompact as _;
use maud::html;
use snafu::ResultExt as _;
use tracing::warn;

use super::{MetaKeyRedirectForm, MetaValue, MetaVoteForm};
use crate::error::{OtherSnafu, RequestResult};
use crate::misc::Maud;
use crate::page::NavbarSelector;
use crate::{ArcUiState, LOG_TARGET, UiState};

#[cfg(test)]
mod tests;

fn render_approval_value(value: &[u8]) -> maud::Markup {
    html! {
        input type="hidden" name="value" value=(format!("0x{}", hex::encode(value)));
    }
}

fn render_pending_values(module_id: ModuleId, pending: &BTreeMap<u8, Arc<[u8]>>) -> maud::Markup {
    html! {
        section {
            h2 { "Local Pending Values" }
            p { "Pending values remain stored until processed or replaced. Oversized values cannot be proposed in full; replace them with a smaller value." }
            @if pending.is_empty() {
                p { "No local pending values." }
            } @else {
                ul {
                    @for (key, value) in pending {
                        li {
                            a href=(format!("/ui/module/{module_id}/meta_key/{key}")) {
                                "Key " (key) ": " (value.len()) " bytes — replace"
                            }
                            @if MetaModule::check_proposed_value(*key, value).is_err() {
                                " (oversized; only a compact approval may fit)"
                            }
                        }
                    }
                }
            }
        }
    }
}

enum VoteRetry<'a> {
    InvalidHex(&'a str),
    Oversized {
        /// Decoded bytes to encode back into the editor without loss.
        value: &'a [u8],
        /// The proposal size check's explanation.
        error: String,
    },
}

fn render_vote_form(module_id: ModuleId, key: u8, retry: Option<VoteRetry<'_>>) -> maud::Markup {
    let input = match &retry {
        Some(VoteRetry::InvalidHex(input)) => Cow::Borrowed(*input),
        Some(VoteRetry::Oversized { value, .. }) => Cow::Owned(format!("0x{}", hex::encode(value))),
        None => Cow::Borrowed(""),
    };
    html! {
        section {
            h2 { "Submit Your Vote" }
            form
                method="post"
                action=(format!("/ui/module/{module_id}/meta_key/{key}/vote"))
            {
                @if let Some(retry) = retry {
                    p role="alert" {
                        @match retry {
                            VoteRetry::InvalidHex(_) => {
                                "After 0x or 0X, enter pairs of hex digits, as in 0x01af."
                            }
                            VoteRetry::Oversized { error, .. } => {
                                (error) " Submit a smaller value."
                            }
                        }
                        " Your previous pending value has not changed."
                    }
                }
                fieldset {
                    label for="value" { "Value to vote for:" }
                    input type="text" name="value" id="value"
                        value=(input.as_ref())
                        placeholder="Enter value (text or hex with 0x prefix)" required;
                    small { "You can enter plain text or hex values (prefix with 0x)" }
                }
                input type="submit" value="Submit Vote";
            }
        }
    }
}

impl UiState {
    pub(crate) async fn render_meta_module_page(
        &self,
        module_id: bfte_consensus_core::module::ModuleId,
        meta_module_ref: &MetaModule,
    ) -> maud::PreEscaped<String> {
        let consensus_values = meta_module_ref.get_consensus_values().await;
        let pending = meta_module_ref.get_pending_proposals().await;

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

            (render_pending_values(module_id, &pending))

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

    async fn render_meta_key_voting_page(
        &self,
        module_id: bfte_consensus_core::module::ModuleId,
        meta_module_ref: &MetaModule,
        key: u8,
        retry: Option<VoteRetry<'_>>,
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
                                            (render_approval_value(value))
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

            (render_vote_form(module_id, key, retry))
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
            .render_meta_key_voting_page(module_id, meta_module_ref, key, None)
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

        let value = match &form.value {
            MetaValue::InvalidHex(input) => Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                VoteRetry::InvalidHex(input),
            )),
            MetaValue::Bytes(value) => MetaModule::check_proposed_value(key, value)
                .map(|()| value)
                .map_err(|error| {
                    (
                        StatusCode::BAD_REQUEST,
                        VoteRetry::Oversized {
                            value,
                            error: error.to_string(),
                        },
                    )
                }),
        };

        let value = match value {
            Ok(value) => value,
            Err((status, retry)) => {
                let content = state
                    .render_meta_key_voting_page(module_id, meta_module_ref, key, Some(retry))
                    .await;
                return Ok((
                    status,
                    Maud(
                        state
                            .render_html_page(
                                Some(NavbarSelector::Module(module_id)),
                                &format!("Meta Key {key} Voting"),
                                content,
                            )
                            .await,
                    ),
                )
                    .into_response());
            }
        };

        meta_module_ref
            .propose_key_value(key, Arc::clone(value))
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
