use super::*;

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
