use std::path::Path;

use axum::Router;
use axum::body::{Body, Bytes, to_bytes};
use axum::http::header::CONTENT_TYPE;
use axum::http::{Request, StatusCode};
use tower::ServiceExt as _;

use super::*;
use crate::assets::WithStaticRoutesExt;

const HEAD_ASSETS: [(&str, &str, &str); 6] = [
    ("href", ROUTE_PICO_CSS, "text/css"),
    ("href", ROUTE_STYLE_CSS, "text/css"),
    ("href", ROUTE_LOGO_SVG, "image/svg+xml"),
    ("src", ROUTE_ALPINEAJAX_JS, "application/javascript"),
    ("src", ROUTE_STATUS_JS, "application/javascript"),
    ("src", ROUTE_ALPINEJS_JS, "application/javascript"),
];

#[tokio::test]
async fn production_head_assets() {
    let head = render_html_head("Fixtures").into_string();
    let router = Router::new().with_static_routes();
    for (attr, route, content_type) in HEAD_ASSETS {
        assert!(head.contains(&format!(r#"{attr}="{route}""#)), "{route}");
        get_head_asset(&router, route, content_type).await;
    }

    let script_position = |route| {
        head.find(&format!(r#"<script defer src="{route}""#))
            .unwrap()
    };
    let alpine = script_position(ROUTE_ALPINEJS_JS);
    assert!(script_position(ROUTE_ALPINEAJAX_JS) < alpine);
    assert!(script_position(ROUTE_STATUS_JS) < alpine);
}

async fn get_head_asset(router: &Router, route: &str, content_type: &str) -> Bytes {
    let response = router
        .clone()
        .oneshot(Request::builder().uri(route).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{route}");
    assert_eq!(response.headers()[CONTENT_TYPE], content_type, "{route}");
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    assert!(!bytes.is_empty(), "{route}");
    bytes
}

/// Export the assets served by the production router at their original paths.
pub(crate) async fn export_head_assets(output: &Path) {
    let router = Router::new().with_static_routes();
    for (_, route, content_type) in HEAD_ASSETS {
        let bytes = get_head_asset(&router, route, content_type).await;
        let path = output.join(route.trim_start_matches('/'));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

#[test]
fn navbar_current_page_and_group() {
    for (active, current_page, consensus_current, modules_current) in [
        (NavbarSelector::General, Some(ROUTE_UI), true, false),
        (NavbarSelector::Invite, Some(ROUTE_INVITE), true, false),
        (NavbarSelector::Explorer, Some(ROUTE_EXPLORER), true, false),
        (NavbarSelector::Module(ModuleId::new(7)), None, false, true),
    ] {
        let navbar = render_page_navbar(
            active,
            [
                (ModuleId::new(7), "Metadata"),
                (ModuleId::new(9), "Accounting"),
            ],
        )
        .into_string();
        for route in [ROUTE_UI, ROUTE_INVITE, ROUTE_EXPLORER] {
            assert_current_attribute(
                opening_tag_containing(&navbar, &format!("href=\"{route}\"")),
                (current_page == Some(route)).then_some("page"),
            );
        }
        for (group, current) in [
            ("bfte-nav-general", consensus_current),
            ("bfte-nav-modules", modules_current),
        ] {
            let group_markup = navbar
                .split_once(&format!("id=\"{group}\""))
                .unwrap()
                .1
                .split_once("</details>")
                .unwrap()
                .0;
            assert_current_attribute(
                opening_tag_containing(group_markup, "<summary"),
                current.then_some("true"),
            );
        }
        for (module_id, current) in [(7, modules_current), (9, false)] {
            assert_current_attribute(
                opening_tag_containing(&navbar, &format!("href=\"/ui/module/{module_id}\"")),
                current.then_some("true"),
            );
        }
    }
}

fn opening_tag_containing<'a>(markup: &'a str, marker: &str) -> &'a str {
    let marker_pos = markup.find(marker).unwrap();
    let start = markup[..=marker_pos].rfind('<').unwrap();
    let end = marker_pos + markup[marker_pos..].find('>').unwrap() + 1;
    &markup[start..end]
}

fn assert_current_attribute(tag: &str, expected: Option<&str>) {
    match expected {
        Some(value) => assert!(tag.contains(&format!("aria-current=\"{value}\"")), "{tag}"),
        None => assert!(!tag.contains("aria-current="), "{tag}"),
    }
}

#[test]
fn navbar_preferences() {
    let navbar =
        render_page_navbar(NavbarSelector::General, [(ModuleId::new(7), "Metadata")]).into_string();
    assert!(navbar.contains("id=\"bfte-nav-general\" open"));
    assert!(navbar.contains("id=\"bfte-nav-modules\" x-data"));
    assert!(navbar.contains("href=\"/ui/module/7\""));
    assert_eq!(navbar.matches("x-init=").count(), 2);
    assert_eq!(navbar.matches("x-on:pageshow.window=").count(), 2);
    assert_eq!(navbar.matches("x-on:toggle=").count(), 2);
    assert!(!navbar.contains("data-signals"));
    assert!(!navbar.contains("data-on-click"));
    assert!(!navbar.contains("data-discover"));
}

/// Export production markup and bundled scripts for the offline browser test.
#[tokio::test]
#[ignore = "run by tests/sidebar.py with a temporary fixture directory"]
async fn export_sidebar_fixtures() {
    let output = std::path::PathBuf::from(std::env::var_os("BFTE_SIDEBAR_FIXTURES").unwrap());
    for (filename, active, modules) in [
        ("overview.html", NavbarSelector::General, vec![]),
        (
            "module.html",
            NavbarSelector::Module(ModuleId::new(7)),
            vec![
                (ModuleId::new(7), "Metadata"),
                (ModuleId::new(9), "Accounting"),
            ],
        ),
    ] {
        let page = render_page_shell(
            render_html_head("Sidebar"),
            render_page_navbar(active, modules),
            html! {},
        );
        std::fs::write(output.join(filename), page.into_string()).unwrap();
    }
    export_head_assets(&output).await;
}
