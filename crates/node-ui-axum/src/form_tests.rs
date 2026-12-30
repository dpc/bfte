//! Production-rendered fixtures for the isolated browser error lifecycle test.

mod api;
mod login;
mod meta_vote;
mod module_page;
mod setter;
mod setup;

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Form;
use axum::body::{Body, to_bytes};
use axum::extract::State;
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use bfte_consensus_core::module::ModuleId;
use bfte_consensus_core::peer::PeerSeckey;
use bfte_consensus_core::peer_set::PeerSet;
use bfte_db::Database;
use bfte_module::module::{DynModule, DynModuleInit, IModuleInit, ModuleInitArgs};
use bfte_module_consensus_ctrl::{ConsensusCtrlModule, ConsensusCtrlModuleInit};
use maud::{Markup, html};
use tower::ServiceExt as _;

use crate::UiState;
use crate::error::UserRequestError;
use crate::routes::module::consensus_ctrl::AddPeerFormStage;
use crate::routes::module::generic::{CallRpcForm, SetUiValueForm};

async fn body(response: Response) -> String {
    String::from_utf8(
        to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap()
}

async fn fixtures() -> BTreeMap<String, String> {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let init = ConsensusCtrlModuleInit;
    let module_id = ModuleId::new(0);
    let peer = PeerSeckey::generate().pubkey();
    let inits: BTreeMap<_, DynModuleInit> = BTreeMap::from([(
        bfte_module_meta::KIND,
        Arc::new(bfte_module_meta::MetaModuleInit) as DynModuleInit,
    )]);
    let args = ModuleInitArgs::new(
        module_id,
        db.clone(),
        init.max_supported_version(),
        inits.clone(),
        peer,
    );
    args.db
        .write_with_expect(|tx| {
            init.bootstrap_consensus(
                tx,
                module_id,
                init.max_supported_version(),
                PeerSet::new([peer]).unwrap(),
            )
        })
        .await;
    let module = init.init(args).await.unwrap();
    let state = Arc::new(
        UiState::new(
            db,
            inits,
            Arc::new(api::UnusedBaseApi),
            None,
            None,
            Some("fixture-only"),
            None,
        )
        .await
        .unwrap(),
    );
    let consensus = (module.as_ref() as &dyn Any)
        .downcast_ref::<ConsensusCtrlModule>()
        .unwrap();
    let generic: DynModule = Arc::new(api::FormModule);
    let combined = html! {
        (state.render_consensus_module_page(module_id, consensus).await)
        (state.render_generic_module_content(ModuleId::new(7), &generic).await)
    };
    let mut pages = BTreeMap::from([
        (
            "responsive.html".to_owned(),
            crate::page::render_page_shell(
                crate::page::render_html_head("Responsive shell"),
                crate::page::render_page_navbar(
                    crate::page::NavbarSelector::General,
                    [
                        (module_id, "Consensus Control"),
                        (ModuleId::new(7), "Metadata"),
                    ],
                ),
                combined.clone(),
            )
            .into_string(),
        ),
        (
            "login.html".to_owned(),
            state.render_login_page(None).await.unwrap().into_string(),
        ),
        (
            "unlock.html".to_owned(),
            body(
                crate::routes::secret_unlock::get(State(state.clone()))
                    .await
                    .unwrap()
                    .into_response(),
            )
            .await,
        ),
        (
            "init.html".to_owned(),
            state
                .render_consensus_init_page()
                .await
                .unwrap()
                .into_string(),
        ),
        (
            "module.html".to_owned(),
            state
                .render_html_page(None, "Form fixtures", combined)
                .await
                .into_string(),
        ),
    ]);
    pages.insert(
        "unlock-recorded.html".to_owned(),
        setup::locked_page(true).await,
    );
    pages.extend(login::fixtures().await);
    pages.extend(setter::fixtures().await);
    for (filename, message) in [
        ("confirm.html", "Verification failed"),
        ("confirm-again.html", "Verification failed again"),
    ] {
        pages.insert(
            filename.to_owned(),
            state
                .render_add_peer_form(
                    module_id,
                    AddPeerFormStage::Confirm {
                        peer_pubkey: peer,
                        error_message: message.to_owned(),
                    },
                )
                .into_string(),
        );
    }
    for (filename, error) in [
        ("error-first.html", UserRequestError::WrongPassword),
        ("error-second.html", UserRequestError::InvalidData),
    ] {
        pages.insert(filename.to_owned(), body(error.into_response()).await);
    }

    // Exercise real typed extraction and the production non-HTML error middleware,
    // without calling module handlers or starting a node.
    let router = axum::Router::new()
        .route(
            "/set",
            post(|Form(_): Form<SetUiValueForm>| async { StatusCode::NO_CONTENT }),
        )
        .route(
            "/rpc",
            post(|Form(_): Form<CallRpcForm>| async { StatusCode::NO_CONTENT }),
        )
        .layer(axum::middleware::from_fn(
            crate::middleware::hypermedia_errors,
        ));
    for route in ["set", "rpc"] {
        let response = router
            .clone()
            .oneshot(
                Request::post(format!("/{route}"))
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from("name=sample"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        pages.insert(format!("extract-{route}.html"), body(response).await);
    }
    pages
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sensitive_value_initial_concealment() {
    let pages = fixtures().await;
    let markup = &pages["module.html"];
    assert!(markup.contains(
        "<div x-data=\"{ revealed: false }\"><button x-show=\"!revealed\" @click=\"revealed = true\""
    ));
    assert!(markup.contains(
        ">Show</button><code x-show=\"revealed\" style=\"display: none;\">SYNTHETIC_CONCEALED_VALUE</code>"
    ));
    assert!(markup.contains("<td>text</td><td><code>initial</code></td>"));
    assert!(markup.contains("<td>password</td><td><code></code></td>"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn consensus_add_control_labels() {
    let pages = fixtures().await;
    for (page, id, label, control) in [
        (
            "module.html",
            "add-peer-public-key",
            "Peer public key",
            "input",
        ),
        (
            "confirm.html",
            "add-peer-public-key",
            "Peer public key",
            "input",
        ),
        (
            "confirm-again.html",
            "add-peer-public-key",
            "Peer public key",
            "input",
        ),
        ("module.html", "add-module-kind", "Module to add", "select"),
    ] {
        let markup = &pages[page];
        assert_eq!(markup.matches(&format!("id=\"{id}\"")).count(), 1);
        assert_eq!(markup.matches(&format!("for=\"{id}\"")).count(), 1);
        let form = markup
            .split("<form")
            .find(|form| form.contains(&format!("id=\"{id}\"")))
            .unwrap()
            .split("</form>")
            .next()
            .unwrap();
        assert!(form.contains(&format!(
            "<label for=\"{id}\">{label}</label><fieldset role=\"group\"><{control} id=\"{id}\""
        )));
    }
    assert!(pages["module.html"].contains(
        "<select id=\"add-module-kind\" name=\"module_kind\" required><option value=\"\">Select module to add...</option>"
    ));
    assert!(pages["module.html"].contains(
        "<input id=\"add-peer-public-key\" type=\"text\" name=\"peer_pubkey\"><input type=\"submit\" value=\"Add\">"
    ));
    for page in ["confirm.html", "confirm-again.html"] {
        assert!(pages[page].contains(
            "<input id=\"add-peer-public-key\" type=\"text\" name=\"peer_pubkey\" value=\""
        ));
        assert!(pages[page].contains(
            "<input type=\"checkbox\" name=\"force_add\" value=\"true\">Force adding without verification"
        ));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn error_target_markup() {
    let pages = fixtures().await;
    for page in ["login.html", "unlock.html"] {
        assert!(pages[page].contains(
            "x-target=\"_none\" x-target.error=\"error-response\" x-target.away=\"_top\""
        ));
    }
    for (page, ids) in [
        ("init.html", &["create", "join"][..]),
        (
            "module.html",
            &["remove", "add-module", "add", "set-value", "call-rpc"][..],
        ),
        ("confirm.html", &["add"][..]),
    ] {
        for id in ids {
            assert!(pages[page].contains(&format!(
                "id=\"error-response-form-{id}\" x-merge=\"update\""
            )));
            assert!(pages[page].contains(&format!(
                "x-target.error=\"error-response-form-{id}:error-response\""
            )));
        }
    }
    for page in ["module.html", "confirm.html"] {
        let form = pages[page]
            .split("<form id=\"add-peer-form\"")
            .nth(1)
            .unwrap()
            .split('>')
            .next()
            .unwrap();
        assert!(!form.contains("x-merge"));
        assert!(form.contains("x-target=\"add-peer-form error-response-form-add\""));
    }
}

/// Export real markup; the Python fixture server supplies isolated HTTP
/// outcomes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run by tests/form_errors.py with a temporary fixture directory"]
async fn export_form_fixtures() {
    let output = std::path::PathBuf::from(std::env::var_os("BFTE_FORM_FIXTURES").unwrap());
    for (filename, markup) in fixtures().await {
        std::fs::write(output.join(filename), markup).unwrap();
    }
    let done: Markup = html! { p id="done" { "Navigated" } };
    std::fs::write(output.join("done.html"), done.into_string()).unwrap();
}
