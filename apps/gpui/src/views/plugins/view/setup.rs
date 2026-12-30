//! Setup opened from an app's text. It covers the text and returns to it when closed.
use super::management::secondary;
use super::page::{entry, tile};
use super::*;
use crate::{components::StatusTag, theme::FONT_WEIGHT_SEMIBOLD};

impl PluginPanel {
    /// Opens the form as soon as there is one to fill in.
    pub(super) fn follow_setup(
        &mut self,
        s: &Snapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || !matches!(self.page, Page::List) {
            return;
        }
        let ready = |id: &String| {
            s.plugins
                .get(id)
                .is_some_and(|p| p.enabled && !p.purge_pending)
        };
        let next = match (&self.setup, &self.guide_setup) {
            (Some(PluginSetup::Plugin(id)), _) => Some(id.clone()),
            (Some(PluginSetup::Providers), Some(commit)) if s.revision >= commit.revision => {
                let missing = s
                    .plugins
                    .get(&commit.id)
                    .is_some_and(|p| !p.needs_configuration.is_empty());
                let id = commit.id.clone();
                self.guide_setup = None;
                missing.then_some(id)
            }
            _ => None,
        };
        if let Some(id) = next.filter(ready) {
            self.edit(id, window, cx);
        }
    }

    pub(super) fn setup_list(&self, s: &Snapshot, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let ids: Vec<&String> = match &self.setup {
            Some(PluginSetup::Plugin(id)) => vec![id],
            _ => s
                .shelves
                .builtin
                .iter()
                .chain(&s.shelves.installed)
                .filter(|id| {
                    entry(s, id)
                        .package
                        .is_some_and(|p| p.manifest.provides_chat())
                })
                .collect(),
        };
        v_flex()
            .w_full()
            .gap_3()
            .when(self.setup == Some(PluginSetup::Providers), |v| {
                v.child(secondary(theme, tr(l, "provider_required")))
            })
            .child(
                v_flex()
                    .w_full()
                    .p(theme.space(4.))
                    .rounded(theme.radii.xl)
                    .bg(theme.palette.bg_fill_control)
                    .children(ids.into_iter().map(|id| self.setup_row(id, s, l, cx))),
            )
    }

    fn setup_row(&self, id: &str, s: &Snapshot, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let entry = entry(s, id);
        let name = entry.name(id, l).to_owned();
        let status = self
            .status(id, &entry, s, l, theme)
            .unwrap_or_else(|| entry.summary(l).to_owned().into_any_element());
        let default = entry
            .plugin
            .is_some_and(|p| p.settings.get("ai.default").is_some_and(|v| v == "true"));
        let target = id.to_owned();
        h_flex()
            .w_full()
            .min_h(theme.space(58.))
            .px(theme.space(12.))
            .py(theme.space(8.))
            .gap(theme.space(12.))
            .child(tile(&entry, false, !entry.enabled(), theme))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FONT_WEIGHT_SEMIBOLD).child(name.clone()))
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(theme.palette.text_secondary)
                            .child(status),
                    ),
            )
            .when(default, |row| {
                row.child(StatusTag::new(tr(l, "default_tag")))
            })
            .when(entry.enabled(), |row| {
                row.child(
                    ActionButton::icon_only(
                        SharedString::from(format!("plugin-settings-{id}")),
                        YeziIcon::Settings2,
                        format!("{} · {name}", tr(l, "settings")),
                    )
                    .disabled(self.busy)
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.edit(target.clone(), window, cx)
                        }),
                    ),
                )
            })
            .child(
                div()
                    .debug_selector({
                        let selector = format!("plugin-toggle-{id}");
                        move || selector
                    })
                    .children(self.switch(id, &entry, s, l, cx)),
            )
    }
}
