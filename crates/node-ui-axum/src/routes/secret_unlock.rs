use std::str::FromStr;

use axum::Form;
use axum::extract::State;
use axum::response::{IntoResponse, Redirect};
use bfte_derive_secret::DeriveableSecret;
use bfte_util_error::whatever2;
use maud::{Html, html};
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

    let can_generate = match state.node.get() {
        None => true,
        Some(node) => !node
            .node_api
            .has_recorded_peer_pubkey()
            .await
            .context(OtherSnafu)?,
    };
    let generated_mnemonic =
        can_generate.then(|| DeriveableSecret::generate().reveal_display().to_string());

    let content = html! {
        section."secret-unlock-form" {
            header {
                h2 { "Unlock Node" }
                p {
                    @if can_generate {
                        "Provide a peer secret mnemonic to start your node. "
                        "Once used, the mnemonic can't change. Make sure to back it up."
                    } @else {
                        "Enter this node's existing peer secret mnemonic."
                    }
                }
                p {
                    "Use " code { "--secret-path" } " to unlock your node automatically on startup."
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
                    @if let Some(mnemonic) = &generated_mnemonic {
                        button
                            type="button"
                            class="mnemonic-generate-btn"
                            data-random-mnemonic=(mnemonic)
                        {
                            "Generate"
                        }
                    }
                    button type="submit" {
                        "Unlock"
                    }
                }
                @if can_generate {
                    p id="mnemonic-copy-status" role="status";
                    div id="mnemonic-backup" hidden {
                        p {
                            "Save this mnemonic somewhere safe before continuing. "
                            "Copying to the clipboard is not a durable backup."
                        }
                        button type="button" id="mnemonic-reveal" aria-expanded="false" {
                            "Reveal for manual backup"
                        }
                        button type="button" id="mnemonic-saved" hidden {
                            "I saved the mnemonic — continue"
                        }
                    }
                }
            }

            @if can_generate {
                script {
                    (Html::from_already_escaped_const(r#"
                    (() => {
                        const section = document.currentScript.closest('section');
                        const form = section.querySelector('form');
                        const input = form.elements.mnemonic;
                        const generate = form.querySelector('[data-random-mnemonic]');
                        const mnemonic = generate.dataset.randomMnemonic;
                        const unlock = form.querySelector('[type="submit"]');
                        const status = form.querySelector('#mnemonic-copy-status');
                        const backup = form.querySelector('#mnemonic-backup');
                        const reveal = form.querySelector('#mnemonic-reveal');
                        const saved = form.querySelector('#mnemonic-saved');
                        let generation = 0;
                        let started = false;
                        let ready = false;

                        function isGenerated() {
                            return started && input.value.trim() === mnemonic;
                        }

                        function refresh() {
                            backup.hidden = !isGenerated();
                            unlock.disabled = isGenerated() && !ready;
                        }

                        function mask() {
                            input.type = 'password';
                            reveal.textContent = 'Reveal for manual backup';
                            reveal.setAttribute('aria-expanded', 'false');
                            saved.hidden = true;
                        }

                        input.addEventListener('input', () => {
                            generation++;
                            ready = false;
                            mask();
                            status.textContent = isGenerated()
                                ? 'Save the generated mnemonic before continuing, or retry Generate to copy it.'
                                : '';
                            refresh();
                        });

                        form.addEventListener('submit', event => {
                            if (isGenerated() && !ready) {
                                event.preventDefault();
                                event.stopImmediatePropagation();
                                status.textContent = 'Save the generated mnemonic before continuing, or retry Generate to copy it.';
                            }
                        }, true);

                        generate.addEventListener('click', async () => {
                            const attempt = ++generation;
                            started = true;
                            ready = false;
                            input.value = mnemonic;
                            mask();
                            refresh();
                            status.textContent = 'Copying mnemonic… Save it somewhere safe before continuing.';
                            try {
                                await navigator.clipboard.writeText(mnemonic);
                                if (attempt !== generation || !isGenerated()) return;
                                ready = true;
                                status.textContent = 'Copied. Save the mnemonic somewhere safe before continuing; the clipboard is not a durable backup.';
                            } catch {
                                if (attempt !== generation || !isGenerated()) return;
                                status.textContent = 'Could not copy the mnemonic. Reveal it and save it manually before continuing.';
                            }
                            refresh();
                        });

                        reveal.addEventListener('click', () => {
                            if (!isGenerated()) return;
                            const visible = input.type === 'password';
                            input.type = visible ? 'text' : 'password';
                            reveal.textContent = visible ? 'Hide mnemonic' : 'Reveal for manual backup';
                            reveal.setAttribute('aria-expanded', String(visible));
                            saved.hidden = !visible;
                        });

                        saved.addEventListener('click', () => {
                            if (!isGenerated() || input.type !== 'text') return;
                            generation++;
                            ready = true;
                            mask();
                            status.textContent = 'Manual backup confirmed. You can now unlock the node.';
                            refresh();
                            unlock.focus();
                        });
                    })();
                    "#))
                }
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
        let mut pending_secret = state.pending_root_secret.lock().expect("Mutex poisoned");
        if pending_secret.is_some() || state.node.get().is_some() {
            whatever2!(
                "A secret was already supplied. This submission was not applied. Reload this page to continue."
            )
            .context(OtherSnafu)?;
        }
        *pending_secret = Some(secret);
    }

    Ok(Redirect::to("/"))
}
