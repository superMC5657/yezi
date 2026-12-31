//! The settings of one plugin, shared by its page and the settings dialog.
use super::management::secondary;
use super::page::section;
use super::*;
use crate::components::{
    settings_row::{settings_note, SettingsField, SettingsRow, SettingsSelect, INSET},
    status_icon,
};

impl PluginPanel {
    pub(super) fn editor(
        &self,
        p: &Installed,
        e: &Editor,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let m = &p.package.manifest;
        let mut body = v_flex().gap_3().w_full();
        if self.busy {
            body = body.child(secondary(theme, tr(l, "busy")));
        }
        if p.provider_missing {
            body = body.child(secondary(theme, tr(l, "provider_required")));
        }
        body = body.children(self.unsaved(&e.id, l, theme));
        if let Some(rows) = self.settings_rows(p, e, s, l, cx) {
            body = body.child(
                section(tr(l, "preferences"), self.saved_note(e, l), theme)
                    .child(div().mx(px(-INSET)).child(rows)),
            );
        }
        let scope = if m.provides_chat() {
            tr(l, "chat_provider")
        } else if m.permissions.content.is_empty() {
            tr(l, "selection")
        } else {
            m.permissions
                .content
                .iter()
                .map(|k| tr(l, kind(*k)))
                .collect::<Vec<_>>()
                .join(" · ")
        };
        let mut access = h_flex()
            .gap_2()
            .flex_wrap()
            .child(status_icon(
                YeziIcon::Shield,
                theme.space(16.),
                Some(theme.palette.text_secondary),
            ))
            .child(tr(l, "permission_summary"))
            .child(secondary(theme, scope));
        if p.grants.is_empty() {
            access = access
                .child(div().flex_1())
                .child(secondary(theme, tr(l, "no_grants")));
        } else {
            let id = e.id.clone();
            access = access.child(div().flex_1()).child(
                action(cx, "revoke", tr(l, "revoke"), move |this, cx| {
                    this.submit(Action::Revoke { id: id.clone() }, cx)
                })
                .ghost()
                .disabled(self.busy),
            );
        }
        let mut permissions = v_flex().gap_1().child(access);
        let mut notices = network_access(&p.package);
        if m.uses_chat() {
            notices.push(tr(l, "chat_transfer"));
        }
        if m.forwarding {
            notices.push(tr(l, "forward"));
        }
        if m.paid {
            notices.push(tr(l, "paid"));
        }
        if m.api == 2 && m.settings.iter().any(|s| s.kind == SettingKind::Dynamic) {
            notices.push(tr(l, "inspection"));
        }
        if !notices.is_empty() {
            permissions = permissions.child(secondary(theme, notices.join("  ·  ")));
        }
        for g in &p.grants {
            permissions = permissions.child(secondary(
                theme,
                format!(
                    "{} · {} · {} · {}",
                    g.account,
                    g.command,
                    tr(l, kind(g.kind)),
                    tr(l, duration(g.duration))
                ),
            ));
        }
        body.child(permissions)
            .child(
                h_flex().ml(theme.space(-8.)).child(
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
                ),
            )
            .when(self.expanded_details, |body| {
                body.child(
                    info("settings-info", l, &p.package, None, cx)
                        .debug_selector(|| "plugin-technical".into()),
                )
            })
    }

