use super::management::secondary;
use super::*;
use crate::components::{
    settings_row::{settings_note, settings_section, SettingsField, SettingsRow, SettingsSelect},
    status_icon,
};

impl Editor {
    fn api_key(&self, cx: &App) -> Option<yezi_core::services::plugins::ApiKey> {
        if self.clear_key {
            return Some(String::new().into());
        }
        let key = self.key_field.as_ref()?.read(cx).value().to_string();
        (!key.is_empty()).then(|| key.into())
    }

    fn values(&self, cx: &App) -> Settings {
        let mut settings = self.settings.clone();
        for (key, field) in &self.fields {
            settings.insert(key.clone(), field.read(cx).value().to_string());
        }
        settings
    }

    fn valid(&self, p: &Installed, cx: &App) -> bool {
        let m = &p.package.manifest;
        let draft = self.values(cx);
        m.api == 1
            || m.settings.iter().all(|s| {
                let value = draft.get(&s.id).map(String::as_str).unwrap_or_default();
                (!s.required || !value.trim().is_empty())
                    && (value.is_empty()
                        || self
                            .options
                            .get(&s.id)
                            .is_none_or(|choices| choices.iter().any(|v| v.value == value)))
            })
    }
}

impl PluginDialog {
    pub(super) fn editor(
        &self,
        p: &Installed,
        e: &Editor,
        runtime: RuntimeState,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let m = &p.package.manifest;
        let mut body = v_flex().gap_3().w_full();
        if self.busy {
            body = body.child(secondary(theme, tr(l, "busy")));
        }
        let mut rows = v_flex().w_full();
        if p.provider_missing {
            body = body.child(secondary(theme, tr(l, "provider_required")));
        }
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
                    self.busy,
                    theme,
                    cx.listener(move |this, checked: &bool, _, cx| {
                        if let Page::Editor(edit) = &mut this.page {
                            edit.settings.insert(key.clone(), checked.to_string());
                        }
                        cx.notify();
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
                    .control(SettingsField::new(field, title).disabled(self.busy));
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
                        if let Page::Editor(edit) = &mut this.page {
                            edit.settings.insert(key.clone(), next.clone());
                        }
                        cx.notify();
                    }),
                )
                .placeholder(placeholder)
                .disabled(self.busy || values.is_empty());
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
                            .disabled(self.busy)
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Page::Editor(edit) = &mut this.page {
                                        edit.settings.remove(&key);
                                    }
                                    cx.notify();
                                },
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
                        .disabled(self.busy || !p.can_read_options(runtime)),
                    );
                }
            }
            rows = rows.child(row);
        }
        if let Some(field) = &e.key_field {
            let title = tr(l, "api_key");
            rows = rows.child(
                SettingsRow::new(title.clone())
                    .hint(tr(
                        l,
                        if p.has_api_key {
                            "key_saved"
                        } else {
                            "key_optional"
                        },
                    ))
                    .control(SettingsField::new(field, title).disabled(self.busy || e.clear_key)),
            );
            if p.has_api_key {
                let label = tr(l, "clear_key");
                rows = rows.child(SettingsRow::new(label.clone()).control(settings_switch(
                    "plugin-clear-key",
                    label,
                    e.clear_key,
                    self.busy,
                    theme,
                    cx.listener(|this, checked: &bool, window, cx| {
                        if let Page::Editor(edit) = &mut this.page {
                            edit.clear_key = *checked;
                            if let Some(key) = &edit.key_field {
                                key.update(cx, |state, cx| state.set_value("", window, cx));
                            }
                        }
                        this.invalidate_models(cx);
                    }),
                )));
            }
        }
        if discover {
            rows = self.model_rows(rows, p, e, l, cx);
        }
        if p.provider_choice.is_some() || !m.settings.is_empty() {
            body = body.child(settings_section(
                "plugin-preferences",
                tr(l, "preferences"),
                false,
                theme,
                rows,
            ));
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
                h_flex().child(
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

    fn model_rows(
        &self,
        mut rows: gpui::Div,
        p: &Installed,
        e: &Editor,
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
        let can_probe = enabled
            && !self.busy
            && e.fields
                .get("endpoint")
                .is_some_and(|f| !f.read(cx).value().trim().is_empty());
        let generation = p.generation.clone();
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
            probe = probe.status(settings_note(tr(l, error_key(error)), theme));
        } else if let Some(key) = note {
            probe = probe.status(settings_note(tr(l, key), theme));
        }
        let control = if self.probing {
            action(cx, "cancel-models", t(l, "common.cancel"), |this, cx| {
                this.invalidate_models(cx)
            })
        } else {
            action(cx, "test-models", tr(l, "probe_models"), move |this, cx| {
                if let Page::Editor(edit) = &this.page {
                    let Some(endpoint) = edit.fields.get("endpoint") else {
                        return;
                    };
                    this.submit(
                        Action::ProbeModels {
                            id: edit.id.clone(),
                            generation: generation.clone(),
                            request: request_id(),
                            endpoint: endpoint.read(cx).value().to_string(),
                            api_key: edit.api_key(cx),
                        },
                        cx,
                    );
                }
            })
            .disabled(!can_probe)
            .icon(YeziIcon::RefreshCw)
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
                    }
                }),
            )
            .placeholder(tr(l, "choose"))
            .disabled(self.busy);
            rows = rows.child(
                SettingsRow::new(title)
                    .control(div().max_w(theme.space(220.)).min_w_0().child(select)),
            );
        }
        let title = localized(l, &setting.title, &setting.title_en).to_owned();
        rows.child(
            SettingsRow::new(title.clone())
                .hint(tr(l, "manual_model"))
                .control(SettingsField::new(field, title).disabled(self.busy)),
        )
    }

    pub(super) fn editor_footer(
        &self,
        p: &Installed,
        e: &Editor,
        market: &yezi_core::services::plugins::MarketInfo,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let id = e.id.clone();
        let mut buttons = h_flex().gap_2().w_full().flex_wrap().child(
            action(cx, "remove", tr(l, "remove"), move |this, cx| {
                this.invalidate_models(cx);
                this.page = Page::ConfirmRemove(id.clone())
            })
            .icon(YeziIcon::Trash2)
            .ghost()
            .disabled(self.busy),
        );
        if p.previous.is_some() && !market.rollback.contains_key(&e.id) {
            let id = e.id.clone();
            buttons = buttons.child(
                action(cx, "rollback", tr(l, "rollback"), move |this, cx| {
                    this.invalidate_models(cx);
                    this.page = Page::ConfirmRollback(id.clone())
                })
                .icon(YeziIcon::RotateCcw)
                .ghost()
                .disabled(self.busy),
            );
        }
        buttons = buttons.child(div().flex_1());
        if !self.busy || self.can_cancel() {
            buttons = buttons.child(
                action(cx, "cancel", t(l, "common.cancel"), |this, cx| {
                    if this.busy {
                        this.cancel_operation(cx)
                    } else {
                        this.reset(cx)
                    }
                })
                .in_dialog(),
            );
        }
        if p.provider_choice.is_some() || !p.package.manifest.settings.is_empty() {
            let generation = p.generation.clone();
            buttons = buttons.child(
                action(cx, "save", t(l, "common.save"), move |this, cx| {
                    if let Page::Editor(edit) = &this.page {
                        let id = edit.id.clone();
                        let settings = edit.values(cx);
                        let action = if edit.key_field.is_some() {
                            let api_key = edit.api_key(cx);
                            Action::ConfigureEndpoint {
                                id,
                                settings,
                                generation: generation.clone(),
                                api_key,
                            }
                        } else {
                            Action::Configure { id, settings }
                        };
                        this.submit(action, cx);
                    }
                })
                .primary()
                .in_dialog()
                .disabled(
                    self.busy
                        || !e.valid(p, cx)
                        || market.installed.get(&e.id).is_some_and(|r| r.blocked),
                ),
            );
        }
        buttons
    }
}
