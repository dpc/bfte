use std::any::Any;
use std::collections::BTreeMap;

use axum::Form;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect};
use bfte_consensus_core::module::{ModuleId, ModuleKind};
use bfte_consensus_core::peer::PeerPubkey;
use bfte_module::module::config::ModuleConfig;
use bfte_module_consensus_ctrl::ConsensusCtrlModule;
use bfte_node_ui::INodeUiApiExt as _;
use bfte_util_error::fmt::FmtCompact as _;
use maud::{Markup, html};
use snafu::ResultExt as _;
use tracing::warn;

use super::{AddModuleVoteForm, AddPeerVoteForm, RemovePeerVoteForm};
use crate::error::{OtherSnafu, RequestResult};
use crate::misc::Maud;
use crate::{ArcUiState, LOG_TARGET, UiState};

pub enum AddPeerFormStage {
    Start,
    Confirm {
        peer_pubkey: PeerPubkey,
        error_message: String,
    },
}

impl UiState {
    pub(crate) async fn render_consensus_module_page(
        &self,
        module_id: bfte_consensus_core::module::ModuleId,
        consensus_module_ref: &bfte_module_consensus_ctrl::ConsensusCtrlModule,
    ) -> maud::PreEscaped<String> {
        let module_configs = consensus_module_ref.get_modules_configs().await;
        let peer_set = consensus_module_ref.get_peer_set().await;
        let add_peer_votes = consensus_module_ref.get_add_peer_votes().await;
        let remove_peer_votes = consensus_module_ref.get_remove_peer_votes().await;
        let add_module_votes = consensus_module_ref.get_add_module_votes().await;
        html! {
            header {
                h1 { "Consensus Ctrl" }
            }

            h2 { "Membership" }

            section {
                h3 { "Current Peers" }
                ul {
                    @for peer in &peer_set {
                        li { (format!("{peer}")) }
                    }
                }
            }

            section {
                h3 { "Add Peer" }
                @if !add_peer_votes.is_empty() {
                    h4 { "Pending Votes:" }
                    ul {
                        @for (voter, voted_for) in &add_peer_votes {
                            li { (format!("{} → {}", voter.to_short(), voted_for)) }
                        }
                    }
                }
                (self.render_add_peer_form(module_id, AddPeerFormStage::Start))
            }

            section {
                h3 { "Remove Peer" }
                @if !remove_peer_votes.is_empty() {
                    h4 { "Pending Votes:" }
                    ul {
                        @for (voter, voted_for) in &remove_peer_votes {
                            li { (format!("{} → {}", voter.to_short(), voted_for)) }
                        }
                    }
                }
                div role="status" {
                    p id="error-response-form-remove" x-merge="update";
                }
                form
                    method="post"
                    x-target="_none"
                    "x-target.error"="error-response-form-remove:error-response"
                    "x-target.away"="_top"
                    "x-target.back"="_top"
                    action=(format!("/ui/module/{}/remove_peer_vote", module_id))
                {
                    fieldset role="group" {
                        input type="text" name="peer_pubkey" placeholder="Peer's public key" required;
                        input type="submit" value ="Remove";
                    }
                }
            }

            h2 { "Modules" }

            section {
                h3 { "Active modules" }
                table {
                    thead {
                        tr {
                            th { "Module ID" }
                            th { "Module Kind" }
                            th { "Consensus Version" }
                        }
                    }
                    tbody {
                        @for (module_id, config) in &module_configs {
                            tr {
                                td { (format!("{module_id}")) }
                                td {
                                    (self.get_module_kind_display_name(&config.kind))
                                }
                                td { (format!("{}", config.version)) }
                            }
                        }
                    }
                }
            }

            section {
                h3 { "Add Module" }
                @if !add_module_votes.is_empty() {
                    h4 { "Pending Votes:" }
                    ul {
                        @for (voter, (module_kind, consensus_version)) in &add_module_votes {
                            li {
                                @let module_name = self.get_module_kind_display_name(module_kind);
                                (format!("{} → {} (v{})", voter.to_short(), module_name, consensus_version))
                            }
                        }
                    }
                }
                (self.render_add_module_form(module_id, &module_configs).await)
            }
        }
    }

