mod api;

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::Poll;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::{get, post};
use bfte_db::Database;
use bfte_derive_secret::DeriveableSecret;
use bfte_node_ui::{BaseUiApi, NodeUiApi};
use tokio::sync::oneshot;
use tower::ServiceExt as _;

use super::api::UnusedBaseApi;
use super::body;
use crate::routes::{init, secret_unlock};
use crate::{ArcUiState, ROUTE_INIT_CONSENSUS, ROUTE_SECRET_UNLOCK, UiState};

async fn state(
    base_api: BaseUiApi,
    node: Option<NodeUiApi>,
    secret: Option<DeriveableSecret>,
) -> ArcUiState {
    Arc::new(
        UiState::new(
            Arc::new(Database::new_in_memory().await.unwrap()),
            Default::default(),
            base_api,
            node,
            None,
            Some("fixture-only"),
            secret,
        )
        .await
        .unwrap(),
    )
}

fn router(state: ArcUiState) -> Router {
    Router::new()
        .route(
            ROUTE_SECRET_UNLOCK,
            get(secret_unlock::get).post(secret_unlock::post),
        )
        .route(ROUTE_INIT_CONSENSUS, post(init::post))
        .with_state(state)
}

fn form(path: &str, fields: impl Into<Body>) -> Request<Body> {
    Request::post(path)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(fields.into())
        .unwrap()
}

fn unlock_form(secret: DeriveableSecret) -> Request<Body> {
    form(
        ROUTE_SECRET_UNLOCK,
        format!(
            "mnemonic={}",
            urlencoding::encode(&secret.reveal_display().to_string())
        ),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stale_unlock_form_cannot_replace_a_pending_secret() {
    for prefilled in [false, true] {
        let original = DeriveableSecret::generate();
        let state = state(Arc::new(UnusedBaseApi), None, prefilled.then_some(original)).await;
        let app = router(state.clone());
        if !prefilled {
            let response = app.clone().oneshot(unlock_form(original)).await.unwrap();
            assert_eq!(response.status(), StatusCode::SEE_OTHER);
        }
        let response = app
            .oneshot(unlock_form(DeriveableSecret::generate()))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert!(
            body(response)
                .await
                .contains("Reload this page to continue.")
        );
        assert!(
            state
                .pending_root_secret
                .lock()
                .unwrap()
                .unwrap()
                .reveal_bytes()
                == original.reveal_bytes()
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_published_node_receives_the_secret_directly() {
    let node = Arc::new(api::SetupNode::default());
    let state = state(Arc::new(UnusedBaseApi), Some(node.clone()), None).await;
    let secret = DeriveableSecret::generate();
    let response = router(state.clone())
        .oneshot(unlock_form(secret))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert!(node.submitted.lock().unwrap().unwrap().reveal_bytes() == secret.reveal_bytes());
    assert!(state.pending_root_secret.lock().unwrap().is_none());
}

/// Get the real unlock page for a locked node with or without a recorded
/// identity.
pub(super) async fn locked_page(recorded: bool) -> String {
    let node = Arc::new(api::SetupNode {
        recorded,
        ..api::SetupNode::default()
    });
    let state = state(Arc::new(UnusedBaseApi), Some(node), None).await;
    let response = router(state)
        .oneshot(
            Request::get(ROUTE_SECRET_UNLOCK)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    body(response).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn generation_is_available_only_before_an_identity_is_recorded() {
    let unrecorded = locked_page(false).await;
    assert!(unrecorded.contains("data-random-mnemonic="));
    assert!(unrecorded.contains("id=\"mnemonic-backup\""));

    let recorded = locked_page(true).await;
    assert!(recorded.contains("existing peer secret mnemonic."));
    assert!(recorded.contains("name=\"mnemonic\""));
    assert!(recorded.contains(">Unlock</button>"));
    assert!(recorded.contains("<code>--secret-path</code>"));
    assert!(!recorded.contains("data-random-mnemonic"));
    assert!(!recorded.contains("mnemonic-copy-status"));
    assert!(!recorded.contains("mnemonic-backup"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_request_that_initializes_the_node_redirects() {
    let (release, gate) = oneshot::channel();
    let state = state(
        Arc::new(api::GatedInit {
            gate: Mutex::new(Some(gate)),
        }),
        None,
        Some(DeriveableSecret::generate()),
    )
    .await;
    let app = router(state.clone());
    let mut first = pin!(app.clone().oneshot(form(ROUTE_INIT_CONSENSUS, "")));
    let mut second = pin!(app.oneshot(form(ROUTE_INIT_CONSENSUS, "")));
    poll_fn(|cx| {
        assert!(first.as_mut().poll(cx).is_pending());
        assert!(second.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;

    release.send(true).unwrap();
    assert_eq!(first.await.unwrap().status(), StatusCode::SEE_OTHER);
    let response = second.await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(body(response).await.contains("Already initialized"));
    assert!(state.pending_root_secret.lock().unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_create_can_be_retried_without_reentering_the_secret() {
    let (release, gate) = oneshot::channel();
    release.send(false).unwrap();
    let state = state(
        Arc::new(api::GatedInit {
            gate: Mutex::new(Some(gate)),
        }),
        None,
        Some(DeriveableSecret::generate()),
    )
    .await;
    let app = router(state);
    let response = app
        .clone()
        .oneshot(form(ROUTE_INIT_CONSENSUS, ""))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let response = app.oneshot(form(ROUTE_INIT_CONSENSUS, "")).await.unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
}
