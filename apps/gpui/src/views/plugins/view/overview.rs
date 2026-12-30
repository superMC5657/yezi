//! One plugin on the page: what it does, where its data goes, its settings and how to remove it.
use super::management::secondary;
use super::page::{entry, official, section, separator, tile, tone_color, warning, Entry};
use super::*;
use crate::{
    components::settings_row::{settings_card, SettingsRow, INSET},
    i18n::t_args,
    theme::FONT_WEIGHT_SEMIBOLD,
};
use gpui::{linear_color_stop, linear_gradient};
use library::Confirm;
use yezi_core::services::plugins::OfferAction;

/// Invented text only. The preview never comes from an app or from running the plugin.
fn example(id: &str, tone: Option<u8>, l: Locale, theme: &YeziTheme) -> Option<gpui::Div> {
    let points = match id {
        "dev.yezi.digest" => true,
        "dev.yezi.translate" => false,
        _ => return None,
    };
    let palette = &theme.palette;
    let color = tone_color(tone, theme);
    let card = |title: &str| {
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(theme.space(6.))
            .px(theme.space(16.))
            .py(theme.space(14.))
            .rounded(theme.radii.lg)
            .bg(palette.bg_card)
            .text_size(theme.typography.sm)
            .line_height(gpui::relative(1.65))
            .child(div().text_color(palette.text_tertiary).child(tr(l, title)))
    };
    let result = if points {
        card("example_points").children((1..=3).map(|i| {
            h_flex()
                .items_start()
                .gap(theme.space(8.))
                .child("•")
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(tr(l, &format!("example_point_{i}"))),
                )
        }))
    } else {
        card("example_translated").child(tr(l, "example_text_translated"))
    };
    Some(
        div()
            .w_full()
            .rounded(theme.radii.xl)
            .bg(palette.bg_card)
            .child(
                h_flex()
                    .id("plugin-example")
                    .debug_selector(|| "plugin-example".into())
                    .role(gpui::Role::Image)
                    .aria_label(tr(l, "example"))
                    .w_full()
                    .items_stretch()
                    .gap(theme.space(12.))
                    .p(theme.space(20.))
                    .rounded(theme.radii.xl)
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(color.opacity(0.26), 0.),
                        linear_color_stop(color.opacity(0.06), 0.75),
                    ))
                    .child(
                        card("example_source")
                            .text_color(palette.text_secondary)
                            .child(tr(l, "example_text")),
                    )
                    .child(result),
            ),
    )
}

struct Facts {
    destinations: Vec<String>,
    cost: String,
    reads: Vec<String>,
}

fn facts(p: &Package, l: Locale) -> Facts {
    let m = &p.manifest;
    let permissions = &m.permissions;
    let or = |mut list: Vec<String>, key: &str| {
        if list.is_empty() {
            list.push(tr(l, key));
        }
        list
    };
    let mut destinations = Vec::new();
    if m.uses_chat() {
        destinations.push(tr(l, "dest_ai"));
    }
    if permissions.endpoint.is_some() {
        destinations.push(tr(l, "dest_endpoint"));
    }
    let key = if m.forwarding {
        "plugins.dest_service_forward"
    } else {
        "plugins.dest_service"
    };
    destinations.extend(permissions.services.iter().map(|s| {
        let mut name = s.service.clone();
        if let Some(initial) = name.get_mut(..1) {
            initial.make_ascii_uppercase();
        }
        t_args(l, key, &[("service", &format!("{name} {}", s.host))])
    }));
    destinations.extend(permissions.network.iter().cloned());
    if m.forwarding && permissions.services.is_empty() {
        destinations.push(tr(l, "forward"));
    }

    let mut reads = Vec::new();
    if !permissions.content.is_empty() {
        let content = permissions
            .content
            .iter()
            .map(|k| tr(l, kind(*k)))
            .collect::<Vec<_>>()
            .join(separator(l));
        reads.push(t_args(l, "plugins.reads_current", &[("content", &content)]));
    }
    let mut fields: Option<Vec<String>> = None;
    for c in &m.commands {
        if let Some(Input::Selection { fields: list, .. }) = &c.input {
            let labels = fields.get_or_insert_with(|| vec![tr(l, "catalog_base")]);
            for field in list {
                let label = tr(l, confirmation::field_label(field));
                if !labels.contains(&label) {
                    labels.push(label);
                }
            }
        }
    }
    if let Some(labels) = fields {
        let colon = if l == Locale::EnUs { ": " } else { "：" };
        let labels = labels.join(separator(l));
        reads.push(format!("{}{colon}{labels}", tr(l, "reads_apps")));
    }
    if m.provides_chat() {
        reads.push(tr(l, "reads_chat"));
    }
    Facts {
        destinations: or(destinations, "dest_none"),
        cost: tr(
            l,
            if m.uses_chat() || permissions.endpoint.is_some() {
                "cost_ai"
            } else if m.paid {
                "paid"
            } else {
                "cost_none"
            },
        ),
        reads: or(reads, "none"),
    }
}