    async fn render_add_module_form(
        &self,
        module_id: ModuleId,
        existing_modules: &BTreeMap<ModuleId, ModuleConfig>,
    ) -> Markup {
        // Get existing module kinds
        let existing_kinds: std::collections::HashSet<ModuleKind> = existing_modules
            .values()
            .map(|config| config.kind)
            .collect();

        // Filter available module kinds
        let available_kinds: Vec<(ModuleKind, &str, u16, u16)> = self
            .modules_inits
            .iter()
            .filter_map(|(kind, init)| {
                // Skip singleton modules that already exist
                if init.singleton() && existing_kinds.contains(kind) {
                    return None;
                }

                let display_name = self.get_module_kind_display_name(kind);
                let supported_versions = init.supported_versions();

                // Get the latest supported version (highest major, then highest minor)
                if let Some((&major, &minor)) = supported_versions.iter().max() {
                    // Since these are tuple structs, we need to access the inner value
                    // For now, let's use the Display trait since they derive From which includes
                    // Display
                    let major_str = format!("{}", major);
                    let minor_str = format!("{}", minor);
                    let major_val: u16 = major_str.parse().unwrap_or(0);
                    let minor_val: u16 = minor_str.parse().unwrap_or(0);
                    Some((*kind, display_name, major_val, minor_val))
                } else {
                    None
                }
            })
            .collect();

        if available_kinds.is_empty() {
            html! {
                p { "No modules available to add." }
            }
        } else {
            html! {
                div role="status" {
                    p id="error-response-form-add-module" x-merge="update" {}
                }
                form
                    method="post"
                    "x-target"="_none"
                    "x-target.error"="error-response-form-add-module:error-response"
                    "x-target.away"="_top"
                    "x-target.back"="_top"
                    action=(format!("/ui/module/{}/add_module_vote", module_id))
                {
                    label for="add-module-kind" { "Module to add" }
                    fieldset role="group" {
                        select id="add-module-kind" name="module_kind" required {
                            option value="" { "Select module to add..." }
                            @for (kind, display_name, major, minor) in &available_kinds {
                                option value=(format!("{}:{}.{}", kind, major, minor)) {
                                    (format!("{} (v{}.{})", display_name, major, minor))
                                }
                            }
                        }
                        input type="submit" value="Add Module";
                    }
                }
            }
        }
    }

    fn get_module_kind_display_name(&self, kind: &ModuleKind) -> &str {
        self.modules_inits
            .get(kind)
            .map(|m| m.display_name())
            .unwrap_or("Unknown")
    }

    pub fn render_add_peer_form(&self, module_id: ModuleId, stage: AddPeerFormStage) -> Markup {
        let (peer_pubkey, error_message) = if let AddPeerFormStage::Confirm {
            peer_pubkey,
            error_message,
        } = stage
        {
            (Some(peer_pubkey), Some(error_message))
        } else {
            (None, None)
        };

        html! {
            div role="status" {
                p id="error-response-form-add" x-merge="update" {
                    @if let Some(error_message) = error_message.clone() {
                        (error_message)
                    }
                };
            }
            form
                id="add-peer-form"
                method="post"
                x-target="add-peer-form error-response-form-add"
                "x-target.error"="error-response-form-add:error-response"
                "x-target.away"="_top"
                "x-target.back"="_top"
                action=(format!("/ui/module/{}/add_peer_vote", module_id))
            {
                label for="add-peer-public-key" { "Peer public key" }
                fieldset role="group" {
                    input id="add-peer-public-key" type="text" name="peer_pubkey" value=[peer_pubkey];

                    input type="submit" value="Add";
                }
                @if error_message.is_some() {
                    label {
                        input type="checkbox" name="force_add" value="true";
                        "Force adding without verification"
                    }
                }
            }
        }
    }
}

