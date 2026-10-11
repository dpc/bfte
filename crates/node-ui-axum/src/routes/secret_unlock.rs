use std::str::FromStr;

use axum::Form;
use axum::extract::State;
use axum::response::{IntoResponse, Redirect};
use bfte_derive_secret::DeriveableSecret;
use maud::{PreEscaped, html};
use serde::Deserialize;
use snafu::ResultExt as _;

use crate::error::{OtherSnafu, RequestResult};
use crate::fragments::labeled_input;
use crate::misc::Maud;
use crate::state::ArcUiState;
use crate::{ROUTE_SECRET_UNLOCK, ROUTE_UI};

pub async fn get(state: State<ArcUiState>) -> RequestResult<impl IntoResponse> {
    // If secret unlock is not needed, redirect to root
    if !state.needs_secret_unlock().context(OtherSnafu)? {
        return Ok(Redirect::to(ROUTE_UI).into_response());
    }

    let generated_mnemonic = DeriveableSecret::generate().reveal_display().to_string();

    let content = html! {
        section."secret-unlock-form" {
            header {
                h2 { "Unlock Node" }
                p {
                    "Provide peer secret mnemonic to start your node. "
                    "Once used the mnemonic can't change - make sure to back it up."
                }
                p {
                    "You can use " code { "--secret-path" } " command line to unlock your node automatically on start."
                }
            }

            div role="status" {
                p x-sync id="error-response";
            }

            form
                x-target="_none"
                "x-target.error"="error-response"
                "x-target.away"="_top"
                method="post"
                action=(ROUTE_SECRET_UNLOCK)
            {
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

                div class="mnemonic-buttons-container" {
                    button
                        type="button"
                        class="mnemonic-generate-btn"
                        data-random-mnemonic=(generated_mnemonic)
                        onclick="useGeneratedMnemonic(this)"
                    {
                        "Generate"
                    }
                    button {
                        "Unlock"
                    }
                }
            }

            script {
                (PreEscaped(
                    r#"
                    async function useGeneratedMnemonic(button) {
                        const mnemonic = button.getAttribute('data-random-mnemonic');
                        const mnemonicInput = document.querySelector('input[name="mnemonic"]');
                        
                        // Set the mnemonic in the input field
                        mnemonicInput.value = mnemonic;
                        
                        try {
                            // Copy to clipboard
                            await navigator.clipboard.writeText(mnemonic);
                            
                            // Show feedback
                            const originalText = button.textContent;
                            button.textContent = 'Copied';
                            
                            setTimeout(() => {
                                button.textContent = originalText;
                            }, 2000);
                        } catch (error) {
                            console.error('Failed to copy to clipboard:', error);
                        }
                    }
                    "#
                ))
            }
        }
    };

    let page = state.render_html_page(None, "Unlock Secret", content).await;
    Ok(Maud(page).into_response())
}

#[derive(Deserialize)]
pub struct SecretForm {
    mnemonic: String,
}

pub async fn post(
    state: State<ArcUiState>,
    Form(form): Form<SecretForm>,
) -> RequestResult<impl IntoResponse> {
    let secret = DeriveableSecret::from_str(form.mnemonic.trim())
        .whatever_context("Invalid mnemonic")
        .context(OtherSnafu)?;

    // Check if node is already initialized
    if let Some(node) = state.node.get() {
        // Node exists, submit secret to it
        node.node_api
            .submit_secret(secret)
            .await
            .context(OtherSnafu)?;
    } else {
        // No node yet, store as pending secret
        *state.pending_root_secret.lock().expect("Mutex poisoned") = Some(secret);
    }

    Ok(Redirect::to("/"))
}
