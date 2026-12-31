//! One plugin on the page, in one column: what it does, its settings, where its data goes and how
//! to remove it.
use super::management::secondary;
use super::page::{entry, official, section, separator, tile, warning, Entry};
use super::*;
use crate::{
    components::{
        card_grid::layout,
        settings_row::{settings_card, INSET},
    },
    i18n::t_args,
    theme::FONT_WEIGHT_SEMIBOLD,
};
use gpui_component::input::Escape as InputEscape;
use library::Confirm;
use yezi_core::services::plugins::OfferAction;

/// Invented text only. The preview never comes from an app or from running the plugin. The
/// original lies on the backdrop and the result on a card, so the eye goes to the result.
fn example(id: &str, l: Locale, theme: &YeziTheme) -> Option<gpui::AnyElement> {
    let points = match id {
        "dev.yezi.digest" => true,
        "dev.yezi.translate" => false,
        _ => return None,
    };
    let palette = &theme.palette;
    let side = |title: &str| {
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(theme.space(4.))
            .px(theme.space(14.))
            .py(theme.space(12.))
            .line_height(gpui::relative(1.7))
            .child(
                div()
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_tertiary)
                    .child(tr(l, title)),
            )
    };
    let result = if points {
        side("example_points").children((1..=3).map(|i| {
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
        side("example_translated").child(tr(l, "example_text_translated"))
    };
    Some(
        h_flex()
            .id("plugin-example")
            .debug_selector(|| "plugin-example".into())
            .role(gpui::Role::Image)
            .aria_label(tr(l, "example"))
            .w_full()
            .items_stretch()
            .p(theme.space(8.))
            .rounded(theme.radii.xl)
            .bg(palette.bg_fill_control.opacity(0.45))
            .text_size(theme.typography.base)
            .child(
                side("example_source")
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_secondary)
                    .child(tr(l, "example_text")),
            )
            .child(result.rounded(theme.radii.lg).bg(palette.bg_card))
            .into_any_element(),
    )
}

/// Where to find the plugin's buttons, as one sentence.
fn where_line(package: &Package, l: Locale) -> Option<String> {
    let mut places = Vec::new();
    for c in &package.manifest.commands {
        let place = tr(l, &format!("where_{}", command_page(c)));
        if !places.contains(&place) {
            places.push(place);
        }
    }
    let places = places.join(&tr(l, "where_and"));
    (!places.is_empty()).then(|| t_args(l, "plugins.where_line", &[("places", &places)]))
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
        let example = where_line(package, l).map(|places| {
            v_flex()
                .w_full()
                .gap(theme.space(8.))
                .children(example(id, l, theme))
                .child(secondary(theme, places).text_size(theme.typography.sm))
        });
        let installed = entry.plugin.filter(|p| !p.purge_pending);
        let settings = match installed {
            Some(p) => self.settings_section(id, p, s, l, cx),
            None => {
                (entry.builtin && entry.plugin.is_none() && !package.manifest.settings.is_empty())
                    .then(|| {
                        section(tr(l, "settings"), None, theme)
                            .child(secondary(theme, tr(l, "turn_on_hint")))
                    })
            }
        };
        let status = self.status(id, &entry, s, l, theme);
        let connect = s.connect.clone().filter(|_| {
            entry
                .plugin
                .is_some_and(|p| p.enabled && p.provider_missing)
        });
        v_flex()
            .w_full()
            .max_w(theme.space(layout().settings_max_width))
            .mx_auto()
            .gap(theme.space(28.))
            .child(
                v_flex()
                    .w_full()
                    .items_start()
                    .gap(theme.space(12.))
                    .child(h_flex().ml(theme.space(-8.)).child(back))
                    .child(self.overview_header(id, &entry, package, s, l, cx))
                    .child(
                        secondary(theme, entry.summary(l).to_owned())
                            .w_full()
                            .text_size(theme.typography.md)
                            .line_height(gpui::relative(1.65)),
                    ),
            )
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
            .children(example)
            .children(settings)
            .child(self.access_section(id, &entry, package, s, l, cx))
            .child(self.page_end(id, &entry, package, s, l, cx))
    }

    fn overview_header(
        &self,
        id: &str,
        entry: &Entry,
        package: &Package,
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
        let m = &package.manifest;
        let trusted = s.official.iter().any(|v| v == id);
        let origin = (!trusted).then(|| source(l, package));
        let meta = [
            Some(m.publisher.clone()),
            Some(format!("v{}", m.version)),
            origin,
        ]
        .into_iter()
        .flatten()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let off = entry.plugin.is_some_and(|p| !p.enabled);
        h_flex()
            .w_full()
            .gap(theme.space(16.))
            .child(tile(entry, true, off, theme))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(theme.typography.xxl)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .child(entry.name(id, l).to_owned()),
                    )
                    .child(
                        h_flex()
                            .gap(theme.space(4.))
                            .text_size(theme.typography.sm)
                            .text_color(theme.palette.text_secondary)
                            .when(trusted, |row| row.child(official(l, theme)).child("·"))
                            .child(div().min_w_0().truncate().child(meta)),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap(theme.space(12.))
                    .children(self.update_button(id, entry, s, l, cx))
                    .children(install)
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
        let rows = self.settings_rows(p, e, s, l, cx)?;
        let inspects = p
            .package
            .manifest
            .settings
            .iter()
            .any(|s| s.kind == SettingKind::Dynamic);
        let reading = self.busy && self.can_cancel();
        Some(
            section(tr(l, "settings"), self.saved_note(e, l), theme)
                .on_action(cx.listener(|this, _: &InputEscape, window, cx| {
                    this.discard(window, cx);
                }))
                .children(self.unsaved(id, l, theme))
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
                .when(inspects, |v| {
                    v.child(secondary(theme, tr(l, "inspection")).text_size(theme.typography.sm))
                }),
        )
    }

    /// The end of the page: package details, rollback and removal. A confirmation takes the place
    /// of the row. Built-in plugins are cleared because their package stays with the app.
    fn page_end(
        &self,
        id: &str,
        entry: &Entry,
        package: &Package,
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
        let installed = entry.plugin.filter(|p| !p.purge_pending);
        let blocked = s.market.rollback.get(id).filter(|_| installed.is_some());
        let previous = installed
            .and_then(|p| p.previous.as_ref())
            .filter(|_| blocked.is_none());
        match confirm.filter(|_| installed.is_some()) {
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
        let details = action(cx, "plugin-details", tr(l, "plugin_details"), |this, _| {
            this.expanded_details = !this.expanded_details
        })
        .trailing_icon(if self.expanded_details {
            YeziIcon::ChevronUp
        } else {
            YeziIcon::ChevronDown
        })
        .ghost();
        v_flex()
            .w_full()
            .gap(theme.space(12.))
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
                    .mx(theme.space(-8.))
                    .flex_wrap()
                    .justify_between()
                    .gap_2()
                    .child(details)
                    .when(installed.is_some(), |row| {
                        row.child(
                            h_flex()
                                .flex_wrap()
                                .gap_2()
                                .when_some(previous, |row, package| {
                                    let version = &package.manifest.version;
                                    let label = format!("{} · v{version}", tr(l, "rollback"));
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
                    }),
            )
            .when(self.expanded_details, |v| {
                v.child(
                    info("plugin-info", l, package, None, cx)
                        .debug_selector(|| "plugin-technical".into()),
                )
            })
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

    /// What the plugin can reach and what the user has already allowed.
    fn access_section(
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
        let Facts {
            destinations,
            cost,
            reads,
        } = facts(package, l);
        let mut rows = vec![
            (tr(l, "fact_destination"), destinations, None),
            (tr(l, "fact_reads"), reads, None),
            (tr(l, "fact_cost"), vec![cost], None),
        ];
        let asks = !package.manifest.commands.is_empty();
        if let Some(p) = entry.plugin.filter(|p| asks && !p.purge_pending) {
            let grants = p.grants.iter().map(|g| {
                let (content, time) = (tr(l, kind(g.kind)), tr(l, duration(g.duration)));
                format!("{} · {} · {content} · {time}", g.account, g.command)
            });
            let revoke = (!p.grants.is_empty()).then(|| {
                let id = id.to_owned();
                action(cx, "revoke", tr(l, "revoke"), move |this, cx| {
                    this.submit(Action::Revoke { id: id.clone() }, cx)
                })
                .disabled(self.busy)
            });
            let values = if p.grants.is_empty() {
                vec![tr(l, "no_grants")]
            } else {
                grants.collect()
            };
            rows.push((tr(l, "fact_ask"), values, revoke));
        }
        if let Some((publication, offer)) = s.market.publications.get(id).zip(entry.offer) {
            let m = &offer.package.manifest;
            let review = tr(l, "market_review");
            let (target, app) = (Some(&*publication.target), Some(&*publication.app));
            let requirements = market::compatibility(None, m.api, target, app, l);
            rows.push((
                format!("{review} · v{}", m.version),
                vec![publication.notes.clone(), requirements],
                None,
            ));
        }
        let mut serial = 0;
        let rows =
            rows.into_iter()
                .enumerate()
                .map(|(row, (title, values, control))| {
                    h_flex()
                        .relative()
                        .w_full()
                        .items_start()
                        .gap(theme.space(16.))
                        .px(px(INSET))
                        .py(theme.space(11.))
                        .when(row > 0, |v| {
                            v.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left(px(INSET))
                                    .right(px(INSET))
                                    .h(px(1.))
                                    .bg(palette.border_subtle),
                            )
                        })
                        .child(
                            div()
                                .flex_shrink_0()
                                .w(gpui::relative(0.3))
                                .text_color(palette.text_secondary)
                                .child(title),
                        )
                        .child(v_flex().flex_1().min_w_0().children(values.into_iter().map(
                            |value| {
                                serial += 1;
                                selectable_text(("plugin-fact", serial as usize), value)
                            },
                        )))
                        .children(control)
                })
                .collect::<Vec<_>>();
        section(tr(l, "data_access"), None, theme).child(
            settings_card(theme)
                .debug_selector(|| "plugin-facts".into())
                .text_size(theme.typography.base)
                .line_height(gpui::relative(1.6))
                .children(rows),
        )
    }
}
