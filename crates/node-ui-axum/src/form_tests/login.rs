//! Handler checks and production response fixtures for temporary enrollment.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::Form;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse as _;
use bfte_db::Database;
use tower_sessions::{MemoryStore, Session};

use crate::UiState;
use crate::middleware::{SESSION_KEY, UserAuth};
use crate::routes::login::{Input, post};

pub(super) async fn fixtures() -> BTreeMap<String, String> {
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
    let mut pages = BTreeMap::from([(
        "login-temporary.html".to_owned(),
        state
            .render_login_page(Some("/destination?kept=yes".to_owned().try_into().unwrap()))
            .await
            .unwrap()
            .into_string(),
    )]);
    for temporary in [true, false] {
        state
            .ui_pass_is_temporary
            .store(temporary, Ordering::SeqCst);
        let before = state.ui_pass_hash();
        let stored = UiState::load_ui_pass_hash(&state.db).await;
        let session = Session::new(None, Arc::new(MemoryStore::default()), None);
        for _ in 0..2 {
            let response = post(
                State(state.clone()),
                session.clone(),
                Form(Input {
                    temporary: Some("incorrect".to_owned()),
                    password: "new-fixture-password".to_owned(),
                    redirect: Some("/destination?kept=yes".to_owned().try_into().unwrap()),
                }),
            )
            .await
            .unwrap_err()
            .into_response();
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            assert!(!response.headers().contains_key(header::LOCATION));
            let body = super::body(response).await;
            assert_eq!(body, "<p id=\"error-response\">Wrong Password</p>");
            assert!(state.ui_pass_hash() == before);
            assert_eq!(state.is_ui_password_temporary(), temporary);
            assert!(UiState::load_ui_pass_hash(&state.db).await == stored);
            assert!(
                session
                    .get::<UserAuth>(SESSION_KEY)
                    .await
                    .unwrap()
                    .is_none()
            );
            assert!(!session.is_modified());
            if temporary {
                pages.insert("temporary-error.html".to_owned(), body);
            }
        }
    }
    state.ui_pass_is_temporary.store(true, Ordering::SeqCst);
    let session = Session::new(None, Arc::new(MemoryStore::default()), None);
    let response = post(
        State(state.clone()),
        session.clone(),
        Form(Input {
            temporary: Some("temporary-fixture".to_owned()),
            password: "new-fixture-password".to_owned(),
            redirect: Some("/destination?kept=yes".to_owned().try_into().unwrap()),
        }),
    )
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        response.headers()[header::LOCATION],
        "/destination?kept=yes"
    );
    assert!(state.ui_pass_hash() == UiState::pass_hash("new-fixture-password"));
    assert!(UiState::load_ui_pass_hash(&state.db).await == Some(state.ui_pass_hash()));
    assert!(!state.is_ui_password_temporary());
    assert!(
        session
            .get::<UserAuth>(SESSION_KEY)
            .await
            .unwrap()
            .is_some()
    );
    pages
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn temporary_password_outcomes() {
    fixtures().await;
}
