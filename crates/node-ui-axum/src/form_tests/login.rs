//! Handler checks and production response fixtures for temporary enrollment.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::task::{Context, Waker};

use axum::Form;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use bfte_db::Database;
use tower_sessions::{MemoryStore, Session};

use crate::UiState;
use crate::middleware::{SESSION_KEY, UserAuth};
use crate::routes::login::{Input, post};

async fn temporary_state() -> Arc<UiState> {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let state = Arc::new(
        UiState::new(
            db,
            BTreeMap::new(),
            Arc::new(super::api::UnusedBaseApi),
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap(),
    );
    // Replace only the random in-memory credential, retaining fresh enrollment
    // state.
    *state.ui_pass_hash.write().unwrap() = UiState::pass_hash("temporary-fixture");
    assert!(state.is_ui_password_temporary());
    state
}

fn input(temporary: &str, password: &str) -> Form<Input> {
    Form(Input {
        temporary: Some(temporary.to_owned()),
        password: password.to_owned(),
        redirect: Some("/destination?kept=yes".to_owned().try_into().unwrap()),
    })
}

fn new_session() -> Session {
    Session::new(None, Arc::new(MemoryStore::default()), None)
}

async fn assert_rejected(response: Response, session: &Session) -> String {
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(!response.headers().contains_key(header::LOCATION));
    let body = super::body(response).await;
    assert_eq!(body, "<p id=\"error-response\">Wrong Password</p>");
    assert!(
        session
            .get::<UserAuth>(SESSION_KEY)
            .await
            .unwrap()
            .is_none()
    );
    assert!(!session.is_modified());
    body
}

async fn assert_credential(state: &UiState, password: &str, temporary: bool) {
    let hash = UiState::pass_hash(password);
    assert!(state.ui_pass_hash() == hash);
    assert_eq!(state.is_ui_password_temporary(), temporary);
    assert!(UiState::load_ui_pass_hash(&state.db).await == (!temporary).then_some(hash));
}

pub(super) async fn fixtures() -> BTreeMap<String, String> {
    let state = temporary_state().await;
    let mut pages = BTreeMap::from([(
        "login-temporary.html".to_owned(),
        state
            .render_login_page(Some("/destination?kept=yes".to_owned().try_into().unwrap()))
            .await
            .unwrap()
            .into_string(),
    )]);
    let session = new_session();
    for _ in 0..2 {
        let response = post(
            State(state.clone()),
            session.clone(),
            input("incorrect", "new-fixture-password"),
        )
        .await
        .unwrap_err()
        .into_response();
        let body = assert_rejected(response, &session).await;
        pages.insert("temporary-error.html".to_owned(), body);
        assert_credential(&state, "temporary-fixture", true).await;
    }

    let session = new_session();
    let response = post(
        State(state.clone()),
        session.clone(),
        input("temporary-fixture", "new-fixture-password"),
    )
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        response.headers()[header::LOCATION],
        "/destination?kept=yes"
    );
    assert_credential(&state, "new-fixture-password", false).await;
    assert!(
        session
            .get::<UserAuth>(SESSION_KEY)
            .await
            .unwrap()
            .is_some()
    );

    let session = new_session();
    for _ in 0..2 {
        let response = post(
            State(state.clone()),
            session.clone(),
            input("incorrect", "wrong-fixture-password"),
        )
        .await
        .unwrap_err()
        .into_response();
        assert_rejected(response, &session).await;
        assert_credential(&state, "new-fixture-password", false).await;
    }
    pages
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn temporary_password_outcomes() {
    fixtures().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_one_overlapping_enrollment_succeeds() {
    let state = temporary_state().await;
    let cloned_state = Arc::new(state.as_ref().clone());
    let first_session = new_session();
    let second_session = new_session();
    let mut first = std::pin::pin!(post(
        State(state.clone()),
        first_session.clone(),
        input("temporary-fixture", "first-password"),
    ));
    let mut second = std::pin::pin!(post(
        State(cloned_state),
        second_session.clone(),
        input("temporary-fixture", "second-password"),
    ));

    // Queue both requests in temporary mode before either can enroll.
    {
        let _enrollment = state.ui_pass_enrollment.lock().await;
        let mut cx = Context::from_waker(Waker::noop());
        assert!(first.as_mut().poll(&mut cx).is_pending());
        assert!(second.as_mut().poll(&mut cx).is_pending());
    }

    let (first, second) = tokio::join!(first, second);
    let first = first.unwrap();
    assert_eq!(first.status(), StatusCode::SEE_OTHER);
    assert_eq!(first.headers()[header::LOCATION], "/destination?kept=yes");
    assert!(
        first_session
            .get::<UserAuth>(SESSION_KEY)
            .await
            .unwrap()
            .is_some()
    );
    assert_rejected(second.unwrap_err().into_response(), &second_session).await;
    assert_credential(&state, "first-password", false).await;
}
