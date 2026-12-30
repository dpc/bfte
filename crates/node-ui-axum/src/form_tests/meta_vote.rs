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

fn encode_vote(value: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("value", value)
        .finish()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn malformed_meta_vote_keeps_pending_value_and_allows_editing() {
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
    meta.propose_key_value(3, b"previous".as_slice().into())
        .await
        .unwrap();
    let router = crate::routes::make_router()
        .layer(axum::middleware::from_fn(
            crate::middleware::hypermedia_errors,
        ))
        .with_state(state);

    for (value, escaped) in [("0x1", "0x1"), ("0X\"><&'", "0X&quot;&gt;&lt;&amp;'")] {
        let response = router
            .clone()
            .oneshot(vote_request(encode_vote(value)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/html; charset=utf-8"
        );
        let html = super::body(response).await;
        assert!(html.contains("<h1>Meta Key 3 Voting</h1>"));
        assert!(html.contains("method=\"post\" action=\"/ui/module/7/meta_key/3/vote\""));
        assert!(html.contains(&format!(
            "type=\"text\" name=\"value\" id=\"value\" value=\"{escaped}\""
        )));
        assert!(html.contains("type=\"submit\" value=\"Submit Vote\""));
        assert!(html.contains("role=\"alert\">After 0x or 0X, enter pairs of hex digits"));
        assert!(html.contains("Your previous pending value has not changed"));
        assert!(!html.contains("Submit a smaller value"));
        assert_eq!(meta.get_pending_proposals().await[&3].as_ref(), b"previous");
    }

    let response = router
        .oneshot(vote_request(encode_vote("0x01")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        response.headers()[header::LOCATION],
        "/ui/module/7/meta_key/3"
    );
    assert_eq!(meta.get_pending_proposals().await[&3].as_ref(), b"\x01");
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
    let body = encode_vote(&text);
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
