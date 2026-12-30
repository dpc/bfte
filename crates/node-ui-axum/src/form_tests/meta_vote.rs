use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use bfte_consensus_core::module::ModuleId;
use bfte_consensus_core::proposal::PROPOSAL_PAYLOAD_BYTES_LIMIT;
use bfte_module_meta::MetaModule;
use tower::ServiceExt as _;

fn vote_request(body: String) -> Request<Body> {
    Request::post("/ui/module/7/meta_key/3/vote")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(body))
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn meta_vote_route_accepts_expanded_values_but_limits_request_size() {
    let (state, _) = super::module_page::meta_fixture().await;
    let module = state
        .node_expect()
        .modules
        .get_module(ModuleId::new(7))
        .await
        .unwrap();
    let meta = (module.inner.as_ref() as &dyn std::any::Any)
        .downcast_ref::<MetaModule>()
        .unwrap();
    let router = crate::routes::make_router().with_state(state);

    let text = "%".repeat(700_000);
    let body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("value", &text)
        .finish();
    assert!(body.len() > 2 * 1024 * 1024);
    let response = router.clone().oneshot(vote_request(body)).await.unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        response.headers()[header::LOCATION],
        "/ui/module/7/meta_key/3"
    );
    assert_eq!(
        meta.get_pending_proposals().await[&3].as_ref(),
        text.as_bytes()
    );

    let oversized = format!("value={}%25", "%25".repeat(PROPOSAL_PAYLOAD_BYTES_LIMIT));
    let response = router.oneshot(vote_request(oversized)).await.unwrap();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        meta.get_pending_proposals().await[&3].as_ref(),
        text.as_bytes()
    );
}
