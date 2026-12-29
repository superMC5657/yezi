//! Read-only local detail. No ordinary detail refresh or view tracking.
use super::*;

pub struct CatalogDetail {
    parent: gpui::WeakEntity<PluginDialog>,
    request: String,
    store: Entity<AppStore>,
    focus: FocusHandle,
}

impl Focusable for CatalogDetail {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CatalogDetail {
    pub(crate) fn new(
        parent: gpui::WeakEntity<PluginDialog>,
        request: String,
        store: Entity<AppStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            parent,
            request,
            store,
            focus: cx.focus_handle(),
        }
    }
    pub(crate) fn back(&mut self, cx: &mut Context<Self>) {
        if let Some(parent) = self.parent.upgrade() {
            if parent.read(cx).request.as_ref() == Some(&self.request)
                && parent.read(cx).child().is_some()
            {
                parent.update(cx, |dialog, cx| dialog.inspect(None, cx));
                return;
            }
        }
        self.store.update(cx,|s,cx|{
            if matches!(s.navigation.top_modal(),Some(OpenModal::CatalogDetail{request,..}) if request==&self.request){
                s.close_top_modal(cx);
            }
        });
    }
}

impl Render for CatalogDetail {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let l = Locale::current(cx);
        let shell = ModalShell::new("catalog-detail")
            .size(ModalSize::Md)
            .focus_handle(self.focus.clone())
            .on_close(cx.listener(|d, _, _, cx| d.back(cx)));
        let parent = self.parent.upgrade();
        let Some(item) = parent.as_ref().and_then(|p| p.read(cx).child()) else {
            return shell.title(t(l, "plugins.catalog_expired"));
        };
        let unknown = t(l, "plugins.no_data");
        let description = if l == Locale::EnUs {
            item.description_en.as_ref().unwrap_or(&item.description)
        } else {
            &item.description
        };
        let mut facts = v_flex()
            .gap_2()
            .min_w_0()
            .p_3()
            .rounded(theme.radii.lg)
            .bg(theme.palette.bg_fill_control);
        let platforms = item.platforms.as_ref().map(|p| p.join(", "));
        for (index, (label, text)) in [
            ("plugins.license", item.license.as_deref()),
            ("plugins.latest_version", item.latest_version.as_deref()),
            ("plugins.platforms", platforms.as_deref()),
            ("plugins.catalog_release", Some(item.release_repo.as_str())),
        ]
        .into_iter()
        .enumerate()
        {
            facts = facts.child(
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(theme.palette.text_secondary)
                            .child(t(l, label)),
                    )
                    .child(div().flex_1().min_w_0().child(selectable_text(
                        ("catalog-fact", index),
                        text.unwrap_or(unknown),
                    ))),
            );
        }
        shell
            .title(item.name.clone())
            .subtitle(item.id.clone())
            .body(
                v_flex()
                    .gap_3()
                    .text_size(theme.typography.md)
                    .child(selectable_text("public-description", description))
                    .child(facts)
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(theme.palette.text_secondary)
                            .child(t(l, "plugins.catalog_local")),
                    ),
            )
            .footer(
                h_flex().w_full().justify_end().child(
                    ActionButton::new("catalog-return", t(l, "plugins.catalog_return"))
                        .primary()
                        .in_dialog()
                        .on_click(cx.listener(|d, _, _, cx| d.back(cx))),
                ),
            )
    }
}
