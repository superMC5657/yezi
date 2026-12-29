use super::management::secondary;
use super::*;
use crate::components::{settings_row::SettingsSelect, status_icon};
use crate::theme::FONT_WEIGHT_SEMIBOLD;
use yezi_core::services::plugins::Field;

fn field_label(field: &Field) -> &'static str {
    match field {
        Field::License => "license",
        Field::LatestVersion => "latest_version",
        Field::Platforms => "platforms",
    }
}

pub(super) fn info(
    id: &'static str,
    l: Locale,
    pkg: &Package,
    settings: Option<&Settings>,
    cx: &App,
) -> gpui::Div {
    package_info(id, l, pkg, settings, None, cx)
}

fn package_info(
    id: &'static str,
    l: Locale,
    pkg: &Package,
    settings: Option<&Settings>,
    command: Option<&str>,
    cx: &App,
) -> gpui::Div {
    let theme = YeziTheme::global(cx);
    let m = &pkg.manifest;
    let purpose = localized(l, &m.purpose, &m.purpose_en);
    let mut facts = vec![(
        tr(l, "commands"),
        m.commands
            .iter()
            .map(|c| localized(l, &c.title, &c.title_en))
            .collect::<Vec<_>>()
            .join(", "),
    )];
    for cmd in &m.commands {
        if let Some(Input::Selection { fields, .. }) = &cmd.input {
            if command.is_some_and(|id| id != cmd.id) {
                continue;
            }
            let list = std::iter::once(tr(l, "catalog_base"))
                .chain(fields.iter().map(|f| tr(l, field_label(f))))
                .collect::<Vec<_>>();
            facts.push((tr(l, "catalog_summary"), list.join(" · ")));
        }
    }
    if !m.permissions.content.is_empty() {
        facts.push((
            tr(l, "access"),
            m.permissions
                .content
                .iter()
                .map(|k| tr(l, kind(*k)))
                .collect::<Vec<_>>()
                .join(", "),
        ));
    }
    let mut network = m
        .permissions
        .network
        .iter()
        .cloned()
        .chain(
            m.permissions
                .services
                .iter()
                .map(|s| format!("{} · {}", s.service, s.host)),
        )
        .collect::<Vec<_>>();
    if m.forwarding {
        network.push(tr(l, "forward"));
    }
    if m.paid {
        network.push(tr(l, "paid"));
    }
    facts.push((tr(l, "network"), network.join("  ·  ")));
    if let Some(settings) = settings.filter(|_| !m.settings.is_empty()) {
        facts.push((
            tr(l, "settings"),
            m.settings
                .iter()
                .map(|s| {
                    let value = settings.get(&s.id).unwrap_or(&s.default);
                    let display = if value.is_empty() {
                        tr(l, "choose")
                    } else {
                        option_label(l, s, value).unwrap_or(value).to_owned()
                    };
                    format!("{} · {display}", localized(l, &s.title, &s.title_en))
                })
                .collect::<Vec<_>>()
                .join("\n"),
        ));
    }
    let mut metadata = vec![
        (tr(l, "publisher"), m.publisher.clone()),
        (tr(l, "plugin_id"), format!("{} · API v{}", m.id, m.api)),
    ];
    let capabilities = m.capabilities().into_iter().collect::<Vec<_>>().join(", ");
    if !capabilities.is_empty() {
        metadata.push((tr(l, "capabilities"), capabilities));
    }
    metadata.push(("SHA-256".into(), pkg.digest.clone()));
    let title = h_flex()
        .gap_2()
        .flex_wrap()
        .child(
            div()
                .font_weight(FONT_WEIGHT_SEMIBOLD)
                .text_size(theme.typography.lg)
                .child(localized(l, &m.name, &m.name_en).to_owned()),
        )
        .child(secondary(
            theme,
            format!("{} · v{}", source(l, pkg), m.version),
        ));
    let after = facts.len() + 1;
    let group = |rows: Vec<(String, String)>, offset: usize, technical: bool| {
        let size = if technical {
            theme.typography.sm
        } else {
            theme.typography.base
        };
        let mut group = v_flex().w_full().min_w_0().gap_1().text_size(size);
        if technical {
            group = group
                .border_t_1()
                .border_color(theme.palette.border_subtle)
                .pt_3()
                .text_color(theme.palette.text_secondary);
        }
        for (i, (key, value)) in rows.into_iter().enumerate() {
            let value = if value.is_empty() {
                tr(l, "none")
            } else {
                value
            };
            group = group.child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_start()
                    .child(
                        secondary(theme, key)
                            .text_size(size)
                            .w(theme.space(if l == Locale::EnUs { 104. } else { 68. }))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(selectable_text((id, i + offset), value)),
                    ),
            );
        }
        group
    };
    v_flex()
        .w_full()
        .min_w_0()
        .gap_3()
        .px(theme.space(16.))
        .py(theme.space(12.))
        .rounded(theme.radii.lg)
        .bg(theme.palette.bg_fill_control)
        .child(
            v_flex()
                .gap_1()
                .child(title)
                .child(
                    div()
                        .text_size(theme.typography.base)
                        .child(selectable_text(
                            (id, 0usize),
                            if purpose.is_empty() {
                                tr(l, "none")
                            } else {
                                purpose.to_owned()
                            },
                        )),
                ),
        )
        .child(group(facts, 1, false).debug_selector(|| "plugin-access-facts".into()))
        .child(group(metadata, after, true).debug_selector(|| "plugin-metadata".into()))
}

