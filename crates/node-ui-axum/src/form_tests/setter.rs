//! Real handler responses with isolated modules, synthetic secrets and tracing.

pub(super) mod api;
mod module;

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use bfte_consensus_core::module::ModuleId;
use bfte_db::Database;
use bfte_module::module::DynModuleWithConfig;
use bfte_module::module::config::ModuleConfig;
use bfte_node_shared_modules::SharedModules;
use tower::ServiceExt as _;
use tracing::instrument::WithSubscriber as _;

use crate::UiState;

/// Share captured tracing bytes with a per-future subscriber.
#[derive(Clone)]
struct LogBuffer(Arc<Mutex<Vec<u8>>>);

impl Write for LogBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(super) async fn fixtures() -> BTreeMap<String, String> {
    let api = Arc::new(api::SetterApi {
        modules: SharedModules::new(),
        waits: Default::default(),
        round: tokio::sync::watch::channel((0.into(), false)).0,
        ack: tokio::sync::watch::channel(0.into()).0,
    });
    let module = Arc::new(module::SetterModule::default());
    api.modules.write().await.insert(
        ModuleId::new(7),
        DynModuleWithConfig {
            config: ModuleConfig {
                kind: bfte_module_meta::KIND,
                version: bfte_consensus_core::ver::ConsensusVersion::new(0, 0),
            },
            inner: module.clone(),
        },
    );
    let state = Arc::new(
        UiState::new(
            Arc::new(Database::new_in_memory().await.unwrap()),
            BTreeMap::new(),
            Arc::new(super::api::UnusedBaseApi),
            Some(api.clone()),
            None,
            Some("fixture-only"),
            None,
        )
        .await
        .unwrap(),
    );
    let router = crate::routes::make_router().with_state(state);
    let logs = LogBuffer(Arc::default());
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    let dispatch = tracing::Dispatch::new(subscriber);
    let mut pages = BTreeMap::new();
    for (id, name, value, filename) in [
        (7, "refresh_rate_millis", "999", "setter-rate.html"),
        (7, "NAME_SENTINEL", "VALUE_SENTINEL", "setter-unknown.html"),
        (7, "password", "SENSITIVE_SENTINEL", "setter-sensitive.html"),
        (7, "success", "accepted", ""),
        (8, "missing", "unused", ""),
    ] {
        logs.0.lock().unwrap().clear();
        let encoded = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("name", name)
            .append_pair("value", value)
            .finish();
        let start = Instant::now();
        let response = router
            .clone()
            .oneshot(
                Request::post(format!("/ui/module/{id}/set_ui_value"))
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from(encoded))
                    .unwrap(),
            )
            .with_subscriber(dispatch.clone())
            .await
            .unwrap();
        let calls = std::mem::take(&mut *module.calls.lock().unwrap());
        if id == 7 {
            assert_eq!(calls, [(name.to_owned(), value.to_owned())]);
        } else {
            assert!(calls.is_empty());
        }
        if filename.is_empty() {
            assert_eq!(response.status(), StatusCode::SEE_OTHER);
            assert_eq!(
                response.headers()[header::LOCATION],
                format!("/ui/module/{id}")
            );
            assert_eq!(api.waits.load(Ordering::SeqCst), 1);
            if name == "success" {
                assert!(Duration::from_millis(400) <= start.elapsed());
            }
        } else {
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            assert!(!response.headers().contains_key(header::LOCATION));
            assert_eq!(api.waits.load(Ordering::SeqCst), 0);
            let headers = format!("{:?}", response.headers());
            let html = super::body(response).await;
            let log = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
            for sentinel in [
                "NAME_SENTINEL",
                "VALUE_SENTINEL",
                "ERROR_SENTINEL",
                "SOURCE_SENTINEL",
                "SENSITIVE_SENTINEL",
                "refresh_rate_millis",
                "999",
                "password",
            ] {
                for output in [&html, &headers, &log] {
                    assert!(!output.contains(sentinel), "leaked {sentinel}");
                }
            }
            assert!(log.contains("Could not apply configuration change"));
            assert!(log.contains("module_id=7"));
            assert!(html.starts_with("<p id=\"error-response\">"));
            assert!(html.contains("Check the selected field and its requirements, then retry."));
            assert!(html.contains("<a href=\"/ui/module/7\">Return to module</a>"));
            pages.insert(filename.to_owned(), html);
        }
    }
    for (id, name, args, error) in [
        (
            7,
            "RPC_NAME_SENTINEL",
            "not JSON RPC_ARGS_SENTINEL",
            Some((
                "rpc-invalid.html",
                "Enter valid JSON arguments, then retry.",
            )),
        ),
        (
            7,
            "RPC_NAME_SENTINEL",
            r#""RPC_ARGS_SENTINEL""#,
            Some(("rpc-failed.html", "Could not call this RPC.")),
        ),
        (7, "success", "", None),
        (8, "missing", "", None),
    ] {
        let previous_waits = api.waits.load(Ordering::SeqCst);
        let encoded = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("name", name)
            .append_pair("args", args)
            .finish();
        let response = router
            .clone()
            .oneshot(
                Request::post(format!("/ui/module/{id}/call_rpc"))
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from(encoded))
                    .unwrap(),
            )
            .with_subscriber(dispatch.clone())
            .await
            .unwrap();
        if let Some((filename, message)) = error {
            assert_eq!(api.waits.load(Ordering::SeqCst), previous_waits);
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            assert!(!response.headers().contains_key(header::LOCATION));
            let headers = format!("{:?}", response.headers());
            let html = super::body(response).await;
            let log = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
            for sentinel in [
                "RPC_NAME_SENTINEL",
                "RPC_ARGS_SENTINEL",
                "RPC_ERROR_SENTINEL",
                "RPC_SOURCE_SENTINEL",
            ] {
                for output in [&html, &headers, &log] {
                    assert!(!output.contains(sentinel), "leaked {sentinel}");
                }
            }
            assert!(html.starts_with("<p id=\"error-response\">"));
            assert!(html.contains(message));
            assert!(html.contains("<a href=\"/ui/module/7\">Return to module</a>"));
            pages.insert(filename.to_owned(), html);
        } else {
            assert_eq!(response.status(), StatusCode::SEE_OTHER);
            assert_eq!(
                response.headers()[header::LOCATION],
                format!("/ui/module/{id}")
            );
            assert_eq!(
                api.waits.load(Ordering::SeqCst),
                previous_waits + usize::from(id == 7)
            );
        }
    }
    pages
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn generic_form_failures_are_safe_and_success_still_waits() {
    assert_eq!(fixtures().await.len(), 5);
}