#[axum::debug_handler]
pub async fn post_add_peer_vote(
    Path(module_id): Path<ModuleId>,
    state: State<ArcUiState>,
    Form(form): Form<AddPeerVoteForm>,
) -> RequestResult<impl IntoResponse> {
    let Some(module) = state.node_expect().modules.get_module(module_id).await else {
        return Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response());
    };

    if module.config.kind == bfte_module_consensus_ctrl::KIND {
        let Some(consensus_module_ref) =
            (module.inner.as_ref() as &dyn Any).downcast_ref::<ConsensusCtrlModule>()
        else {
            return Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response());
        };

        // Check if verification is needed (when force_add is false)
        if !form.force_add {
            match state
                .node_expect()
                .node_api
                .verify_peer_ok_to_add(&form.peer_pubkey)
                .await
            {
                Ok(_) => {
                    // Verification succeeded, proceed normally
                }
                Err(verification_error) => {
                    // Return the form with error message and force checkbox
                    let error_message = format!("Verification failed: {}", verification_error);
                    let verification_form_html = state.render_add_peer_form(
                        module_id,
                        AddPeerFormStage::Confirm {
                            peer_pubkey: form.peer_pubkey,
                            error_message,
                        },
                    );
                    return Ok(
                        ([("X-Target", "closest form")], Maud(verification_form_html))
                            .into_response(),
                    );
                }
            }
        }

        consensus_module_ref
            .set_pending_add_peer_vote(form.peer_pubkey)
            .await.inspect_err(|err| {
                warn!(target: LOG_TARGET, err = %err.fmt_compact(), "Could not submit add peer vote");
            }).context(OtherSnafu)?;

        state
            .node_expect()
            .node_api
            .wait_for_app_ack_stabilized()
            .await;
    }
    Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response())
}

#[axum::debug_handler]
pub async fn post_remove_peer_vote(
    Path(module_id): Path<ModuleId>,
    state: State<ArcUiState>,
    Form(form): Form<RemovePeerVoteForm>,
) -> RequestResult<impl IntoResponse> {
    let Some(module) = state.node_expect().modules.get_module(module_id).await else {
        return Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response());
    };

    if module.config.kind == bfte_module_consensus_ctrl::KIND {
        let Some(consensus_module_ref) =
            (module.inner.as_ref() as &dyn Any).downcast_ref::<ConsensusCtrlModule>()
        else {
            return Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response());
        };

        consensus_module_ref
            .set_pending_remove_peer_vote(form.peer_pubkey)
            .await.inspect_err(|err| {
                warn!(target: LOG_TARGET, err = %err.fmt_compact(), "Could not submit remove peer vote");
            }).context(OtherSnafu)?;

        state
            .node_expect()
            .node_api
            .wait_for_app_ack_stabilized()
            .await;
    }

    Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response())
}

#[axum::debug_handler]
pub async fn post_add_module_vote(
    Path(module_id): Path<ModuleId>,
    state: State<ArcUiState>,
    Form(form): Form<AddModuleVoteForm>,
) -> RequestResult<impl IntoResponse> {
    let Some(module) = state.node_expect().modules.get_module(module_id).await else {
        return Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response());
    };

    if module.config.kind == bfte_module_consensus_ctrl::KIND {
        let Some(consensus_module_ref) =
            (module.inner.as_ref() as &dyn Any).downcast_ref::<ConsensusCtrlModule>()
        else {
            return Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response());
        };

        consensus_module_ref
            .set_pending_add_module_vote(form.module_kind.kind, form.module_kind.version)
            .await
            .inspect_err(|err| {
                warn!(target: LOG_TARGET, err = %err.fmt_compact(), "Could not submit add module vote");
            })
            .context(OtherSnafu)?;

        state
            .node_expect()
            .node_api
            .wait_for_app_ack_stabilized()
            .await;
    }

    Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response())
}