impl PluginPanel {
    pub(super) fn overview(
        &self,
        id: &str,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let entry = entry(s, id);
        let (Some(package), Some(library)) = (entry.package, &self.library) else {
            return v_flex();
        };
        let back = ActionButton::new("plugin-back", tr(l, "title"))
            .ghost()
            .icon(YeziIcon::ArrowLeft)
            .track_focus(&library.back_focus)
            .on_click(cx.listener(|this, _, window, cx| this.close_detail(window, cx)));
        let mut main = v_flex()
            .flex_grow(999.)
            .flex_shrink(1.)
            .flex_basis(theme.space(460.))
            .min_w_0()
            .gap(theme.space(28.))
            .children(example(id, entry.tone(), l, theme));
        if !package.manifest.commands.is_empty() {
            let mut rows = settings_card(theme);
            for (i, c) in package.manifest.commands.iter().enumerate() {
                let place = tr(l, &format!("where_{}", command_page(c)));
                let title = localized(l, &c.title, &c.title_en).to_owned();
                let row = SettingsRow::new(title).control(secondary(theme, place));
                rows = rows.child(if i == 0 { row.first() } else { row });
            }
            main = main.child(section(tr(l, "where"), None, theme).child(rows));
        }
        if let Some(p) = entry.plugin.filter(|p| !p.purge_pending) {
            main = main
                .children(self.settings_section(id, p, s, l, cx))
                .child(self.manage_section(id, &entry, p, s, l, cx));
        } else if entry.builtin && entry.plugin.is_none() && !package.manifest.settings.is_empty() {
            main = main.child(
                section(tr(l, "settings"), None, theme)
                    .child(secondary(theme, tr(l, "turn_on_hint"))),
            );
        }
        let status = self.status(id, &entry, s, l, theme);
        let connect = s.connect.clone().filter(|_| {
            entry
                .plugin
                .is_some_and(|p| p.enabled && p.provider_missing)
        });
        v_flex()
            .w_full()
            .items_start()
            .gap(theme.space(20.))
            .child(back)
            .child(self.overview_header(id, &entry, s, l, cx))
            .when(status.is_some() || connect.is_some(), |v| {
                v.child(
                    h_flex()
                        .debug_selector(|| "plugin-banner".into())
                        .w_full()
                        .justify_between()
                        .gap(theme.space(12.))
                        .px(theme.space(16.))
                        .py(theme.space(10.))
                        .rounded(theme.radii.lg)
                        .bg(theme.palette.bg_fill_control)
                        .child(div().flex_1().min_w_0().children(status))
                        .children(connect.map(|to| self.connect_button(id, to, l, cx))),
                )
            })
            .children(
                entry
                    .notice
                    .filter(|_| entry.plugin.is_some())
                    .map(|notice| market::requirements(notice, true, l, theme)),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_start()
                    .gap_x(theme.space(32.))
                    .gap_y(theme.space(28.))
                    .child(main)
                    .child(
                        self.facts_sheet(id, &entry, package, s, l, cx)
                            .flex_grow(1.)
                            .flex_shrink(1.)
                            .flex_basis(theme.space(240.))
                            .min_w_0(),
                    ),
            )
    }

