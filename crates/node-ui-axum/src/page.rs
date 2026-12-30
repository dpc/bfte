#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;

use bfte_consensus_core::module::ModuleId;
use maud::{DOCTYPE, Markup, html};
#[cfg(test)]
pub(crate) use tests::export_head_assets;

use crate::assets::{
    ROUTE_ALPINEAJAX_JS, ROUTE_ALPINEJS_JS, ROUTE_LOGO_SVG, ROUTE_PICO_CSS, ROUTE_STATUS_JS,
    ROUTE_STYLE_CSS,
};
use crate::{ROUTE_EXPLORER, ROUTE_INVITE, ROUTE_UI, UiState};

impl UiState {
    pub async fn render_html_page(
        &self,
        active_navbar: Option<NavbarSelector>,
        title: &str,
        main_content: Markup,
    ) -> Markup {
        let navbar = match active_navbar {
            Some(active_navbar) => self.render_page_navbar(active_navbar).await,
            None => html! {},
        };
        render_page_shell(render_html_head(title), navbar, main_content)
    }

    async fn render_page_navbar(&self, active_nabvar: NavbarSelector) -> Markup {
        let mut modules = Vec::new();
        for (module_id, kind) in self
            .node_expect()
            .modules
            .get_modules_ids_with_kinds()
            .await
        {
            let name = self
                .modules_inits
                .get(&kind)
                .expect("Missing module init for the module?!")
                .display_name();
            modules.push((module_id, name));
        }
        render_page_navbar(active_nabvar, modules)
    }
}

/// Render the document head and bundled asset references.
pub(crate) fn render_html_head(page_title: &str) -> Markup {
    html! {
        head {
            meta charset="utf-8";
            meta name="viewport" content="width=device-width, initial-scale=1";
            meta name="color-scheme" content="light dark";
            title { (format!("BFTE: {page_title}")) }
            link rel="stylesheet" type="text/css" href=(ROUTE_PICO_CSS);
            link rel="stylesheet" type="text/css" href=(ROUTE_STYLE_CSS);
            link rel="icon" type="image/svg+xml" href=(ROUTE_LOGO_SVG);
            script defer src=(ROUTE_ALPINEAJAX_JS) {}
            script defer src=(ROUTE_STATUS_JS) {}
            script defer src=(ROUTE_ALPINEJS_JS) {}
        }
    }
}

/// Render the shared production shell independently of node/module discovery.
pub(crate) fn render_page_shell(head: Markup, navbar: Markup, main_content: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" {
            (head)
            body {
                header { (navbar) }
                main ."container" {
                    div ."main-content" { (main_content) }
                }
            }
        }
    }
}

/// Render navigation separately from module discovery so fixtures use the real
/// markup.
pub(crate) fn render_page_navbar<'a>(
    active_nabvar: NavbarSelector,
    modules: impl IntoIterator<Item = (ModuleId, &'a str)>,
) -> Markup {
    html! {
        aside {
            nav {
                h1 {
                    a
                        href="https://app.radicle.xyz/nodes/radicle.dpc.pw/rad:zii8qFzZhN3vigh8BuxGCuEEp6z4"
                        target="_blank"
                    { "BFTE" }
                }
                div {
                    details
                        id="bfte-nav-general"
                        open
                        x-data="{}"
                        x-init=(RESTORE_NAV_GROUP)
                        "x-on:pageshow.window"=(format!("$event.persisted && {RESTORE_NAV_GROUP}"))
                        x-on:toggle=(SAVE_NAV_GROUP)
                    {
                        summary
                            aria-current=[active_nabvar.is_consensus().then_some("true")]
                        {
                            "Consensus"
                        }
                        ul {
                            li {
                                a ."secondary"
                                    href=(ROUTE_UI)
                                    aria-current=[active_nabvar.is_general().then_some("page")]
                                {
                                    "Overview"
                                }
                            }
                            li {
                                a ."secondary"
                                    href=(ROUTE_INVITE)
                                    aria-current=[active_nabvar.is_invite().then_some("page")]
                                { "Invite Code" }
                            }
                            li {
                                a ."secondary"
                                    href=(ROUTE_EXPLORER)
                                    aria-current=[active_nabvar.is_explorer().then_some("page")]
                                { "Explorer" }
                            }
                        }
                    }

                    details
                        id="bfte-nav-modules"
                        x-data="{}"
                        x-init=(RESTORE_NAV_GROUP)
                        "x-on:pageshow.window"=(format!("$event.persisted && {RESTORE_NAV_GROUP}"))
                        x-on:toggle=(SAVE_NAV_GROUP)
                    {
                        summary
                            aria-current=[active_nabvar.is_module().then_some("true")]
                        {
                            "Modules"
                        }
                        ul {
                            @for (module_id, name) in modules {
                                li {
                                    a ."secondary"
                                    aria-current=[active_nabvar.is_module_id(module_id).then_some("true")]
                                    href=(format!("/ui/module/{module_id}")) { (format!("{module_id}. {name}")) }
                                }
                            }
                        }
                    }
                }
            }
        }

    }
}

// Only explicit boolean preferences override the native defaults. Storage can
// be denied by the browser; in that case details/summary still work normally.
const RESTORE_NAV_GROUP: &str = "(() => {
    try {
        const saved = localStorage.getItem($el.id);
        if (saved === 'true' || saved === 'false') $el.open = saved === 'true';
    } catch (_) {}
})()";
const SAVE_NAV_GROUP: &str = "(() => {
    try { localStorage.setItem($el.id, String($el.open)); } catch (_) {}
})()";

#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) enum NavbarSelector {
    General,
    Invite,
    Explorer,
    Module(ModuleId),
}

impl NavbarSelector {
    fn is_consensus(self) -> bool {
        matches!(
            self,
            NavbarSelector::General | NavbarSelector::Invite | NavbarSelector::Explorer
        )
    }
    fn is_general(self) -> bool {
        matches!(self, NavbarSelector::General)
    }
    fn is_invite(self) -> bool {
        matches!(self, NavbarSelector::Invite)
    }
    fn is_explorer(self) -> bool {
        matches!(self, NavbarSelector::Explorer)
    }
    fn is_module(self) -> bool {
        matches!(self, NavbarSelector::Module(_))
    }
    fn is_module_id(self, module_id: ModuleId) -> bool {
        self == NavbarSelector::Module(module_id)
    }
}
