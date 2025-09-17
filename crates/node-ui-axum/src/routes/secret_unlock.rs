use std::str::FromStr;

use axum::Form;
use axum::extract::State;
use axum::response::{IntoResponse, Redirect};
use bfte_derive_secret::DeriveableSecret;
use maud::html;
use serde::Deserialize;
use snafu::ResultExt as _;

use crate::ROUTE_SECRET_UNLOCK;
use crate::error::{OtherSnafu, RequestResult};
use crate::fragments::labeled_input;
use crate::misc::Maud;
use crate::state::ArcUiState;

pub async fn get(state: State<ArcUiState>) -> RequestResult<impl IntoResponse> {
    let content = html! {
        section."secret-unlock-form" {
            header {
                h2 { "Peer Secret" }
                p { "Please provide your secret mnemonic to unlock your node." }
            }

            div role="status" {
                p x-sync id="error-response";
            }

            form
                x-target="_none"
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
                button {
                    "Unlock"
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

    state
        .node_expect()
        .node_api
        .submit_secret(secret)
        .await
        .context(OtherSnafu)?;

    Ok(Redirect::to("/"))
}