    fn overview_header(
        &self,
        id: &str,
        entry: &Entry,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let install = entry
            .offer
            .filter(|o| {
                entry.plugin.is_none() && !entry.builtin && o.action == OfferAction::Install
            })
            .map(|offer| self.offer_button(id, offer, s, l, cx).primary());
        let state = if entry.enabled() {
            "state_on"
        } else {
            "state_off"
        };
        h_flex()
            .w_full()
            .gap(theme.space(16.))
            .child(tile(entry, true, false, theme))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(theme.typography.xxl)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .child(entry.name(id, l).to_owned()),
                            )
                            .when(s.official.iter().any(|v| v == id), |row| {
                                row.child(official(l, theme))
                            }),
                    )
                    .child(secondary(theme, entry.summary(l).to_owned())),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap(theme.space(12.))
                    .children(self.update_button(id, entry, s, l, cx))
                    .children(install)
                    .when(entry.plugin.is_some() || entry.builtin, |row| {
                        row.child(secondary(theme, tr(l, state)))
                    })
                    .children(self.switch(id, entry, s, l, cx)),
            )
    }

    fn settings_section(
        &self,
        id: &str,
        p: &Installed,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> Option<gpui::Div> {
        let Page::Editor(e) = &self.page else {
            return None;
        };
        if e.id != id {
            return None;
        }
        let theme = YeziTheme::global(cx);
        let rows = self.settings_rows(p, e, s.runtime.state, l, cx)?;
        let inspects = p
            .package
            .manifest
            .settings
            .iter()
            .any(|s| s.kind == SettingKind::Dynamic);
        let reading = self.busy && self.can_cancel();
        let saved = self.library.as_ref().is_some_and(|l| l.saved) && !e.changed(p, cx);
        Some(
            section(tr(l, "settings"), None, theme)
                .when(inspects && s.runtime.state != RuntimeState::Ready, |v| {
                    v.child(management::runtime_details(s, l, None, cx))
                })
                .when(reading, |v| {
                    v.child(
                        h_flex()
                            .gap_2()
                            .child(secondary(theme, tr(l, "busy")))
                            .child(action(cx, "cancel", t(l, "common.cancel"), |this, cx| {
                                this.cancel_operation(cx)
                            })),
                    )
                })
                .child(settings_card(theme).child(rows))
                .when(inspects, |v| v.child(secondary(theme, tr(l, "inspection"))))
                .child(
                    h_flex()
                        .gap_2()
                        .children(self.save_button(p, e, &s.market, l, cx))
                        .when(saved, |row| {
                            row.child(
                                secondary(theme, tr(l, "saved"))
                                    .debug_selector(|| "plugin-saved".into()),
                            )
                        }),
                ),
        )
    }

    /// Rollback, saved access and removal. Built-in plugins are cleared because their package
    /// stays with the app.
    fn manage_section(
        &self,
        id: &str,
        entry: &Entry,
        p: &Installed,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let (confirm, purge) = self
            .library
            .as_ref()
            .map_or((None, false), |l| (l.confirm, l.purge));
        let builtin = entry.builtin;
        let removal = tr(l, if builtin { "clear_data" } else { "remove" });
        let blocked = s.market.rollback.get(id);
        let previous = p.previous.as_ref().filter(|_| blocked.is_none());
        match confirm {
            Some(Confirm::Remove) => {
                let target = id.to_owned();
                let (note, key) = if builtin {
                    ("clear_data_note", "confirm_clear")
                } else {
                    ("remove_note", "confirm")
                };
                return section(removal, None, theme)
                    .child(secondary(theme, tr(l, note)))
                    .when(!builtin, |v| {
                        v.child(
                            h_flex()
                                .gap_2()
                                .child(settings_switch(
                                    "plugin-purge",
                                    tr(l, "purge"),
                                    purge,
                                    self.busy,
                                    theme,
                                    cx.listener(|this, purge: &bool, _, cx| {
                                        if let Some(library) = &mut this.library {
                                            library.purge = *purge;
                                        }
                                        cx.notify();
                                    }),
                                ))
                                .child(tr(l, "purge")),
                        )
                    })
                    .child(
                        self.confirm_actions(
                            action(cx, "remove-now", tr(l, key), move |this, cx| {
                                this.submit(
                                    Action::Remove {
                                        id: target.clone(),
                                        purge: builtin || purge,
                                    },
                                    cx,
                                )
                            })
                            .danger(),
                            l,
                            cx,
                        ),
                    );
            }
            Some(Confirm::Rollback) if previous.is_some() => {
                let target = id.to_owned();
                return section(tr(l, "rollback"), None, theme)
                    .children(previous.map(|package| info("previous", l, package, None, cx)))
                    .child(
                        self.confirm_actions(
                            action(cx, "rollback-now", tr(l, "confirm"), move |this, cx| {
                                this.submit(Action::Rollback { id: target.clone() }, cx)
                            })
                            .warning(),
                            l,
                            cx,
                        ),
                    );
            }
            _ => {}
        }
        let ask = |confirm| {
            move |this: &mut Self, _: &mut Context<Self>| {
                if let Some(library) = &mut this.library {
                    library.confirm = Some(confirm);
                    library.purge = false;
                }
            }
        };
        section(tr(l, "manage"), None, theme)
            .when(!p.package.manifest.commands.is_empty(), |v| {
                v.child(self.access_card(id, p, l, cx))
            })
            .when_some(blocked, |v, reason| {
                let key = if *reason == Error::Revoked {
                    "market_previous_revoked"
                } else {
                    "market_previous_unavailable"
                };
                v.child(
                    warning(theme, tr(l, key)).debug_selector(|| "market-rollback-blocked".into()),
                )
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .when_some(previous, |row, package| {
                        let label =
                            format!("{} · v{}", tr(l, "rollback"), package.manifest.version);
                        row.child(
                            action(cx, "rollback", label, ask(Confirm::Rollback))
                                .icon(YeziIcon::RotateCcw)
                                .ghost()
                                .disabled(self.busy),
                        )
                    })
                    .child(
                        action(cx, "remove", removal, ask(Confirm::Remove))
                            .icon(YeziIcon::Trash2)
                            .ghost()
                            .disabled(self.busy),
                    ),
            )
    }

    fn confirm_actions(&self, confirm: ActionButton, l: Locale, cx: &Context<Self>) -> gpui::Div {
        h_flex()
            .gap_2()
            .child(
                action(cx, "confirm-cancel", t(l, "common.cancel"), |this, _| {
                    if let Some(library) = &mut this.library {
                        library.confirm = None;
                    }
                })
                .in_dialog()
                .disabled(self.busy),
            )
            .child(confirm.in_dialog().disabled(self.busy))
    }

    fn access_card(&self, id: &str, p: &Installed, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let grants = p.grants.iter().map(|g| {
            format!(
                "{} · {} · {} · {}",
                g.account,
                g.command,
                tr(l, kind(g.kind)),
                tr(l, duration(g.duration))
            )
        });
        let id = id.to_owned();
        settings_card(theme).child(
            h_flex()
                .w_full()
                .gap(theme.space(12.))
                .px(gpui::px(INSET))
                .py(theme.space(10.))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(tr(l, "access"))
                        .children(grants.map(|text| secondary(theme, text)))
                        .when(p.grants.is_empty(), |v| {
                            v.child(secondary(theme, tr(l, "no_grants")))
                        }),
                )
                .when(!p.grants.is_empty(), |row| {
                    row.child(
                        action(cx, "revoke", tr(l, "revoke"), move |this, cx| {
                            this.submit(Action::Revoke { id: id.clone() }, cx)
                        })
                        .disabled(self.busy),
                    )
                }),
        )
    }

    fn facts_sheet(
        &self,
        id: &str,
        entry: &Entry,
        package: &Package,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let m = &package.manifest;
        let Facts {
            destinations,
            cost,
            reads,
        } = facts(package, l);
        let publisher = if m.publisher.is_empty() {
            tr(l, "none")
        } else {
            m.publisher.clone()
        };
        let mut rows = vec![
            (tr(l, "fact_destination"), destinations),
            (tr(l, "fact_cost"), vec![cost]),
            (tr(l, "fact_reads"), reads),
            (tr(l, "publisher"), vec![publisher]),
            (tr(l, "source"), vec![source(l, package)]),
            (tr(l, "fact_version"), vec![format!("v{}", m.version)]),
        ];
        if let Some((publication, offer)) = s.market.publications.get(id).zip(entry.offer) {
            rows.push((
                format!(
                    "{} · v{}",
                    tr(l, "market_review"),
                    offer.package.manifest.version
                ),
                vec![
                    publication.notes.clone(),
                    market::compatibility(
                        None,
                        offer.package.manifest.api,
                        Some(&publication.target),
                        Some(&publication.app),
                        l,
                    ),
                ],
            ));
        }
        let mut serial = 0;
        v_flex()
            .debug_selector(|| "plugin-facts".into())
            .items_start()
            .gap(theme.space(14.))
            .text_size(theme.typography.sm)
            .children(rows.into_iter().map(|(title, values)| {
                v_flex()
                    .w_full()
                    .child(div().text_color(palette.text_tertiary).child(title))
                    .children(values.into_iter().map(|value| {
                        serial += 1;
                        selectable_text(("plugin-fact", serial as usize), value)
                    }))
            }))
            .child(
                action(cx, "plugin-details", tr(l, "plugin_details"), |this, _| {
                    this.expanded_details = !this.expanded_details
                })
                .icon(YeziIcon::Info)
                .trailing_icon(if self.expanded_details {
                    YeziIcon::ChevronUp
                } else {
                    YeziIcon::ChevronDown
                })
                .ghost(),
            )
            .when(self.expanded_details, |v| {
                v.child(
                    info("plugin-info", l, package, None, cx)
                        .debug_selector(|| "plugin-technical".into()),
                )
            })
    }
}