fn trust(l: Locale, theme: &YeziTheme) -> gpui::Div {
    h_flex()
        .items_start()
        .gap_2()
        .child(status_icon(
            YeziIcon::ShieldAlert,
            theme.space(16.),
            Some(theme.palette.status_warning),
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(theme.typography.base)
                .child(tr(l, "trust_note")),
        )
}

impl PluginDialog {
    pub(super) fn permission_context(&self, p: &Prompt, l: Locale) -> String {
        let command = p
            .plugin
            .package
            .manifest
            .commands
            .iter()
            .find(|c| c.id == p.command)
            .map(|c| localized(l, &c.title, &c.title_en))
            .unwrap_or(&p.command);
        let mut parts = vec![p.account.clone(), p.repo.clone(), command.to_owned()];
        if let Some(r) = &self.source {
            parts.extend([
                tr(l, kind(r.kind)),
                r.language.clone(),
                r.tag.clone().unwrap_or_default(),
            ]);
        }
        parts
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
    pub(super) fn permission(&self, p: &Prompt, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        v_flex()
            .gap_2()
            .when(!p.selection.is_empty(), |body| {
                body.child(catalog_review(p, l, theme))
            })
            .child(package_info(
                "permission-details",
                l,
                &p.plugin.package,
                Some(&p.plugin.settings),
                Some(&p.command),
                cx,
            ))
            .child(trust(l, theme))
            .child(secondary(
                theme,
                tr(
                    l,
                    if !p.selection.is_empty() || p.plugin.package.source == Source::Development {
                        "once"
                    } else {
                        "scope"
                    },
                ),
            ))
    }

    pub(super) fn permission_footer(
        &self,
        p: &Prompt,
        runtime: RuntimeState,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let mut row = h_flex().w_full().gap_2().flex_wrap();
        if !p.selection.is_empty() {
            let permit = p.permit.clone();
            return row
                .child(div().flex_1())
                .child(
                    action(cx, "catalog-edit", tr(l, "catalog_edit"), |this, cx| {
                        this.edit_selection(cx)
                    })
                    .in_dialog(),
                )
                .child(
                    action(cx, "run", tr(l, "run"), move |this, cx| {
                        this.submit(
                            Action::Run {
                                permit: permit.clone(),
                                access: Access::Once,
                            },
                            cx,
                        )
                    })
                    .disabled(runtime == RuntimeState::Unsupported)
                    .primary()
                    .in_dialog(),
                );
        }
        if !p.granted && p.plugin.package.source != Source::Development {
            let choices = [Access::Once, Access::Session, Access::Always]
                .into_iter()
                .map(|a| (a, tr(l, duration(a)).into(), None))
                .collect();
            row = row.child(SettingsSelect::new(
                "access-duration",
                tr(l, "access"),
                self.access,
                choices,
                cx.listener(|this, access: &Access, _, cx| {
                    this.access = *access;
                    cx.notify();
                }),
            ));
        }
        let permit = p.permit.clone();
        row.child(div().flex_1())
            .child(action(cx, "back", t(l, "common.cancel"), |this, cx| this.reset(cx)).in_dialog())
            .child(
                action(
                    cx,
                    "run",
                    tr(l, if p.granted { "granted" } else { "run" }),
                    move |this, cx| {
                        this.submit(
                            Action::Run {
                                permit: permit.clone(),
                                access: this.access,
                            },
                            cx,
                        );
                    },
                )
                .primary()
                .in_dialog(),
            )
    }

    pub(super) fn preview(&self, p: &Preview, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let mut body = v_flex().gap_3();
        if let Some(current) = &p.current {
            body = body
                .child(tr(l, "current"))
                .child(info(
                    "current",
                    l,
                    &current.package,
                    Some(&current.settings),
                    cx,
                ))
                .child(tr(l, "selected"));
        }
        body.child(info("preview", l, &p.package, Some(&p.settings), cx))
            .child(trust(l, YeziTheme::global(cx)))
    }

    pub(super) fn preview_footer(&self, p: &Preview, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let mut row = h_flex().w_full().gap_2().flex_wrap();
        let token = p.token.clone();
        if p.current.is_none() {
            row = row
                .child(settings_switch(
                    "plugin-start",
                    tr(l, "enable_install"),
                    self.enable_on_install,
                    false,
                    YeziTheme::global(cx),
                    cx.listener(|this, checked: &bool, _, cx| {
                        this.enable_on_install = *checked;
                        cx.notify();
                    }),
                ))
                .child(tr(l, "enable_install"));
        }
        row.child(div().flex_1())
            .child(
                action(cx, "cancel-preview", t(l, "common.cancel"), |this, cx| {
                    this.reset(cx)
                })
                .in_dialog(),
            )
            .child(
                action(
                    cx,
                    "install",
                    tr(
                        l,
                        if p.current.is_some() {
                            "trust_update"
                        } else {
                            "trust"
                        },
                    ),
                    move |this, cx| {
                        this.submit(
                            Action::Install {
                                token: token.clone(),
                                enable: this.enable_on_install,
                            },
                            cx,
                        )
                    },
                )
                .primary()
                .in_dialog(),
            )
    }
}

fn catalog_review(p: &Prompt, l: Locale, theme: &YeziTheme) -> gpui::Div {
    let mut list = v_flex()
        .w_full()
        .min_w_0()
        .gap_2()
        .debug_selector(|| "catalog-review".into());
    for row in &p.selection {
        let mut card = v_flex()
            .gap_1()
            .p_3()
            .rounded(theme.radii.lg)
            .bg(theme.palette.bg_fill_control)
            .child(
                div()
                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                    .child(row.name.clone()),
            );
        for (key, value) in &row.values {
            let text = match value {
                serde_json::Value::String(text) => text.clone(),
                serde_json::Value::Array(values) => values
                    .iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                _ => tr(l, "no_data"),
            };
            card = card.child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(secondary(theme, tr(l, key)).flex_1().min_w_0())
                    .child(div().flex_1().min_w_0().child(text)),
            );
        }
        list = list.child(card);
    }
    list.child(secondary(theme, tr(l, "catalog_scope")))
}
