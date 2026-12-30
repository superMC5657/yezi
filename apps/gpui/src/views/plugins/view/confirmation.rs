use super::management::secondary;
use super::*;
use crate::components::status_icon;
use crate::i18n::t_args;
use crate::theme::FONT_WEIGHT_SEMIBOLD;
use crate::views::plugins::library;
use yezi_core::services::plugins::{Change, Field, ResultType};

fn change_key(change: &Change) -> &'static str {
    match change {
        Change::Api => "change_api",
        Change::Source => "change_source",
        Change::Commands => "change_commands",
        Change::Chat => "change_chat",
        Change::Content => "change_content",
        Change::Network => "change_network",
        Change::Forwarding => "change_forwarding",
        Change::Paid => "change_paid",
        Change::Settings => "change_settings",
        Change::Purpose => "change_purpose",
        Change::SelectionRange => "change_selection_range",
        Change::SelectionFields => "change_selection_fields",
    }
}

fn route(l: Locale, c: &Command) -> String {
    let result = match c.result {
        Some(ResultType::Text) => "result_text",
        Some(ResultType::Markdown) => "result_markdown",
        Some(ResultType::Table) => "result_table",
        None => "result_legacy",
    };
    format!("{} → {}", tr(l, command_page(c)), tr(l, result))
}

fn command_info(l: Locale, c: &Command) -> String {
    let mut output = format!("{} · {}", localized(l, &c.title, &c.title_en), route(l, c));
    if let Some(Input::Selection { min, max, fields }) = &c.input {
        let scope = t_args(
            l,
            if min == max {
                "plugins.catalog_fixed"
            } else {
                "plugins.catalog_range"
            },
            &[("min", &min.to_string()), ("max", &max.to_string())],
        );
        let list = std::iter::once(tr(l, "catalog_base"))
            .chain(fields.iter().map(|f| tr(l, field_label(f))))
            .collect::<Vec<_>>()
            .join(" · ");
        output.push_str(&format!("\n{scope}\n{} · {list}", tr(l, "catalog_summary")));
    }
    output
}

pub(super) fn field_label(field: &Field) -> &'static str {
    match field {
        Field::License => "license",
        Field::LatestVersion => "latest_version",
        Field::Platforms => "platforms",
    }
}

fn description(package: &Package, change: Change, l: Locale) -> String {
    let m = &package.manifest;
    let sep = if l == Locale::EnUs { ", " } else { "、" };
    let value = match change {
        Change::Source => source(l, package),
        Change::Api => format!("v{}", m.api),
        Change::Chat if m.provides_chat() => tr(l, "chat_provider"),
        Change::Chat if m.uses_chat() => tr(l, "chat_transfer"),
        Change::Chat => String::new(),
        Change::Commands => m
            .commands
            .iter()
            .map(|c| route(l, c))
            .collect::<Vec<_>>()
            .join(sep),
        Change::Content => m
            .permissions
            .content
            .iter()
            .map(|k| tr(l, kind(*k)))
            .collect::<Vec<_>>()
            .join(sep),
        Change::SelectionRange | Change::SelectionFields => m
            .commands
            .iter()
            .filter_map(|c| {
                let Some(Input::Selection { min, max, fields }) = &c.input else {
                    return None;
                };
                let text = if change == Change::SelectionRange {
                    if min == max {
                        min.to_string()
                    } else {
                        format!("{min}–{max}")
                    }
                } else if fields.is_empty() {
                    tr(l, "catalog_base")
                } else {
                    fields
                        .iter()
                        .map(|f| tr(l, field_label(f)))
                        .collect::<Vec<_>>()
                        .join(sep)
                };
                Some(if m.commands.len() == 1 {
                    text
                } else {
                    format!("{} · {text}", localized(l, &c.title, &c.title_en))
                })
            })
            .collect::<Vec<_>>()
            .join(" / "),
        Change::Network => network_access(package).join(sep),
        Change::Forwarding if m.forwarding => tr(l, "forward"),
        Change::Paid if m.paid => tr(l, "paid"),
        Change::Forwarding | Change::Paid => String::new(),
        Change::Purpose => localized(l, &m.purpose, &m.purpose_en).to_owned(),
        Change::Settings => m
            .settings
            .iter()
            .map(|s| localized(l, &s.title, &s.title_en))
            .collect::<Vec<_>>()
            .join(sep),
    };
    if value.is_empty() {
        tr(l, "none")
    } else {
        value
    }
}

