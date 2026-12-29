use super::*;
use crate::components::{status_icon, CountLabel};
use crate::i18n::t_args;
use gpui_component::input::Input as SearchInput;
use management::secondary;

impl PluginDialog {
    pub(super) fn catalog_commands(
        &mut self,
        s: &Snapshot,
        l: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let mut body = v_flex().gap_2().w_full();
        let mut restore = false;
        for (id, plugin) in &s.plugins {
            if !plugin.enabled {
                continue;
            }
            let m = &plugin.package.manifest;
            for command in m
                .commands
                .iter()
                .filter(|c| matches!(c.input, Some(Input::Selection { .. })))
            {
                let chosen = self
                    .origin
                    .as_ref()
                    .is_some_and(|(k, c)| k == id && c == &command.id);
                let title = localized(l, &command.title, &command.title_en);
                let name = localized(l, &m.name, &m.name_en);
                let byline = if name == title { &m.publisher } else { name };
                let mut hint = source(l, &plugin.package);
                if !byline.is_empty() {
                    hint = format!("{byline} · {hint}");
                }
                if plugin.paused.is_some() {
                    hint.push_str(&format!(" · {}", tr(l, "fault")));
                }
                let callback = (id.clone(), plugin.clone(), command.clone());
                let mut button = ActionButton::new(
                    SharedString::from(format!("command-{id}-{}", command.id)),
                    tr(
                        l,
                        if plugin.needs_configuration.is_empty() {
                            "catalog_pick"
                        } else {
                            "configure"
                        },
                    ),
                )
                .accessibility_label(title.to_owned())
                .trailing_icon(YeziIcon::ChevronRight)
                .disabled(!self.verified || plugin.paused.is_some())
                .in_dialog()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_catalog(
                        callback.0.clone(),
                        &callback.1,
                        callback.2.clone(),
                        window,
                        cx,
                    );
                }));
                if chosen && self.verified && plugin.paused.is_none() {
                    restore = true;
                    button = button.track_focus(&self.command_focus);
                }
                body = body.child(
                    h_flex()
                        .gap_3()
                        .w_full()
                        .p_3()
                        .rounded(theme.radii.lg)
                        .bg(theme.palette.bg_fill_control)
                        .child(management::glyph(
                            if command.result
                                == Some(yezi_core::services::plugins::ResultType::Table)
                            {
                                YeziIcon::LayoutGrid
                            } else {
                                YeziIcon::List
                            },
                            false,
                            theme,
                        ))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    div()
                                        .font_weight(crate::theme::FONT_WEIGHT_SEMIBOLD)
                                        .debug_selector(|| "catalog-command-title".into())
                                        .whitespace_normal()
                                        .child(title.to_owned()),
                                )
                                .child(secondary(theme, hint).whitespace_normal()),
                        )
                        .child(button),
                );
            }
        }
        if self.focus_on_return {
            self.focus_on_return = false;
            window.focus(
                if restore {
                    &self.command_focus
                } else {
                    &self.focus
                },
                cx,
            );
        }
        body
    }

    pub(super) fn catalog_picker(&self, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let Some(p) = self.picker() else {
            return v_flex();
        };
        let theme = YeziTheme::global(cx);
        let size = 1 + p.selected.len();
        let chip = || {
            h_flex()
                .min_w_0()
                .max_w_full()
                .gap_1()
                .px_2()
                .py_1()
                .rounded(theme.radii.md)
                .bg(theme.palette.bg_fill_control)
        };
        let label = |name: &str| div().min_w_0().whitespace_normal().child(name.to_owned());
        let mut chips = h_flex().gap_2().flex_wrap().child(
            chip()
                .debug_selector(|| "catalog-pinned".into())
                .child(status_icon(
                    YeziIcon::Lock,
                    theme.space(13.),
                    Some(theme.palette.text_secondary),
                ))
                .child(label(&p.pinned.name)),
        );
        for row in &p.selected {
            let item = row.clone();
            let remove = ActionButton::icon_only(
                SharedString::from(format!("catalog-remove-{}", row.id)),
                YeziIcon::X,
                format!("{} · {}", tr(l, "catalog_deselect"), row.name),
            )
            .tooltip(row.id.clone())
            .ghost()
            .in_field()
            .on_click(cx.listener(move |d, _, _, cx| {
                if let Some(p) = d.picker_mut() {
                    p.toggle(&item);
                }
                cx.notify();
            }));
            chips = chips.child(chip().child(label(&row.name)).child(remove));
        }
        let range = t_args(
            l,
            if p.min == p.max {
                "plugins.catalog_fixed"
            } else {
                "plugins.catalog_range"
            },
            &[("min", &p.min.to_string()), ("max", &p.max.to_string())],
        );
        let body = v_flex()
            .gap_3()
            .min_w_0()
            .w_full()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .justify_between()
                    .child(CountLabel::new(tr(l, "selection"), size))
                    .child(secondary(theme, range)),
            )
            .child(chips)
            .child(SearchInput::new(&p.input).prefix(status_icon(
                YeziIcon::Search,
                theme.space(15.),
                Some(theme.palette.text_secondary),
            )));
        if p.searching {
            return body.child(secondary(theme, tr(l, "catalog_loading")));
        }
        let Some(page) = &p.page else {
            let index = p.index;
            return body.child(action(cx, "catalog-retry", tr(l, "retry"), move |d, cx| {
                d.search_catalog(index, false, cx)
            }));
        };
        if page.items.is_empty() {
            return body.child(secondary(theme, tr(l, "catalog_empty")));
        }
        let mut rows = v_flex().w_full().gap_1();
        for row in &page.items {
            let selected = p.selected.iter().any(|item| item.id == row.id);
            let item = row.clone();
            let selector = SharedString::from(format!("catalog-toggle-{}", row.id));
            let label = tr(
                l,
                if selected {
                    "catalog_deselect"
                } else {
                    "catalog_select"
                },
            );
            let control = action(cx, selector, label.clone(), move |d, _| {
                if let Some(p) = d.picker_mut() {
                    p.toggle(&item)
                }
            })
            .accessibility_label(format!("{} · {}", label, row.name))
            .icon(if selected {
                YeziIcon::Check
            } else {
                YeziIcon::Plus
            })
            .disabled(!selected && size >= p.max)
            .ghost();
            rows = rows.child(
                h_flex()
                    .gap_3()
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded(theme.radii.lg)
                    .when(selected, |row| row.bg(theme.palette.bg_fill_control))
                    .child(
                        v_flex()
                            .min_w_0()
                            .flex_1()
                            .child(div().child(row.name.clone()))
                            .child(secondary(theme, row.id.clone())),
                    )
                    .child(control),
            );
        }
        body.child(rows)
    }

    pub(super) fn catalog_footer(&self, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let Some(p) = self.picker() else {
            return h_flex();
        };
        let index = p.index;
        let has_more = p.page.as_ref().is_some_and(|page| page.has_more);
        h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
            .when(has_more || index > 0, |bar| {
                bar.child(
                    ActionButton::icon_only(
                        "catalog-previous",
                        YeziIcon::ArrowLeft,
                        tr(l, "catalog_previous"),
                    )
                    .disabled(index == 0)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.search_catalog(index.saturating_sub(1), false, cx)
                    })),
                )
                .child(
                    ActionButton::icon_only(
                        "catalog-next",
                        YeziIcon::ArrowRight,
                        tr(l, "catalog_next"),
                    )
                    .disabled(!has_more)
                    .on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.search_catalog(index + 1, false, cx)
                        }),
                    ),
                )
            })
            .child(div().flex_1())
            .child(
                action(cx, "catalog-cancel", t(l, "common.cancel"), |d, cx| {
                    d.reset(cx)
                })
                .in_dialog(),
            )
            .child(
                action(cx, "catalog-preview", tr(l, "catalog_preview"), |d, cx| {
                    d.preview_catalog(cx)
                })
                .disabled(!p.valid())
                .primary()
                .in_dialog(),
            )
    }
}

impl PluginDialog {
    pub(super) fn catalog_output_footer(&self, l: Locale, cx: &Context<Self>) -> gpui::Div {
        h_flex()
            .gap_2()
            .w_full()
            .flex_wrap()
            .child(
                action(cx, "catalog-copy", tr(l, "copy"), move |d, cx| {
                    if let Page::Output(output) = &d.page {
                        let text = output.copy_text(l);
                        CopyMark::copy(d, |d| &mut d.copied, (), text, cx);
                    }
                })
                .copy(self.copied.is(&()), l)
                .ghost(),
            )
            .child(div().flex_1())
            .child(
                action(cx, "catalog-edit", tr(l, "catalog_edit"), |d, cx| {
                    d.edit_selection(cx)
                })
                .in_dialog(),
            )
            .child(
                action(cx, "back", tr(l, "back"), |d, cx| d.reset(cx))
                    .primary()
                    .in_dialog(),
            )
    }
}
