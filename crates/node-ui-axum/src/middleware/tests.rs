use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, COOKIE, LOCATION, REFERER, SET_COOKIE};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse as _, Response};
use axum::routing::get;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_db::Database;
use bfte_derive_secret::DeriveableSecret;
use bfte_invite::Invite;
use bfte_node_ui::{IBaseUiApi, NodeUiApi};
use bfte_util_error::{Whatever, WhateverResult};
use tower::ServiceExt as _;
use tower_sessions::{MemoryStore, SessionManagerLayer};

use super::{cache_control, require_auth};
use crate::assets::{
    ROUTE_ALPINEAJAX_JS, ROUTE_ALPINEJS_JS, ROUTE_LOGO_SVG, ROUTE_PICO_CSS, ROUTE_STATUS_JS,
    ROUTE_STYLE_CSS,
};
use crate::error::{RequestError, UserRequestError};
use crate::routes::{login, module};
use crate::{ROUTE_LOGIN, ROUTE_MODULE_META_KEY_REDIRECT, UiState};

#[tokio::test]
async fn ui_server_errors_return_uncacheable_html_fragments() {
    let app = Router::new()
        .route(
            "/internal-error",
            get(|| async {
                RequestError::InternalServerError {
                    msg: "private diagnostic",
                }
            }),
        )
        .route(
            "/create-error",
            get(|| async {
                RequestError::from(UserRequestError::ConsensusCreate {
                    source: Whatever::without_source("database unavailable"),
                })
            }),
        )
        .layer(axum::middleware::from_fn(cache_control));

    for (path, message) in [
        ("/internal-error", "Server Error"),
        (
            "/create-error",
            "Failed to create consensus: database unavailable",
        ),
    ] {
        let response = unauthenticated_request(&app, Method::GET, path, None).await;
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
        assert_eq!(response.headers()[CONTENT_TYPE], "text/html; charset=utf-8");
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(body, format!(r#"<p id="error-response">{message}</p>"#));
    }
}

#[tokio::test]
async fn dynamic_cache_policy_prevents_storing_errors() {
    let app = Router::new()
        .route(
            "/json-error",
            get(|| async {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    [(CACHE_CONTROL, "public, max-age=3600")],
                    axum::Json("backend unavailable"),
                )
            }),
        )
        .route("/not-found", get(|| async { StatusCode::NOT_FOUND }))
        .layer(axum::middleware::from_fn(cache_control));
    for (path, status, cache) in [
        ("/json-error", StatusCode::INTERNAL_SERVER_ERROR, "no-store"),
        ("/not-found", StatusCode::NOT_FOUND, "no-store"),
    ] {
        let result = unauthenticated_request(&app, Method::GET, path, None).await;
        assert_eq!(result.status(), status);
        assert_eq!(result.headers()[CACHE_CONTROL], cache);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_party_assets_require_revalidation_but_other_assets_stay_fresh() {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let app = crate::router(state(db, Some("test-password")).await);

    for (path, cache) in [
        (ROUTE_STATUS_JS, "no-cache"),
        (ROUTE_STYLE_CSS, "no-cache"),
        (ROUTE_PICO_CSS, "public, max-age=3600"),
        (ROUTE_ALPINEAJAX_JS, "public, max-age=3600"),
        (ROUTE_ALPINEJS_JS, "public, max-age=3600"),
        (ROUTE_LOGO_SVG, "public, max-age=3600"),
    ] {
        let result = unauthenticated_request(&app, Method::GET, path, None).await;
        assert_eq!(result.status(), StatusCode::OK, "{path}");
        let values = result.headers().get_all(CACHE_CONTROL);
        assert_eq!(values.iter().collect::<Vec<_>>(), [cache], "{path}");
    }
}

/// Isolates the login transport from consensus initialization.
struct UnusedBaseApi;

#[async_trait]
impl IBaseUiApi for UnusedBaseApi {
    async fn open(
        &self,
        _root_secret: Option<DeriveableSecret>,
    ) -> WhateverResult<Option<NodeUiApi>> {
        unreachable!("login does not open consensus")
    }

    async fn join(
        &self,
        _invite: Invite,
        _root_secret: DeriveableSecret,
    ) -> WhateverResult<NodeUiApi> {
        unreachable!("login does not join consensus")
    }

    async fn init(
        &self,
        _root_secret: DeriveableSecret,
        _extra_peers: Vec<PeerPubkey>,
    ) -> WhateverResult<NodeUiApi> {
        unreachable!("login does not initialize consensus")
    }

    fn is_database_ephemeral(&self) -> bool {
        true
    }
}

async fn router() -> Router {
    router_with_state(
        state(
            Arc::new(Database::new_in_memory().await.unwrap()),
            Some("test-password"),
        )
        .await,
    )
}

async fn state(db: Arc<Database>, forced_password: Option<&str>) -> Arc<UiState> {
    let state = UiState::new(
        db,
        BTreeMap::new(),
        Arc::new(UnusedBaseApi),
        None,
        None,
        forced_password,
        None,
    )
    .await
    .unwrap();
    Arc::new(state)
}

fn router_with_state(state: Arc<UiState>) -> Router {
    Router::new()
        .route(ROUTE_LOGIN, get(login::get).post(login::post))
        .route(
            ROUTE_MODULE_META_KEY_REDIRECT,
            get(module::meta::get_meta_key_redirect),
        )
        .fallback(|| async { StatusCode::NO_CONTENT })
        .layer(axum::middleware::from_fn(require_auth))
        .layer(SessionManagerLayer::new(MemoryStore::default()))
        .with_state(state)
}

/// Submit credentials without any previously authenticated session.
async fn fresh_login(router: &Router, password: &str, temporary: Option<&str>) -> Response {
    login_with_destination(router, password, temporary, None).await
}

async fn login_with_destination(
    router: &Router,
    password: &str,
    temporary: Option<&str>,
    destination: Option<&str>,
) -> Response {
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    form.append_pair("password", password);
    if let Some(temporary) = temporary {
        form.append_pair("temporary", temporary);
    }
    if let Some(destination) = destination {
        form.append_pair("redirect", destination);
    }
    router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(ROUTE_LOGIN)
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(form.finish()))
                .unwrap(),
        )
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unsafe_login_destinations_fail_before_authentication_or_enrollment() {
    for temporary in [false, true] {
        let db = Arc::new(Database::new_in_memory().await.unwrap());
        let state = state(
            Arc::clone(&db),
            if temporary {
                None
            } else {
                Some("test-password")
            },
        )
        .await;
        *state.ui_pass_hash.write().unwrap() = UiState::pass_hash("test-password");
        let before = state.ui_pass_hash();
        let router = router_with_state(Arc::clone(&state));
        for destination in [
            "",
            "https://attacker.example/",
            "http://localhost/ui",
            "//attacker.example/",
            "///attacker.example/",
            "/\\attacker.example/",
            "\\\\attacker.example/",
            "ui",
            "?next=/ui",
            " /ui",
            "\t/ui",
            "\r\n/ui",
            "/ui\tpath",
            "/ui\npath",
            "/ui\rpath",
            "/ui\0path",
            "/ui\u{7f}path",
            "/ui\u{85}path",
            "/ui?next=\\host",
        ] {
            let query = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("redirect", destination)
                .finish();
            let response = unauthenticated_request(
                &router,
                Method::GET,
                &format!("{ROUTE_LOGIN}?{query}"),
                None,
            )
            .await;
            assert_eq!(
                response.status(),
                StatusCode::BAD_REQUEST,
                "{destination:?}"
            );
            assert!(!response.headers().contains_key(LOCATION));
            assert!(!response.headers().contains_key(SET_COOKIE));
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            assert!(!String::from_utf8_lossy(&body).contains("<form"));

            let response = login_with_destination(
                &router,
                if temporary {
                    "new-password"
                } else {
                    "test-password"
                },
                temporary.then_some("test-password"),
                Some(destination),
            )
            .await;
            assert_eq!(
                response.status(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{destination:?}"
            );
            assert!(!response.headers().contains_key(LOCATION));
            assert!(!response.headers().contains_key(SET_COOKIE));
            assert!(state.ui_pass_hash() == before);
            assert_eq!(state.is_ui_password_temporary(), temporary);
            assert!(UiState::load_ui_pass_hash(&db).await.is_none());
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicit_local_destinations_round_trip_without_normalization() {
    let router = router().await;
    for destination in [
        "/",
        "/ui",
        "/outside-ui",
        "/ui?",
        "/ui?key=1&key=2&next=https%3A%2F%2Fexample.org",
        "/%2f%5C/%252f?next=https://example.org&escaped=%0a%00",
        "/ui/../other?raw=<>&quote=\"'",
    ] {
        let location = format!(
            "{ROUTE_LOGIN}?redirect={}",
            urlencoding::encode(destination)
        );
        let response = axum::response::Redirect::to(&location).into_response();
        login_round_trip(&router, response, destination).await;
    }
    let page = unauthenticated_request(&router, Method::GET, ROUTE_LOGIN, None).await;
    assert_eq!(page.status(), StatusCode::OK);
    let body = to_bytes(page.into_body(), usize::MAX).await.unwrap();
    assert!(!String::from_utf8_lossy(&body).contains("name=\"redirect\""));
    let response = fresh_login(&router, "test-password", None).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[LOCATION], crate::ROUTE_UI);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unsafe_internal_destinations_fail_instead_of_becoming_login_links() {
    let router = router().await;
    for (method, uri, referer) in [
        (Method::GET, "//attacker.example/path", None),
        (
            Method::GET,
            "https://localhost//attacker.example/path",
            None,
        ),
        (
            Method::POST,
            "/ui/action",
            Some("https://localhost//attacker.example/path?discarded=yes"),
        ),
    ] {
        let response = unauthenticated_request(&router, method, uri, referer).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert!(!response.headers().contains_key(LOCATION));
        assert!(!response.headers().contains_key(SET_COOKIE));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn enrollment_and_reload_ignore_edge_whitespace() {
    for (password, normalized) in [
        (" \tsecret\r\n", "secret"),
        ("\u{2003}secret\u{00a0}", "secret"),
        ("normal", "normal"),
        (" two words ", "two words"),
        (" \u{2003}\t", ""),
    ] {
        let db = Arc::new(Database::new_in_memory().await.unwrap());
        let state = state(Arc::clone(&db), None).await;
        assert!(state.is_ui_password_temporary());
        *state.ui_pass_hash.write().unwrap() = UiState::pass_hash("Temporary1");
        let router = router_with_state(Arc::clone(&state));
        let response = fresh_login(&router, password, Some("incorrect")).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert!(!response.headers().contains_key(LOCATION));
        assert!(state.is_ui_password_temporary());
        assert!(UiState::load_ui_pass_hash(&db).await.is_none());
        let response = fresh_login(&router, password, Some("\u{2003} Temporary1 \t")).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[LOCATION], crate::ROUTE_UI);
        assert!(!state.is_ui_password_temporary());
        assert!(state.ui_pass_hash() == UiState::pass_hash(normalized));
        assert!(UiState::load_ui_pass_hash(&db).await.unwrap() == UiState::pass_hash(normalized));

        for router in [
            router,
            router_with_state(self::state(Arc::clone(&db), None).await),
        ] {
            for spelling in [
                password.to_owned(),
                normalized.to_owned(),
                format!("\u{00a0}\t{normalized}\u{2003}"),
            ] {
                let response = fresh_login(&router, &spelling, None).await;
                assert_eq!(response.status(), StatusCode::SEE_OTHER);
                assert_eq!(response.headers()[LOCATION], crate::ROUTE_UI);
            }
            assert_eq!(
                fresh_login(&router, "wrong-password", None).await.status(),
                StatusCode::BAD_REQUEST
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn forced_passwords_ignore_edge_whitespace_without_persisting() {
    for password in [" \tsecret\r\n", "\u{2003}secret\u{00a0}"] {
        let db = Arc::new(Database::new_in_memory().await.unwrap());
        let state = state(Arc::clone(&db), Some(password)).await;
        assert!(!state.is_ui_password_temporary());
        assert!(state.ui_pass_hash() == UiState::pass_hash("secret"));
        let router = router_with_state(state);
        for spelling in [password, "secret", "\u{00a0}secret\t"] {
            assert_eq!(
                fresh_login(&router, spelling, None).await.status(),
                StatusCode::SEE_OTHER
            );
        }
        assert!(UiState::load_ui_pass_hash(&db).await.is_none());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn password_change_uses_normalized_hash() {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let state = state(Arc::clone(&db), None).await;
    *state.ui_pass_hash.write().unwrap() = UiState::pass_hash("Temporary1");
    let response = fresh_login(
        &router_with_state(Arc::clone(&state)),
        "\u{2003} two words \t",
        Some("Temporary1"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert!(state.ui_pass_hash() == UiState::pass_hash("two words"));
    assert!(state.ui_pass_hash() != UiState::pass_hash("twowords"));
    assert!(UiState::pass_hash("two words") != UiState::pass_hash("two  words"));
    assert!(UiState::pass_hash(" \u{2003}\t") == UiState::pass_hash(""));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_requires_authentication_before_unlock_or_init() {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    // An unlayered fallback prevents a missing route from redirecting to login.
    let router = crate::router(state(db, Some("test-password")).await)
        .fallback(|| async { StatusCode::NOT_FOUND });

    let missing = unauthenticated_request(&router, Method::GET, "/ui/unknown", None).await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let response = unauthenticated_request(&router, Method::GET, "/ui/status", None).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert!(
        response.headers()[LOCATION]
            .to_str()
            .unwrap()
            .starts_with("/ui/login?")
    );
}

async fn unauthenticated_request(
    router: &Router,
    method: Method,
    uri: &str,
    referer: Option<&str>,
) -> Response {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(referer) = referer {
        request = request.header(REFERER, referer);
    }
    router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

/// Submit the destination actually rendered by the login page's hidden input.
async fn login_round_trip(router: &Router, response: Response, expected: &str) -> Response {
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let login_location = response.headers()[LOCATION].to_str().unwrap();
    let login_url = url::Url::parse(&format!("https://localhost{login_location}")).unwrap();
    let query: Vec<_> = login_url.query_pairs().collect();
    assert_eq!(query.len(), 1);
    assert_eq!(query[0].0, "redirect");
    assert_eq!(query[0].1, expected);

    let page = unauthenticated_request(router, Method::GET, login_location, None).await;
    assert_eq!(page.status(), StatusCode::OK);
    let html = String::from_utf8(
        to_bytes(page.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    let value = html
        .split_once("name=\"redirect\" value=\"")
        .unwrap()
        .1
        .split_once('"')
        .unwrap()
        .0;
    let destination = value
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    assert_eq!(destination, expected);

    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("password", "test-password")
        .append_pair("redirect", &destination)
        .finish();
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(ROUTE_LOGIN)
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[LOCATION], expected);
    response
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_required_key_survives_login_and_reaches_key_page() {
    let router = router().await;
    let uri = "/ui/module/0/meta_key_redirect?key=7";
    let response = unauthenticated_request(&router, Method::GET, uri, None).await;
    let response = login_round_trip(&router, response, uri).await;
    let cookie = response.headers()[SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let response = router
        .oneshot(
            Request::builder()
                .uri(uri)
                .header(COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[LOCATION], "/ui/module/0/meta_key/7");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_queries_round_trip_verbatim() {
    let router = router().await;
    for uri in [
        "/ui/explorer?key=7&value=a%26b%3Dc%3F%23%2F&literal=%2526&space=a+b&key=8",
        "/ui/explorer",
        "/ui/explorer?",
    ] {
        let response = unauthenticated_request(&router, Method::GET, uri, None).await;
        login_round_trip(&router, response, uri).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn absolute_form_get_keeps_only_path_and_query() {
    let router = router().await;
    let response = unauthenticated_request(
        &router,
        Method::GET,
        "https://example.org/ui/explorer?key=7",
        None,
    )
    .await;
    login_round_trip(&router, response, "/ui/explorer?key=7").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn non_get_keeps_path_only_referer_and_does_not_replay_request() {
    let router = router().await;
    for method in [Method::POST, Method::PUT, Method::DELETE, Method::HEAD] {
        let response = unauthenticated_request(
            &router,
            method.clone(),
            "/ui/action?key=7",
            Some("https://example.org/ui/explorer?private=value"),
        )
        .await;
        login_round_trip(&router, response, "/ui/explorer").await;

        for referer in [None, Some("not a URL")] {
            let response =
                unauthenticated_request(&router, method.clone(), "/ui/action?key=7", referer).await;
            assert_eq!(response.status(), StatusCode::SEE_OTHER);
            assert_eq!(response.headers()[LOCATION], ROUTE_LOGIN);
        }
    }
}