#[test]
fn chat_upgrade_summary_identifies_the_data_transfer_and_the_provider() {
    use yezi_core::services::plugins::Manifest;
    for (bytes, key) in [
        (
            include_bytes!("../../../../../../plugins/translate/plugin.json").as_slice(),
            "chat_transfer",
        ),
        (
            include_bytes!("../../../../../../plugins/magpie/plugin.json").as_slice(),
            "chat_provider",
        ),
    ] {
        let package = Package {
            manifest: Manifest::parse(bytes).unwrap(),
            source: Source::Bundled,
            digest: "fixture".into(),
        };
        for locale in [Locale::ZhCn, Locale::EnUs] {
            assert_eq!(description(&package, Change::Chat, locale), tr(locale, key));
            assert_ne!(tr(locale, key), tr(locale, "none"));
        }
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
            .filter(|c| command.is_none_or(|id| c.id == id))
            .map(|c| command_info(l, c))
            .collect::<Vec<_>>()
            .join("\n"),
    )];
    if m.provides_chat() {
        facts = vec![(tr(l, "chat_provider"), "ai.chat".into())];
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
    let mut network = network_access(pkg);
    if m.permissions.endpoint.is_some() {
        network.push(tr(l, "endpoint_hint"));
    }
    if m.forwarding {
        network.push(tr(l, "forward"));
    }
    if m.paid {
        network.push(tr(l, "paid"));
    }
    if m.uses_chat() {
        network.push(tr(l, "chat_transfer"));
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
        .when(m.provides_chat(), |v| {
            v.debug_selector(|| "plugin-chat-provider".into())
        })
        .when(
            m.commands
                .iter()
                .any(|c| matches!(c.input, Some(Input::Selection { .. }))),
            |v| v.debug_selector(|| "plugin-selection-scope".into()),
        )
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

/// One problem with the last action, next to what it was about.
pub(super) fn problem(error: Error, market: bool, l: Locale, theme: &YeziTheme) -> gpui::Div {
    let key = if market {
        market::operation_error(error)
    } else {
        error_key(error)
    };
    div()
        .debug_selector(|| "plugin-operation-error".into())
        .text_size(theme.typography.base)
        .text_color(theme.palette.status_warning)
        .child(format!("{} · {error:?}", tr(l, key)))
}

/// Account, repository and command that a permit is bound to.
pub(super) fn context_line(p: &Prompt, source: Option<&Reference>, l: Locale) -> String {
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
    if let Some(r) = source {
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

/// A selection is confirmed every time, and so is a plugin still under development.
pub(super) fn needs_consent_each_time(p: &Prompt) -> bool {
    let development = |item: &Installed| item.package.source == Source::Development;
    !p.selection.is_empty()
        || development(&p.plugin)
        || p.chat_provider.as_ref().is_some_and(development)
}

/// Everything the user can check before a run.
pub(super) fn disclosure(p: &Prompt, l: Locale, cx: &App) -> gpui::Div {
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
        .when_some(p.chat_provider.as_ref(), |body, provider| {
            body.child(package_info(
                "chat-provider",
                l,
                &provider.package,
                Some(&provider.settings),
                None,
                cx,
            ))
        })
        .child(trust(l, theme))
        .child(secondary(
            theme,
            tr(
                l,
                if needs_consent_each_time(p) {
                    "authorized_once"
                } else {
                    "scope"
                },
            ),
        ))
}

impl PluginPanel {
    pub(super) fn permission_footer(
        &self,
        p: &Prompt,
        runtime: RuntimeState,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let permit = p.permit.clone();
        h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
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
            )
    }

    pub(in crate::views::plugins) fn review_dialog(
        &self,
        focus: FocusHandle,
        cx: &mut Context<Self>,
    ) -> Option<ModalShell> {
        let review = self.library.as_ref()?.review.as_ref()?;
        let snapshot = self.store.read(cx).plugins.clone()?;
        let l = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let p = &review.preview;
        let market = p.package.source == Source::Market;
        let body = v_flex()
            .w_full()
            .gap_3()
            .text_size(theme.typography.md)
            .text_color(theme.palette.text_primary)
            .when_some(self.error, |body, error| {
                body.child(problem(error, market, l, theme))
            })
            .when(review.committing, |body| {
                body.child(secondary(theme, tr(l, "busy")))
            })
            .child(self.preview(p, l, cx));
        Some(
            ModalShell::new("plugin-review")
                .size(ModalSize::Md)
                .when(p.current.is_some(), ModalShell::fill_height)
                .focus_handle(focus)
                .title(tr(
                    l,
                    if p.current.is_some() {
                        "review_update"
                    } else {
                        "install_title"
                    },
                ))
                .close_disabled(review.committing)
                .body(body)
                .footer(self.preview_footer(review, &snapshot, l, cx))
                .on_close(cx.listener(|this, _, _, cx| this.dismiss_review(cx))),
        )
    }

    fn preview(&self, p: &Preview, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let mut body = v_flex().gap_3();
        if let Some(current) = &p.current {
            let before = &current.package;
            let after = &p.package;
            let m = &after.manifest;
            let heading = h_flex()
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
                    format!("v{} → v{}", before.manifest.version, m.version),
                ));
            let mut summary = v_flex().gap_2().child(heading);
            if !p.changes.is_empty() {
                summary = summary.debug_selector(|| "plugin-changes".into()).child(
                    div()
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .child(tr(l, "permission_change")),
                );
                for field in &p.changes {
                    let old = description(before, *field, l);
                    let new = description(after, *field, l);
                    summary = summary.child(
                        h_flex()
                            .items_start()
                            .gap_3()
                            .child(
                                secondary(theme, tr(l, change_key(field)))
                                    .w(theme.space(if l == Locale::EnUs { 142. } else { 91. }))
                                    .flex_shrink_0(),
                            )
                            .child(div().flex_1().min_w_0().child(format!("{old} → {new}"))),
                    );
                }
            }
            body = body.child(summary.child(secondary(theme, tr(l, "grant_again"))));
        }
        let warn_first = p.current.is_some() || p.package.source == Source::Market;
        body = body
            .when(warn_first, |v| v.child(trust(l, theme)))
            .when(p.current.is_some(), |v| v.child(tr(l, "selected")))
            .child(info("preview", l, &p.package, Some(&p.settings), cx))
            .when(
                p.current.is_none() && p.package.source == Source::Market,
                |v| v.child(secondary(theme, tr(l, "market_no_grant"))),
            )
            .when(!warn_first, |v| v.child(trust(l, theme)));
        if let Some(current) = &p.current {
            body = body.child(tr(l, "current")).child(info(
                "current",
                l,
                &current.package,
                Some(&current.settings),
                cx,
            ));
        }
        body
    }

    fn preview_footer(
        &self,
        review: &library::Review,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let mut row = h_flex().w_full().gap_2().flex_wrap();
        let p = &review.preview;
        let committing = review.committing;
        if !committing
            && review
                .request
                .as_ref()
                .is_some_and(|r| !s.market.reviews.contains(r))
        {
            return row
                .debug_selector(|| "market-review-expired".into())
                .child(
                    secondary(YeziTheme::global(cx), tr(l, "expired"))
                        .min_w_0()
                        .flex_1(),
                )
                .child(
                    action(cx, "cancel-preview", tr(l, "back"), |this, cx| {
                        this.dismiss_review(cx)
                    })
                    .in_dialog(),
                );
        }
        let token = p.token.clone();
        if p.current.is_none() {
            row = row
                .child(settings_switch(
                    "plugin-start",
                    tr(l, "enable_install"),
                    self.enable_on_install,
                    committing,
                    YeziTheme::global(cx),
                    cx.listener(|this, checked: &bool, _, cx| {
                        this.enable_on_install = *checked;
                        cx.notify();
                    }),
                ))
                .child(tr(l, "enable_install"));
        }
        row.child(div().flex_1())
            .when(!committing, |row| {
                row.child(
                    action(cx, "cancel-preview", t(l, "common.cancel"), |this, cx| {
                        this.dismiss_review(cx)
                    })
                    .in_dialog(),
                )
            })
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
                .in_dialog()
                .disabled(committing),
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
