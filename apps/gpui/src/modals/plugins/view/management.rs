use super::*;
use crate::{components::status_icon, theme::FONT_WEIGHT_SEMIBOLD};

pub(super) fn glyph(icon: YeziIcon, large: bool, theme: &YeziTheme) -> gpui::Div {
    h_flex()
        .flex_shrink_0()
        .size(theme.space(if large { 56. } else { 38. }))
        .rounded(if large {
            theme.radii.xl
        } else {
            theme.radii.lg
        })
        .bg(theme.palette.bg_fill_control)
        .justify_center()
        .child(status_icon(
            icon,
            theme.space(if large { 28. } else { 19. }),
            Some(theme.palette.text_secondary),
        ))
}

pub(super) fn secondary(theme: &YeziTheme, text: String) -> gpui::Div {
    div()
        .text_size(theme.typography.base)
        .text_color(theme.palette.text_secondary)
        .child(text)
}

fn mib(size: usize) -> String {
    format!("{:.1} MiB", size as f64 / 1048576.)
}

fn progress(s: &Snapshot, theme: &YeziTheme) -> gpui::Div {
    let r = &s.runtime;
    let fraction = r.downloaded.min(r.bytes) as f32 / r.bytes.max(1) as f32;
    h_flex()
        .debug_selector(|| "plugin-runtime-progress".into())
        .w_full()
        .gap_2()
        .child(
            div()
                .flex_1()
                .h(theme.space(4.))
                .rounded_full()
                .bg(theme.palette.bg_fill_control)
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(fraction))
                        .rounded_full()
                        .bg(theme.palette.brand_primary),
                ),
        )
        .child(secondary(
            theme,
            format!("{} / {}", mib(r.downloaded), mib(r.bytes)),
        ))
}

pub(super) fn runtime_failure(s: &Snapshot) -> Option<Error> {
    (s.runtime.state == RuntimeState::Failed).then(|| s.runtime.error.unwrap_or(Error::Download))
}

fn runtime_message(l: Locale, error: Error) -> String {
    let code = match error {
        Error::Download => "download",
        Error::Integrity => "integrity",
        Error::Io => "io",
        Error::Host => "host",
        Error::Protocol => "protocol",
        Error::Timeout => "timeout",
        Error::Limit => "limit",
        Error::Busy => "busy",
        Error::Cancelled => "cancelled",
        Error::InvalidPackage => "invalid_package",
        _ => return format!("{} · {error:?}", tr(l, "runtime_failed")),
    };
    format!("{} · {code}", tr(l, &format!("runtime_{code}")))
}

fn pause_message(l: Locale, reason: &str) -> String {
    let key = match reason {
        "Timeout" => "pause_timeout",
        "Execution" => "pause_execution",
        "Load" => "pause_load",
        "Integrity" => "pause_integrity",
        "Bundle" => "bundle_error",
        "InvalidPackage" => "pause_invalid_package",
        _ => return format!("{} · {reason}", tr(l, "paused")),
    };
    format!("{} · {}", tr(l, "paused"), tr(l, key))
}

fn runtime_alert(theme: &YeziTheme, l: Locale, error: Error) -> gpui::Div {
    div()
        .debug_selector(|| "plugin-runtime-error".into())
        .text_color(theme.palette.status_warning)
        .child(runtime_message(l, error))
}

pub(super) fn runtime_details(
    s: &Snapshot,
    l: Locale,
    error: Option<Error>,
    cx: &App,
) -> gpui::Div {
    let theme = YeziTheme::global(cx);
    let r = &s.runtime;
    let mut details = v_flex()
        .w_full()
        .gap_1()
        .debug_selector(|| "plugin-runtime-details".into());
    if r.state == RuntimeState::Unsupported {
        return details.child(secondary(
            theme,
            format!("{} · {}", tr(l, "unsupported"), r.target),
        ));
    }
    let platform = match r.target.as_str() {
        "windows-x86_64" => "Windows x64",
        other => other,
    };
    let mut line = format!("Bun {} · {platform}", r.version);
    if r.disk > 0 {
        line.push_str(&format!(" · {} {}", tr(l, "disk"), mib(r.disk)));
    }
    if matches!(r.state, RuntimeState::Missing | RuntimeState::Failed) && r.bytes > 0 {
        line.push_str(&format!(" · {} {}", tr(l, "download"), mib(r.bytes)));
    }
    details = details.child(secondary(theme, line));
    if r.state == RuntimeState::Preparing {
        details = details.child(progress(s, theme));
    } else {
        details = details.child(secondary(
            theme,
            tr(
                l,
                if r.state == RuntimeState::Ready {
                    "shared"
                } else {
                    "runtime"
                },
            ),
        ));
    }
    if let Some(error) = error.or_else(|| runtime_failure(s)) {
        details = details.child(runtime_alert(theme, l, error));
    }
    details
}

