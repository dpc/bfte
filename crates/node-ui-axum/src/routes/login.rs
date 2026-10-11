use axum::Form;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use maud::{Markup, html};
use serde::Deserialize;
use snafu::{OptionExt as _, ResultExt as _};
use tower_sessions::Session;

use crate::error::{OtherSnafu, RequestResult, WrongPasswordSnafu};
use crate::fragments::labeled_input;
use crate::login_destination::LoginDestination;
use crate::middleware::{SESSION_KEY, UserAuth};
use crate::misc::Maud;
use crate::{ArcUiState, ROUTE_LOGIN, ROUTE_UI, UiState};

#[derive(Deserialize)]
pub struct GetInput {
    pub redirect: Option<LoginDestination>,
}
pub async fn get(
    state: State<ArcUiState>,
    Query(query): Query<GetInput>,
) -> RequestResult<impl IntoResponse> {
    Ok(Maud(state.render_login_page(query.redirect).await?).into_response())
}

#[derive(Deserialize)]
pub struct Input {
    pub temporary: Option<String>,
    pub password: String,
    pub redirect: Option<LoginDestination>,
}

pub async fn post(
    state: State<ArcUiState>,
    session: Session,
    Form(form): Form<Input>,
) -> RequestResult<Response> {
    let cur_pass_is_temporary = state.is_ui_password_temporary();

    if cur_pass_is_temporary {
        let temp_pass = form
            .temporary
            .whatever_context("temporary password missing")
            .context(OtherSnafu)?;
        if UiState::pass_hash(&temp_pass) != state.ui_pass_hash() {
            return WrongPasswordSnafu.fail()?;
        }

        state.change_ui_pass(&form.password).await;
    } else {
        if UiState::pass_hash(&form.password) != *state.ui_pass_hash.read().unwrap() {
            return WrongPasswordSnafu.fail()?;
        }
    }

    session
        .insert(SESSION_KEY, &UserAuth)
        .await
        .whatever_context("Could not create session")
        .context(OtherSnafu)?;

    let redirect_url = form
        .redirect
        .as_ref()
        .map_or(ROUTE_UI, LoginDestination::as_str);
    Ok(Redirect::to(redirect_url).into_response())
}

impl UiState {
    pub(crate) async fn render_login_page(
        &self,
        redirect: Option<LoginDestination>,
    ) -> RequestResult<Markup> {
        let pass_is_temporary = self.is_ui_password_temporary();

        let content = html! {
            section ."login-form" {
                header {
                    h2 { "Sign in" }
                }

                div role="status" {
                    p x-sync id="error-response";
                }

                form
                    x-target="_none"
                    "x-target.error"="error-response"
                    "x-target.away"="_top"
                    method="post"
                    action=(ROUTE_LOGIN)
                {
                    // Hidden username field to help browsers distinguish UI credentials
                    // from other password types (like secret mnemonics)
                    input
                        type="text"
                        name="username"
                        value="ui-password"
                        autocomplete="username"
                        style="display:none";

                    @if let Some(ref redirect_url) = redirect {
                        input
                            type="hidden"
                            name="redirect"
                            value=(redirect_url.as_str());
                    }
                    @if pass_is_temporary {
                        p {
                            "To protect remote access, a temporary UI password was generated and printed in the service logs. You must provide it and set your new permanent password."
                        }
                        (
                            labeled_input()
                                .name("temporary")
                                .label("Temporary UI Password")
                                .r#type("text")
                                .placeholder("Enter temporary password (check logs)")
                                .autocomplete("one-time-code")
                                .required(true)
                                .call()
                        )
                    }
                    (
                        labeled_input()
                            .name("password")
                            .label(if pass_is_temporary { "New UI Password" } else { "UI Password" })
                            .r#type("password")
                            .placeholder(if pass_is_temporary { "Set new password" } else { "Enter your password" })
                            .autocomplete(if pass_is_temporary { "new-password" } else { "current-password" })
                            .required(true)
                            .call()
                    )
                    button {
                        "Sign in"
                    }
                }
            }
        };
        Ok(self.render_html_page(None, "Sign in", content).await)
    }
}
