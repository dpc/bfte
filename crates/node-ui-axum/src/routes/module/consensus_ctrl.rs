use std::collections::BTreeMap;

use bfte_consensus_core::module::{ModuleId, ModuleKind};
use bfte_module::module::config::ModuleConfig;
use maud::{Markup, html};

use crate::UiState;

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
                div role="status" {
                    p id="error-response-form-add";
                }
                form
                    method="post"
                    x-target="_none"
                    "x-target.error"="error-response-form-add:error-response"
                    "x-target.away"="_top"
                    "x-target.back"="_top"
                    action=(format!("/ui/module/{}/add_peer_vote", module_id))
                {
                    fieldset role="group" {
                        input type="text" name="peer_pubkey" placeholder="Peer's public key" required;
                        input type="submit" value="Add";
                    }
                }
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
                    p id="error-response-form-remove";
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
                    p id="error-response-form-add-module" {}
                }
                form
                    method="post"
                    "x-target"="_none"
                    "x-target.error"="error-response-form-add-module:error-response"
                    "x-target.away"="_top"
                    "x-target.back"="_top"
                    action=(format!("/ui/module/{}/add_module_vote", module_id))
                {
                    fieldset role="group" {
                        select name="module_kind" required {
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
}