impl PluginDialog {
    fn repair(&mut self, cx: &mut Context<Self>) {
        self.submit(
            Action::Repair {
                request: request_id(),
            },
            cx,
        );
    }

    pub(super) fn runtime_footer(&self, s: &Snapshot, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let r = &s.runtime;
        let color = match r.state {
            RuntimeState::Failed => theme.palette.status_warning,
            _ => theme.palette.text_tertiary,
        };
        let status = tr(l, r.state.as_str());
        let arrow = if self.runtime_expanded {
            YeziIcon::ChevronUp
        } else {
            YeziIcon::ChevronDown
        };
        let focus = theme.palette.focus_ring;
        let hover = theme.palette.bg_fill_control;
        let summary = h_flex()
            .id("runtime-toggle")
            .debug_selector(|| "plugin-runtime-toggle".into())
            .role(gpui::Role::Button)
            .aria_label(format!("{} · {}", tr(l, "environment"), status))
            .aria_expanded(self.runtime_expanded)
            .focusable()
            .tab_index(0)
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(move |style| style.border_color(focus))
            .rounded(theme.radii.sm)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .w_full()
            .py(theme.space(5.))
            .px(theme.space(4.))
            .gap_2()
            .text_size(theme.typography.base)
            .text_color(theme.palette.text_secondary)
            .child(status_icon(YeziIcon::Cpu, theme.space(16.), None))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(theme.palette.text_primary)
                    .child(tr(l, "environment")),
            )
            .child(div().size(theme.space(7.)).rounded_full().bg(color))
            .child(status)
            .child(status_icon(arrow, theme.space(14.), None))
            .on_click(cx.listener(|this, _, _, cx| {
                this.runtime_expanded = !this.runtime_expanded;
                this.dismiss_confirmation(cx);
                cx.notify();
            }));
        let mut footer = v_flex()
            .w_full()
            .gap_2()
            .text_size(theme.typography.base)
            .child(summary);
        if self.runtime_expanded {
            footer = footer.child(runtime_details(s, l, self.maintenance_error, cx));
        } else if let Some(error) = self.maintenance_error {
            footer = footer.child(runtime_alert(theme, l, error));
        } else if r.state == RuntimeState::Preparing {
            footer = footer.child(progress(s, theme));
        }
        if !self.runtime_expanded
            || self.busy
            || matches!(r.state, RuntimeState::Preparing | RuntimeState::Unsupported)
        {
            return footer;
        }
        let mut actions = h_flex().flex_wrap().gap_2();
        if let Page::ConfirmRuntime(operation) = self.page {
            let cleaning = operation == Maintenance::Clean;
            let note = if cleaning {
                tr(l, "clean_note")
            } else {
                crate::i18n::t_args(l, "plugins.repair_note", &[("size", &mib(r.bytes))])
            };
            footer = footer.child(
                div()
                    .debug_selector(|| "plugin-maintenance-note".into())
                    .child(note),
            );
            // Keep focus on the originating button as its label changes to Cancel.
            let cancel = action(
                cx,
                if cleaning { "clean" } else { "repair" },
                t(l, "common.cancel"),
                |this, cx| this.dismiss_confirmation(cx),
            );
            let confirm = if cleaning {
                action(cx, "clean-now", tr(l, "confirm_clean"), |this, cx| {
                    this.submit(Action::Clean, cx)
                })
                .danger()
            } else {
                action(cx, "repair-now", tr(l, "confirm_repair"), Self::repair).primary()
            };
            actions = actions.child(cancel).child(confirm);
        } else {
            let missing = r.state == RuntimeState::Missing;
            actions = actions.child(action(
                cx,
                "repair",
                tr(l, if missing { "prepare" } else { "repair" }),
                move |this, cx| {
                    if missing {
                        this.repair(cx);
                    } else {
                        this.page = Page::ConfirmRuntime(Maintenance::Repair);
                    }
                },
            ));
            if !s.development && !s.diagnostics.is_empty() {
                actions = actions.child(
                    action(cx, "diagnostics", tr(l, "diagnostics"), |this, _| {
                        this.page = Page::Tools;
                    })
                    .ghost(),
                );
            }
            if r.disk > 0 {
                actions = actions.child(action(cx, "clean", tr(l, "clean"), |this, _| {
                    this.page = Page::ConfirmRuntime(Maintenance::Clean)
                }));
            }
        }
        footer.child(actions)
    }

    pub(super) fn tools(&self, s: &Snapshot, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let mut body = v_flex().gap_3();
        if s.development && cfg!(debug_assertions) {
            body = body
                .child(secondary(theme, tr(l, "develop_hint")))
                .child(
                    h_flex().child(
                        action(cx, "development", tr(l, "develop"), |this, cx| {
                            this.choose(true, cx)
                        })
                        .icon(YeziIcon::FolderOpen),
                    ),
                )
                .child(
                    div()
                        .mt_3()
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .child(tr(l, "diagnostics")),
                );
        }
        if s.diagnostics.is_empty() {
            body = body.child(secondary(theme, tr(l, "no_diagnostics")));
        }
        body.children(s.diagnostics.iter().map(|d| {
            let error = d.error.map(|e| format!(" · {e:?}")).unwrap_or_default();
            secondary(
                theme,
                format!(
                    "{} · {} · {} · {} ms{error}",
                    d.id, d.version, d.phase, d.elapsed_ms
                ),
            )
        }))
    }

    pub(super) fn management(&self, s: &Snapshot, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let query = self
            .market_search
            .as_ref()
            .map(|field| field.read(cx).value().to_string())
            .unwrap_or_default();
        let searching = !query.trim().is_empty();
        let has_offers = market::visible(s);
        let has_updates = market::updates(s) > 0;
        let mut subset;
        let listed = if searching {
            subset = s.clone();
            subset.search(&query).ok().map(|_| &subset)
        } else {
            Some(s)
        };
        let install = action(cx, "choose", tr(l, "preview"), |this, cx| {
            this.choose(false, cx)
        })
        .icon(YeziIcon::Plus);
        let mut body = v_flex().w_full().gap_3();
        if has_offers {
            body = body.child(self.shelves(listed, has_updates, l, cx));
        }
        if has_offers || !s.plugins.is_empty() || searching {
            body = body.child(self.search_bar(theme));
        }
        if s.market.state != yezi_core::services::plugins::MarketState::Unconfigured {
            body = body.child(self.market_status(s, l, cx));
        }
        let Some(listed) = listed else {
            return body.child(secondary(theme, tr(l, "market_search_error")));
        };
        let update_list = self.shelf == Shelf::Updates && has_updates;
        if has_offers && (self.shelf == Shelf::Discover || update_list) {
            let mut any = false;
            for item in &listed.discovery {
                if !update_list || item.action == yezi_core::services::plugins::OfferAction::Update
                {
                    any = true;
                    body = body.child(self.offer_card(s, item, l, cx));
                }
            }
            if !update_list {
                for (id, n) in &listed.market.notices {
                    if listed
                        .discovery
                        .iter()
                        .any(|item| &item.package.manifest.id == id)
                    {
                        continue;
                    }
                    any = true;
                    body = body.child(market::unavailable(n, l, theme));
                }
            }
            return body.when(!any && searching, |v| {
                v.child(secondary(theme, tr(l, "market_empty")))
            });
        }
        if listed.plugins.is_empty() && searching {
            return body.child(secondary(theme, tr(l, "market_empty")));
        }
        if listed.plugins.is_empty() {
            let button = if has_offers {
                action(cx, "discover", tr(l, "discover"), |this, _| {
                    this.shelf = Shelf::Discover
                })
            } else {
                install
            };
            return body.child(
                v_flex()
                    .items_center()
                    .w_full()
                    .gap_2()
                    .child(glyph(YeziIcon::Puzzle, true, theme))
                    .child(
                        div()
                            .mt_2()
                            .text_size(theme.typography.lg)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .child(tr(l, "empty")),
                    )
                    .child(secondary(theme, tr(l, "empty_hint")).text_center())
                    .child(div().mt_3().child(button.primary().in_dialog())),
            );
        }
        if !has_offers {
            body = body.child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        div()
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .child(tr(l, "installed")),
                    )
                    .child(install),
            );
        }
        for (id, p) in &listed.plugins {
            let reason = s.market.installed.get(id);
            let blocked = reason.is_some_and(|r| r.blocked);
            let m = &p.package.manifest;
            let name = localized(l, &m.name, &m.name_en);
            let meta = [
                m.publisher.clone(),
                format!("v{}", m.version),
                source(l, &p.package),
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
            let mut row = h_flex()
                .id(SharedString::from(format!("plugin-{id}")))
                .w_full()
                .border_t_1()
                .border_color(theme.palette.border_subtle)
                .pt_3()
                .pb_1()
                .gap_3()
                .child(glyph(
                    discovery::installed_icon(s, id, &p.package),
                    false,
                    theme,
                ))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(div().truncate().child(name.to_owned()))
                        .child(secondary(theme, meta).text_size(theme.typography.sm))
                        .when(p.enabled && p.provider_missing, |col| {
                            col.child(
                                secondary(theme, tr(l, "provider_missing"))
                                    .text_color(theme.palette.status_warning),
                            )
                        })
                        .when(p.enabled && !p.needs_configuration.is_empty(), |col| {
                            col.child(
                                secondary(theme, tr(l, "needs_setup"))
                                    .text_color(theme.palette.status_warning),
                            )
                        })
                        .when_some(reason, |col, r| {
                            col.child(market::restriction(r.reason, l, theme))
                        })
                        .when_some(
                            p.paused.as_deref().filter(|_| !blocked),
                            |column, reason| {
                                column.child(
                                    div()
                                        .debug_selector(|| "plugin-paused".into())
                                        .text_size(theme.typography.sm)
                                        .text_color(theme.palette.status_warning)
                                        .child(pause_message(l, reason)),
                                )
                            },
                        ),
                );
            let key = id.clone();
            if p.purge_pending {
                body = body.child(
                    row.child(
                        action(cx, "retry-purge", tr(l, "retry_purge"), move |this, cx| {
                            this.submit(
                                Action::Remove {
                                    id: key.clone(),
                                    purge: true,
                                },
                                cx,
                            )
                        })
                        .danger(),
                    ),
                );
                continue;
            }
            if let Some(item) = discovery::for_package(s, id, &p.package)
                .filter(|o| o.action == yezi_core::services::plugins::OfferAction::Update)
            {
                row = row.child(discovery::preview_button(item, l, cx));
            }
            if p.paused.is_some() && !blocked {
                row = row.child(
                    action(cx, "resume", tr(l, "resume"), move |this, cx| {
                        this.submit(
                            Action::Enable {
                                id: key.clone(),
                                enabled: true,
                            },
                            cx,
                        )
                    })
                    .warning(),
                );
            } else if !blocked {
                row = row.child(settings_switch(
                    "plugin-switch",
                    name.to_owned(),
                    p.enabled,
                    false,
                    theme,
                    cx.listener(move |this, on: &bool, _, cx| {
                        this.submit(
                            Action::Enable {
                                id: key.clone(),
                                enabled: *on,
                            },
                            cx,
                        );
                    }),
                ));
            }
            let key = id.clone();
            body = body.child(
                row.child(
                    ActionButton::icon_only(
                        "plugin-settings",
                        YeziIcon::Settings,
                        format!("{} · {name}", tr(l, "settings")),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.edit(key.clone(), window, cx)),
                    ),
                ),
            );
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_failures_and_repair_cost_are_localized() {
        for locale in [Locale::ZhCn, Locale::EnUs] {
            let message =
                crate::i18n::t_args(locale, "plugins.repair_note", &[("size", &mib(81_664_439))]);
            assert!(message.contains("77.9 MiB"));
            for (error, code) in [
                (Error::Io, "io"),
                (Error::Download, "download"),
                (Error::Integrity, "integrity"),
                (Error::Host, "host"),
            ] {
                let text = runtime_message(locale, error);
                assert!(text.ends_with(code) && !text.contains("plugins."));
            }
            assert_eq!(error_key(Error::Bundle), "bundle_error");
            assert_eq!(error_key(Error::InvalidInput), "invalid_input");
            for reason in [
                "Bundle",
                "Timeout",
                "Execution",
                "Load",
                "Integrity",
                "InvalidPackage",
            ] {
                let text = pause_message(locale, reason);
                assert!(!text.contains("plugins.") && !text.ends_with(reason));
            }
        }
    }
}
