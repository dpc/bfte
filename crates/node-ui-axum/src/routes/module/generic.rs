use std::collections::BTreeMap;

use axum::Form;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect};
use bfte_consensus_core::module::ModuleId;
use bfte_module::module::DynModule;
use bfte_node_ui::INodeUiApiExt as _;
use maud::{Markup, html};
use serde::Deserialize;
use tracing::warn;

use crate::error::RequestResult;
use crate::{ArcUiState, LOG_TARGET, UiState};

#[derive(Deserialize)]
pub struct SetUiValueForm {
    name: String,
    value: String,
}

#[derive(Deserialize)]
pub struct CallRpcForm {
    name: String,
    args: String,
}

impl UiState {
    /// Render the generic module UI content (values and RPCs) without the
    /// header. This can be appended to specialized module UIs.
    pub(crate) async fn render_generic_module_content(
        &self,
        module_id: ModuleId,
        module: &DynModule,
    ) -> Markup {
        let ui_values = module.get_ui_values().await;
        let ui_rpcs = module.list_ui_rpcs();

        html! {
            @if !ui_values.is_empty() {

                section {
                    h3 { "Current Configuration" }
                    @if ui_values.is_empty() {
                        p { "No values available." }
                    } @else {
                        // Group values by their group field
                        @let grouped_values = {
                            let mut groups: BTreeMap<Option<String>, Vec<_>> = BTreeMap::new();
                            for (name, info) in &ui_values {
                                groups.entry(info.group.clone()).or_default().push((name, info));
                            }
                            groups
                        };

                        @for (group_name, values) in &grouped_values {
                            @if let Some(group) = group_name {
                                h4 { (group) }
                            }
                            table {
                                thead {
                                    tr {
                                        th { "Name" }
                                        th { "Value" }
                                        th { "Description" }
                                    }
                                }
                                tbody {
                                    @for (name, info) in values {
                                        tr {
                                            td { (name) }
                                            td {
                                                @if info.sensitive && !info.value.is_empty() {
                                                    div x-data="{ revealed: false }" {
                                                        button
                                                            x-show="!revealed"
                                                            "@click"="revealed = true"
                                                            class="text-blue-600 hover:underline"
                                                        {
                                                            "Show"
                                                        }
                                                        code x-show="revealed" style="display: none;" { (info.value) }
                                                    }
                                                } @else {
                                                    code { (info.value) }
                                                }
                                            }
                                            td { (info.description_djot) }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                section {
                    h3 { "Change Configuration" }
                    @let writable_values: Vec<_> = ui_values.iter().filter(|(_, info)| info.writable).collect();
                    @if writable_values.is_empty() {
                        p { "No writable values available." }
                    } @else {
                        div role="status" {
                            p id="error-response-form-set-value" x-merge="update" {}
                        }
                        div x-data="{ selectedField: '' }" {
                            form
                                method="post"
                                "x-target"="_none"
                                "x-target.error"="error-response-form-set-value:error-response"
                                "x-target.away"="_top"
                                "x-target.back"="_top"
                                action=(format!("/ui/module/{}/set_ui_value", module_id))
                            {
                                fieldset role="group" class="configuration-fields" {
                                    select name="name" x-model="selectedField" required {
                                        option value="" { "Select value to set..." }
                                        @for (name, _info) in &writable_values {
                                            option value=(name) { (name) }
                                        }
                                    }

                                    // Dynamic input field based on selected field
                                    @for (name, info) in &writable_values {
                                        @if !info.possible_values.is_empty() {
                                            // Dropdown for fields with possible values
                                            template x-if=(format!("selectedField === '{}'", name)) {
                                                select name="value" {
                                                    option value="" { "Empty value" }
                                                    @for possible_value in &info.possible_values {
                                                        option value=(possible_value) { (possible_value) }
                                                    }
                                                }
                                            }
                                        } @else {
                                            // Text/password input for other fields
                                            template x-if=(format!("selectedField === '{}'", name)) {
                                                input
                                                    type=(if info.sensitive { "password" } else { "text" })
                                                    name="value"
                                                    placeholder=(if info.sensitive { "New password (leave empty to clear)" } else { "New value (leave empty to clear)" });
                                            }
                                        }
                                    }

                                    // Default input when no field is selected
                                    template x-if="selectedField === ''" {
                                        input
                                            type="text"
                                            name="value"
                                            placeholder="Select a field first"
                                            disabled;
                                    }

                                    input type="submit" value="Set";
                                }
                            }
                        }
                    }
                }
            }

            @if !ui_rpcs.is_empty() {
                h2 { "RPC Calls" }

                section {
                    h3 { "Available RPCs" }
                    table {
                        thead {
                            tr {
                                th { "Name" }
                                th { "Description" }
                            }
                        }
                        tbody {
                            @for (name, description) in &ui_rpcs {
                                tr {
                                    td { code { (name) } }
                                    td { (description) }
                                }
                            }
                        }
                    }
                }

                section {
                    h3 { "Call RPC" }
                    div role="status" {
                        p id="error-response-form-call-rpc" x-merge="update" {}
                    }
                    form
                        method="post"
                        "x-target"="_none"
                        "x-target.error"="error-response-form-call-rpc:error-response"
                        "x-target.away"="_top"
                        "x-target.back"="_top"
                        action=(format!("/ui/module/{}/call_rpc", module_id))
                    {
                        fieldset role="group" {
                            select name="name" required {
                                option value="" { "Select RPC to call..." }
                                @for (name, description) in &ui_rpcs {
                                    option value=(name) {
                                        (format!("{} - {}", name, description))
                                    }
                                }
                            }
                            textarea name="args" placeholder="Arguments (JSON)" rows="3" cols="50" {};
                            input type="submit" value="Call RPC";
                        }
                    }
                }
            }

            @if ui_values.is_empty() && ui_rpcs.is_empty() {
                p { "This module does not expose any UI values or RPC calls." }
            }
        }
    }

    pub(crate) async fn get_module_display_name(&self, module_id: ModuleId) -> String {
        let modules_ids_with_kinds = self
            .node_expect()
            .modules
            .get_modules_ids_with_kinds()
            .await;
        if let Some(module_kind) = modules_ids_with_kinds.get(&module_id) {
            self.modules_inits
                .get(module_kind)
                .map(|m| m.display_name().to_string())
                .unwrap_or_else(|| format!("Module {}", module_id))
        } else {
            format!("Module {}", module_id)
        }
    }
}

#[axum::debug_handler]
pub async fn post_set_ui_value(
    Path(module_id): Path<ModuleId>,
    state: State<ArcUiState>,
    Form(form): Form<SetUiValueForm>,
) -> RequestResult<impl IntoResponse> {
    let Some(module) = state.node_expect().modules.get_module(module_id).await else {
        return Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response());
    };

    if module
        .inner
        .set_ui_value(&form.name, &form.value)
        .await
        .is_err()
    {
        warn!(target: LOG_TARGET, %module_id, "Could not apply configuration change");
        return Ok((
            StatusCode::BAD_REQUEST,
            Html(html! {
                p id="error-response" {
                    "Could not apply this configuration change. Check the selected field and its requirements, then retry. "
                    a href=(format!("/ui/module/{module_id}")) { "Return to module" }
                }
            }.into_string()),
        ).into_response());
    }

    state
        .node_expect()
        .node_api
        .wait_for_app_ack_stabilized()
        .await;

    Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response())
}

#[axum::debug_handler]
pub async fn post_call_rpc(
    Path(module_id): Path<ModuleId>,
    state: State<ArcUiState>,
    Form(form): Form<CallRpcForm>,
) -> RequestResult<impl IntoResponse> {
    let Some(module) = state.node_expect().modules.get_module(module_id).await else {
        return Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response());
    };

    // Parse the JSON arguments
    let args: serde_json::Value = if form.args.trim().is_empty() {
        serde_json::Value::Null
    } else {
        match serde_json::from_str(&form.args) {
            Ok(value) => value,
            Err(err) => {
                warn!(target: LOG_TARGET, err = %err, "Invalid JSON arguments for RPC {}: {}", form.name, form.args);
                return Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response());
            }
        }
    };

    let result = match module.inner.handle_ui_rpc(&form.name, args).await {
        Ok(result) => result,
        Err(err) => {
            warn!(target: LOG_TARGET, err = %err, "Could not call RPC {}", form.name);
            return Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response());
        }
    };

    // Log the result for now - in the future we might want to display it
    tracing::info!(
        target: LOG_TARGET,
        "RPC {} returned: {}",
        form.name,
        result
    );

    state
        .node_expect()
        .node_api
        .wait_for_app_ack_stabilized()
        .await;

    Ok(Redirect::to(&format!("/ui/module/{module_id}")).into_response())
}
