use super::*;

#[test]
fn navbar_preferences() {
    let navbar =
        render_page_navbar(NavbarSelector::General, [(ModuleId::new(7), "Metadata")]).into_string();
    assert!(navbar.contains("id=\"bfte-nav-general\" open"));
    assert!(navbar.contains("id=\"bfte-nav-modules\" x-data"));
    assert!(navbar.contains("href=\"/ui/module/7\""));
    assert_eq!(navbar.matches("x-init=").count(), 2);
    assert_eq!(navbar.matches("x-on:toggle=").count(), 2);
    assert!(!navbar.contains("data-signals"));
    assert!(!navbar.contains("data-on-click"));
    assert!(!navbar.contains("data-discover"));
}

/// Export production markup and bundled scripts for the offline browser test.
#[test]
#[ignore = "run by tests/sidebar.py with a temporary fixture directory"]
fn export_sidebar_fixtures() {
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
        let page = html! {
            (DOCTYPE)
            html lang="en" {
                head {
                    script defer src=(ROUTE_ALPINEAJAX_JS) {}
                    script defer src=(ROUTE_ALPINEJS_JS) {}
                }
                body { (render_page_navbar(active, modules)) }
            }
        };
        std::fs::write(output.join(filename), page.into_string()).unwrap();
    }
    for (route, source) in [
        (
            ROUTE_ALPINEAJAX_JS,
            include_str!("../assets/alpine/alpine-ajax-0.12.2.js"),
        ),
        (
            ROUTE_ALPINEJS_JS,
            include_str!("../assets/alpine/alpinejs-3.18.8.js"),
        ),
    ] {
        let path = output.join(route.trim_start_matches('/'));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source).unwrap();
    }
}
