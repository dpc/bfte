use std::future::poll_fn;
use std::pin::Pin;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, HttpBody as _};
use axum::http::Request;
use axum::http::header::{ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_TYPE};
use axum::routing::get;
use tower::ServiceExt as _;

use super::*;
use crate::page::{export_head_assets, render_html_head, render_page_navbar, render_page_shell};

mod api;

async fn next_frame(body: &mut Body) -> String {
    let frame = tokio::time::timeout(
        Duration::from_secs(1),
        poll_fn(|cx| Pin::new(&mut *body).poll_frame(cx)),
    )
    .await
    .unwrap()
    .unwrap()
    .unwrap();
    String::from_utf8(frame.into_data().unwrap().to_vec()).unwrap()
}

#[tokio::test]
async fn stream_wakes_for_each_source_and_releases_subscriptions() {
    let api = Arc::new(api::StatusApi::new());
    let handler_api = api.clone();
    let router = Router::new()
        .route(
            ROUTE_STATUS,
            get(move || {
                let api = handler_api.clone();
                async move { status_response(api.as_ref(), Duration::from_secs(60)) }
            }),
        )
        .layer(axum::middleware::from_fn(crate::middleware::cache_control))
        .layer(crate::compression_layer());
    let response = router
        .oneshot(
            Request::builder()
                .uri(ROUTE_STATUS)
                .header(ACCEPT_ENCODING, "br")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
    assert_eq!(response.headers()[CONTENT_TYPE], "text/event-stream");
    assert!(!response.headers().contains_key(CONTENT_ENCODING));
    let mut body = response.into_body();
    assert!(
        next_frame(&mut body)
            .await
            .contains("Current Round: <span>10</span>")
    );
    assert!(
        tokio::time::timeout(
            Duration::from_millis(10),
            poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)),
        )
        .await
        .is_err(),
        "unchanged watches must not emit new snapshots"
    );
    api.round.send_replace((20.into(), true));
    assert!(
        next_frame(&mut body)
            .await
            .contains("Current Round: <span>20</span>")
    );
    api.vote.send_replace(19.into());
    assert!(
        next_frame(&mut body)
            .await
            .contains("Finality Vote: <span>19</span>")
    );
    api.consensus.send_replace(18.into());
    assert!(
        next_frame(&mut body)
            .await
            .contains("Finality Consensus: <span>18</span>")
    );
    api.ack.send_replace(17.into());
    assert!(
        next_frame(&mut body)
            .await
            .contains("Node App Ack: <span>17</span>")
    );
    drop(body);
    assert_eq!(api.round.receiver_count(), 0);
    assert_eq!(api.vote.receiver_count(), 0);
    assert_eq!(api.consensus.receiver_count(), 0);
    assert_eq!(api.ack.receiver_count(), 0);
}

#[tokio::test]
async fn source_shutdown_ends_stream() {
    let api = api::StatusApi::new();
    let mut body = status_response(&api, Duration::from_secs(60))
        .unwrap()
        .into_body();
    next_frame(&mut body).await;
    drop(api);
    assert!(
        poll_fn(|cx| Pin::new(&mut body).poll_frame(cx))
            .await
            .is_none()
    );
}

#[tokio::test]
async fn expired_lease_emits_renew_before_closing() {
    let api = api::StatusApi::new();
    let mut body = status_response(&api, Duration::ZERO).unwrap().into_body();
    assert!(next_frame(&mut body).await.starts_with("data: "));
    assert_eq!(
        next_frame(&mut body).await,
        "event: renew\ndata: lease expired\n\n"
    );
    assert!(
        poll_fn(|cx| Pin::new(&mut body).poll_frame(cx))
            .await
            .is_none()
    );
    assert_eq!(api.round.receiver_count(), 0);
}

#[test]
fn reads_latest_watch_values() {
    let api = api::StatusApi::new();
    let before = read_values(&api).unwrap().into_string();
    api.advance();
    let after = read_values(&api).unwrap().into_string();
    for (label, first, second) in [
        ("Current Round", 10, 20),
        ("Finality Vote", 9, 19),
        ("Finality Consensus", 8, 18),
        ("Node App Ack", 7, 17),
    ] {
        assert!(before.contains(&format!("{label}: <span>{first}</span>")));
        assert!(after.contains(&format!("{label}: <span>{second}</span>")));
    }
    let markup = render_status(read_values(&api).unwrap()).into_string();
    assert!(!markup.contains("data-text"));
    assert!(markup.contains("href=\"/ui\""));
}

/// Export actual watch snapshots, markup, navigation, and scripts for a
/// browser.
#[tokio::test]
#[ignore = "run by tests/status.py with a temporary fixture directory"]
async fn export_status_fixtures() {
    let output = std::path::PathBuf::from(std::env::var_os("BFTE_STATUS_FIXTURES").unwrap());
    let api = api::StatusApi::new();
    let page = render_page_shell(
        render_html_head("Overview"),
        render_page_navbar(NavbarSelector::General, []),
        render_status(read_values(&api).unwrap()),
    );
    std::fs::write(output.join("overview.html"), page.into_string()).unwrap();
    let mut body = status_response(&api, Duration::from_secs(60))
        .unwrap()
        .into_body();
    std::fs::write(output.join("first.sse"), next_frame(&mut body).await).unwrap();
    api.advance();
    std::fs::write(output.join("second.sse"), next_frame(&mut body).await).unwrap();
    let mut leased = status_response(&api, Duration::ZERO).unwrap().into_body();
    next_frame(&mut leased).await;
    std::fs::write(output.join("renew.sse"), next_frame(&mut leased).await).unwrap();
    export_head_assets(&output).await;
}
