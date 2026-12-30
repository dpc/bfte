#![allow(dead_code)]

use axum::Router;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

// Asset route constants
// pub const BOOTSTRAP_CSS_ROUTE: &str = "/assets/bootstrap.min.css";
pub const ROUTE_STATUS_JS: &str = "/assets/consensus-status.js";
pub const ROUTE_ALPINEJS_JS: &str = "/assets/alpine/alpinejs-3.17.6.js";
pub const ROUTE_ALPINEAJAX_JS: &str = "/assets/alpine/alpine-ajax-0.12.7.js";
pub const ROUTE_PICO_CSS: &str = "/assets/pico@2.indigo.min.css";
pub const ROUTE_STYLE_CSS: &str = "/assets/style.css";
pub const ROUTE_LOGO_SVG: &str = "/assets/logo.svg";

const CACHE_FOR_ONE_HOUR: &str = "public, max-age=3600";
// Keep the first-party assets in sync with the HTML across binary upgrades.
const REVALIDATE: &str = "no-cache";

fn get_static_asset(
    content_type: &'static str,
    body: &'static [u8],
    cache_control: &'static str,
) -> Response {
    (
        [(CONTENT_TYPE, content_type)],
        [(CACHE_CONTROL, cache_control)],
        body,
    )
        .into_response()
}

fn get_static_css(body: &'static str, cache_control: &'static str) -> Response {
    get_static_asset("text/css", body.as_bytes(), cache_control)
}

pub(crate) fn get_static_png(body: &'static [u8]) -> Response {
    get_static_asset("image/png", body, CACHE_FOR_ONE_HOUR)
}

fn get_static_js(body: &'static str, cache_control: &'static str) -> Response {
    get_static_asset("application/javascript", body.as_bytes(), cache_control)
}

pub(crate) fn get_static_json(body: &'static str) -> Response {
    get_static_asset("application/json", body.as_bytes(), CACHE_FOR_ONE_HOUR)
}
pub(crate) fn get_static_svg(body: &'static [u8]) -> Response {
    get_static_asset("image/svg+xml", body, CACHE_FOR_ONE_HOUR)
}

pub(crate) trait WithStaticRoutesExt {
    fn with_static_routes(self) -> Self;
}

impl<S> WithStaticRoutesExt for Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    fn with_static_routes(self) -> Self {
        self.route(
            ROUTE_STATUS_JS,
            get(|| async move {
                get_static_js(include_str!("../assets/consensus-status.js"), REVALIDATE)
            }),
        )
        .route(
            ROUTE_ALPINEJS_JS,
            get(|| async move {
                get_static_js(
                    include_str!("../assets/alpine/alpinejs-3.17.6.js"),
                    CACHE_FOR_ONE_HOUR,
                )
            }),
        )
        .route(
            ROUTE_ALPINEAJAX_JS,
            get(|| async move {
                get_static_js(
                    include_str!("../assets/alpine/alpine-ajax-0.12.7.js"),
                    CACHE_FOR_ONE_HOUR,
                )
            }),
        )
        .route(
            ROUTE_STYLE_CSS,
            get(|| async move { get_static_css(include_str!("../assets/style.css"), REVALIDATE) }),
        )
        .route(
            ROUTE_PICO_CSS,
            get(|| async move {
                get_static_css(
                    include_str!("../assets/pico@2.indigo.min.css"),
                    CACHE_FOR_ONE_HOUR,
                )
            }),
        )
        .route(
            ROUTE_LOGO_SVG,
            get(|| async move { get_static_svg(include_bytes!("../assets/logo.svg")) }),
        )
    }
}