    /// One row per setting, shared by the detail page and the settings dialog.
    pub(super) fn settings_rows(
        &self,
        p: &Installed,
        e: &Editor,
        snapshot: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> Option<gpui::Div> {
        let m = &p.package.manifest;
        if p.provider_choice.is_none() && m.settings.is_empty() {
            return None;
        }
        let theme = YeziTheme::global(cx);
        let blocked = snapshot.market.installed.get(&e.id);
        let busy = self.busy || blocked.is_some_and(|r| r.blocked);
        let mut rows = v_flex().w_full();
        let discover = m.permissions.models_path.is_some();
        for (i, s) in p.provider_choice.iter().chain(&m.settings).enumerate() {
            if discover && s.id == "model" {
                continue;
            }
            let title = localized(l, &s.title, &s.title_en).to_owned();
            let mut row = SettingsRow::new(title.clone());
            if i == 0 {
                row = row.first();
            }
            let value = e.settings.get(&s.id).cloned().unwrap_or_default();
            let key = s.id.clone();
            let scope = div().id(SharedString::from(format!("setting-{key}")));
            if s.kind == SettingKind::Boolean {
                row = row.control(scope.child(settings_switch(
                    "plugin-toggle",
                    title,
                    value == "true",
                    busy,
                    theme,
                    cx.listener(move |this, checked: &bool, _, cx| {
                        this.commit(&key, checked.to_string(), cx)
                    }),
                )));
            } else if let Some(field) = e.fields.get(&s.id) {
                row = row
                    .hint(tr(
                        l,
                        if s.id == "endpoint" && m.permissions.endpoint.is_some() {
                            "endpoint_hint"
                        } else {
                            "no_secret"
                        },
                    ))
                    .control(SettingsField::new(field, title).disabled(busy));
                if s.required && field.read(cx).value().trim().is_empty() {
                    row = row.status(settings_note(tr(l, "required"), theme));
                }
            } else {
                let fixed: Vec<_> = s.options.iter().map(|v| Choice::plain(v)).collect();
                let loaded = e.options.get(&s.id);
                let values = loaded.unwrap_or(&fixed);
                let dynamic = s.kind == SettingKind::Dynamic;
                let note = if loaded.is_some_and(Vec::is_empty) {
                    Some("no_options")
                } else if dynamic
                    && !value.is_empty()
                    && !values.iter().any(|v| v.value == value)
                    && (loaded.is_some() || p.needs_configuration.contains(&s.id))
                {
                    Some("unavailable_option")
                } else if s.required && value.is_empty() {
                    Some("required")
                } else {
                    None
                };
                if let Some(note) = note {
                    row = row.status(settings_note(tr(l, note), theme));
                }
                let placeholder = if value.is_empty() {
                    tr(l, "choose")
                } else {
                    value.clone()
                };
                let select = SettingsSelect::new(
                    "plugin-choice",
                    title,
                    value.clone(),
                    values
                        .iter()
                        .map(|v| {
                            let label = option_label(l, s, &v.value)
                                .map(str::to_owned)
                                .unwrap_or_else(|| v.display());
                            (v.value.clone(), label.into(), None)
                        })
                        .collect(),
                    cx.listener(move |this, next: &String, _, cx| {
                        this.commit(&key, next.clone(), cx)
                    }),
                )
                .placeholder(placeholder)
                .disabled(busy || values.is_empty());
                row = row.control(scope.max_w(theme.space(220.)).min_w_0().child(select));
                if dynamic {
                    if m.api == 2 && !s.required && !value.is_empty() {
                        let key = s.id.clone();
                        row = row.icon_button(
                            ActionButton::icon_only(
                                SharedString::from(format!("clear-{key}")),
                                YeziIcon::X,
                                tr(l, "clear_choice"),
                            )
                            .disabled(busy)
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.commit(&key, String::new(), cx),
                            )),
                        );
                    }
                    let key = s.id.clone();
                    let id = e.id.clone();
                    row = row.control(
                        action(
                            cx,
                            SharedString::from(format!("load-{key}")),
                            tr(l, "options"),
                            move |this, cx| {
                                this.submit(
                                    Action::Options {
                                        id: id.clone(),
                                        key: key.clone(),
                                        locale: l.as_str().into(),
                                        request: request_id(),
                                    },
                                    cx,
                                );
                            },
                        )
                        .icon(YeziIcon::RefreshCw)
                        .disabled(busy || !p.can_read_options(snapshot.runtime.state)),
                    );
                }
            }
            rows = rows.child(row);
        }
        if let Some(field) = &e.key_field {
            let title = tr(l, "api_key");
            let hint = if p.has_api_key {
                "key_saved"
            } else {
                "key_optional"
            };
            let mut row = SettingsRow::new(title.clone())
                .hint(tr(l, hint))
                .control(SettingsField::new(field, title).disabled(busy));
            if p.has_api_key {
                row = row.icon_button(
                    ActionButton::icon_only("plugin-clear-key", YeziIcon::X, tr(l, "clear_key"))
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.clear_key(window, cx))),
                );
            }
            rows = rows.child(row);
        }
        if discover {
            rows = self.model_rows(rows, p, e, busy, l, cx);
        }
        Some(rows)
    }

    fn model_rows(
        &self,
        mut rows: gpui::Div,
        p: &Installed,
        e: &Editor,
        busy: bool,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let Some(field) = e.fields.get("model") else {
            return rows;
        };
        let Some(setting) = p.package.manifest.settings.iter().find(|f| f.id == "model") else {
            return rows;
        };
        let theme = YeziTheme::global(cx);
        let models = e.options.get(MODEL_LIST);
        let enabled = p.enabled && p.paused.is_none();
        let mut probe = SettingsRow::new(tr(l, "provider_connection")).hint(tr(l, "probe_hint"));
        let note = if !enabled {
            Some("probe_enable")
        } else if self.probing {
            Some("testing_models")
        } else {
            models.map(|list| {
                if list.is_empty() {
                    "models_empty"
                } else {
                    "models_loaded"
                }
            })
        };
        if let Some(error) = self.probe_error {
            let key = match error {
                Error::Cancelled => "probe_interrupted",
                error => error_key(error),
            };
            probe = probe.status(settings_note(tr(l, key), theme));
        } else if let Some(key) = note {
            probe = probe.status(settings_note(tr(l, key), theme));
        }
        let control = if self.probing {
            action(cx, "cancel-models", t(l, "common.cancel"), |this, cx| {
                this.invalidate_models(cx)
            })
        } else {
            // Connecting saves the address and the key first. Afterwards only the list is read.
            let relinks = e.relinks(cx);
            let connect = relinks || e.value("model").is_empty();
            let label = tr(l, if connect { "link" } else { "fetch_models" });
            ActionButton::new("test-models", label)
                .map(|button| {
                    if connect {
                        button.primary()
                    } else {
                        button.icon(YeziIcon::RefreshCw)
                    }
                })
                .disabled(
                    busy || self.saves.linking()
                        || e.address(cx).is_empty()
                        || !(relinks || enabled),
                )
                .on_click(cx.listener(|this, _, window, cx| this.link(window, cx)))
        };
        rows = rows.child(probe.control(control));
        if let Some(list) = models.filter(|list| !list.is_empty()) {
            let title = tr(l, "available_models");
            let select = SettingsSelect::new(
                "provider-models",
                title.clone(),
                field.read(cx).value().to_string(),
                list.iter()
                    .map(|model| (model.value.clone(), model.display().into(), None))
                    .collect(),
                cx.listener(|this, next: &String, window, cx| {
                    if let Page::Editor(edit) = &this.page {
                        if !edit
                            .options
                            .get(MODEL_LIST)
                            .is_some_and(|list| list.iter().any(|m| &m.value == next))
                        {
                            return;
                        }
                        if let Some(field) = edit.fields.get("model") {
                            field.update(cx, |state, cx| state.set_value(next.clone(), window, cx));
                        }
                        this.commit("model", next.clone(), cx);
                    }
                }),
            )
            .placeholder(tr(l, "choose"))
            .disabled(busy);
            rows = rows.child(
                SettingsRow::new(title)
                    .control(div().max_w(theme.space(220.)).min_w_0().child(select)),
            );
        }
        let title = localized(l, &setting.title, &setting.title_en).to_owned();
        rows.child(
            SettingsRow::new(title.clone())
                .hint(tr(l, "manual_model"))
                .control(SettingsField::new(field, title).disabled(busy)),
        )
    }

    pub(super) fn editor_footer(&self, l: Locale, cx: &Context<Self>) -> gpui::Div {
        h_flex()
            .gap_2()
            .w_full()
            .justify_end()
            .when(self.can_cancel(), |row| {
                row.child(
                    action(cx, "cancel", t(l, "common.cancel"), |this, cx| {
                        this.cancel_operation(cx)
                    })
                    .in_dialog(),
                )
            })
            .child(
                action(cx, "done", tr(l, "done"), |this, cx| {
                    let exit = if this.in_catalog() {
                        Exit::Back
                    } else {
                        Exit::Close
                    };
                    this.leave(exit, cx);
                })
                .primary()
                .in_dialog()
                .disabled(self.busy),
            )
    }

    /// Why the last change to this plugin's settings was not saved.
    pub(super) fn unsaved(&self, id: &str, l: Locale, theme: &YeziTheme) -> Option<gpui::Div> {
        let error = self.saves.error(id)?;
        Some(confirmation::problem(error, false, l, theme))
    }

    /// Says briefly that a change was saved. Settings apply at once, so there is no button to
    /// confirm them.
    pub(super) fn saved_note(&self, e: &Editor, l: Locale) -> Option<String> {
        self.saves.just_saved(&e.id).then(|| tr(l, "saved"))
    }
}
