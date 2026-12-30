use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use bfte_consensus_core::module::{ModuleId, ModuleKind};
use bfte_consensus_core::peer::PeerSeckey;
use bfte_db::Database;
use bfte_module::module::config::ModuleConfig;
use bfte_module::module::{DynModuleInit, DynModuleWithConfig, IModuleInit, ModuleInitArgs};
use bfte_module_meta::MetaModuleInit;
use bfte_node_shared_modules::SharedModules;
use tower::ServiceExt as _;

use super::api::{FormModule, UnusedBaseApi};
use super::setter::api::SetterApi;
use crate::{ArcUiState, UiState};

/// Keep the module registry alive while exercising the module routes.
pub(super) async fn meta_fixture() -> (ArcUiState, Arc<SetterApi>) {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let inits = BTreeMap::from([(
        bfte_module_meta::KIND,
        Arc::new(MetaModuleInit) as DynModuleInit,
    )]);
    let api = Arc::new(SetterApi {
        modules: SharedModules::new(),
        waits: Default::default(),
        round: tokio::sync::watch::channel((0.into(), false)).0,
        ack: tokio::sync::watch::channel(0.into()).0,
    });
    let module_id = ModuleId::new(7);
    let version = MetaModuleInit.max_supported_version();
    let module = MetaModuleInit
        .init(ModuleInitArgs::new(
            module_id,
            db.clone(),
            version,
            inits.clone(),
            PeerSeckey::generate().pubkey(),
        ))
        .await
        .unwrap();
    api.modules.write().await.insert(
        module_id,
        DynModuleWithConfig {
            config: ModuleConfig {
                kind: bfte_module_meta::KIND,
                version,
            },
            inner: module,
        },
    );
    let state = Arc::new(
        UiState::new(
            db,
            inits,
            Arc::new(UnusedBaseApi),
            Some(api.clone()),
            None,
            Some("fixture-only"),
            None,
        )
        .await
        .unwrap(),
    );
    (state, api)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn module_landing_pages_have_distinct_titles_and_keep_navigation() {
    let (state, api) = meta_fixture().await;
    api.modules.write().await.insert(
        ModuleId::new(8),
        DynModuleWithConfig {
            config: ModuleConfig {
                kind: ModuleKind::new(12345),
                version: MetaModuleInit.max_supported_version(),
            },
            inner: Arc::new(FormModule),
        },
    );
    let router = crate::routes::make_router().with_state(state);
    for (id, status, title, content) in [
        (7, StatusCode::OK, "7. Meta", "<h1>Meta Module</h1>"),
        (8, StatusCode::OK, "Module 8", "<h1>Module 8</h1>"),
        (
            9,
            StatusCode::NOT_FOUND,
            "Module 9",
            "Module instance does not exist",
        ),
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::get(format!("/ui/module/{id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), status);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/html; charset=utf-8"
        );
        let html = super::body(response).await;
        assert!(html.contains(&format!("<title>BFTE: {title}</title>")));
        assert!(html.contains(content));
        assert!(html.contains("href=\"/ui/module/7\">7. Meta</a>"));
    }
}
