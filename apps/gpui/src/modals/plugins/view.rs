use super::*;
use crate::assets::YeziIcon;
use gpui_component::{button::Button, Sizable};

fn tr(locale: Locale, key: &str) -> String {
    t(locale, &format!("plugins.{key}")).to_owned()
}

fn localized<'a>(locale: Locale, base: &'a str, en: &'a Option<String>) -> &'a str {
    if locale == Locale::EnUs {
        en.as_deref().unwrap_or(base)
    } else {
        base
    }
}

fn action(
    cx: &Context<PluginDialog>,
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    click: impl Fn(&mut PluginDialog, &mut Context<PluginDialog>) + 'static,
) -> ActionButton {
    ActionButton::new(id, label).on_click(cx.listener(move |this, _, _, cx| {
        click(this, cx);
        cx.notify();
    }))
}

fn source(locale: Locale, pkg: &Package) -> String {
    tr(
        locale,
        match pkg.source {
            Source::Local => "local",
            Source::Bundled => "bundled",
            Source::Development => "development",
        },
    )
}

fn duration(access: Access) -> &'static str {
    match access {
        Access::Always => "always",
        Access::Session => "session",
        Access::Once => "once",
    }
}

fn kind(k: Kind) -> &'static str {
    match k {
        Kind::Readme => "readme",
        Kind::Changelog => "changelog",
    }
}

fn info(locale: Locale, pkg: &Package, settings: Option<&Settings>) -> String {
    let m = &pkg.manifest;
    let label = |s: &str| {
        if s.is_empty() {
            tr(locale, "none")
        } else {
            s.to_owned()
        }
    };
    let mut lines = vec![
        format!(
            "{} · {} · {} · {}",
            localized(locale, &m.name, &m.name_en),
            m.id,
            m.version,
            source(locale, pkg)
        ),
        format!("{} · {}", tr(locale, "publisher"), label(&m.publisher)),
        format!(
            "{} · {}",
            tr(locale, "commands"),
            m.commands
                .iter()
                .map(|c| localized(locale, &c.title, &c.title_en))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        format!(
            "{} · {}",
            tr(locale, "access"),
            m.permissions
                .content
                .iter()
                .map(|k| tr(locale, kind(*k)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        format!("{} · {}", tr(locale, "purpose"), label(&m.purpose)),
        format!(
            "{} · {}",
            tr(locale, "network"),
            label(&m.permissions.network.join(", "))
        ),
    ];
    if m.forwarding {
        lines.push(tr(locale, "forward"));
    }
    if m.paid {
        lines.push(tr(locale, "paid"));
    }
    for s in &m.settings {
        lines.push(format!(
            "{} · {} {}",
            localized(locale, &s.title, &s.title_en),
            settings.and_then(|v| v.get(&s.id)).unwrap_or(&s.default),
            s.options.join(" / ")
        ));
    }
    lines.push(format!("SHA-256 · {}", pkg.digest));
    lines.join("\n")
}

fn runtime(snapshot: &Snapshot, l: Locale) -> String {
    let r = &snapshot.runtime;
    let mib = |bytes: usize| format!("{:.1} MiB", bytes as f64 / 1048576.);
    let mut text = format!(
        "Bun {} · {} · {}\n{} · {} / {} · {} · {}",
        r.version,
        r.target,
        tr(l, r.state.as_str()),
        tr(l, "download"),
        mib(r.downloaded),
        mib(r.bytes),
        tr(l, "disk"),
        mib(r.disk)
    );
    if r.state != RuntimeState::Ready {
        text.push_str(&format!("\n{}", tr(l, "runtime")));
    }
    if let Some(e) = r.error {
        text.push_str(&format!("\n{} · {e:?}", tr(l, "runtime_error")));
    }
    text
}

fn error_key(e: Error) -> &'static str {
    match e {
        Error::Stale | Error::Expired | Error::Cancelled => "expired",
        Error::MissingEvidence | Error::Denied => "unverified",
        Error::Download | Error::Integrity | Error::Unsupported => "runtime_error",
        Error::Host
        | Error::Execution
        | Error::Protocol
        | Error::Timeout
        | Error::Load
        | Error::Paused => "fault",
        _ => "invalid",
    }
}

impl PluginDialog {
    fn management(&self, s: &Snapshot, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let mut buttons = h_flex().flex_wrap().gap_2().child(
            action(cx, "choose", tr(l, "preview"), |this, cx| {
                this.choose(false, cx)
            })
            .primary(),
        );
        #[cfg(debug_assertions)]
        if s.development {
            buttons = buttons.child(action(cx, "development", tr(l, "develop"), |this, cx| {
                this.choose(true, cx)
            }));
        }
        for name in &s.bundled {
            let n = name.clone();
            buttons = buttons.child(action(
                cx,
                SharedString::from(format!("bundled-{name}")),
                format!("{} · {name}", tr(l, "bundled")),
                move |this, cx| this.submit(Action::Bundled { name: n.clone() }, cx),
            ));
        }
        let mut body = v_flex().gap_3().child(buttons);
        if s.plugins.is_empty() {
            body = body.child(tr(l, "empty"));
        }
        for (id, p) in &s.plugins {
            if p.purge_pending {
                let key = id.clone();
                body = body.child(
                    action(
                        cx,
                        SharedString::from(format!("retry-purge-{id}")),
                        format!("{} · {}", id, tr(l, "retry_purge")),
                        move |this, cx| {
                            this.submit(
                                Action::Remove {
                                    id: key.clone(),
                                    purge: true,
                                },
                                cx,
                            )
                        },
                    )
                    .danger(),
                );
                continue;
            }
            let enable = !p.enabled || p.paused.is_some();
            let m = &p.package.manifest;
            let key = id.clone();
            let edit_key = id.clone();
            body = body.child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(format!(
                        "{} · {} · {} {}",
                        localized(l, &m.name, &m.name_en),
                        m.version,
                        source(l, &p.package),
                        p.paused.as_deref().unwrap_or("")
                    )))
                    .child(action(
                        cx,
                        SharedString::from(format!("toggle-{id}")),
                        tr(
                            l,
                            if p.paused.is_some() {
                                "resume"
                            } else if enable {
                                "enable"
                            } else {
                                "disable"
                            },
                        ),
                        move |this, cx| {
                            this.submit(
                                Action::Enable {
                                    id: key.clone(),
                                    enabled: enable,
                                },
                                cx,
                            )
                        },
                    ))
                    .child(
                        ActionButton::new(
                            SharedString::from(format!("edit-{id}")),
                            tr(l, "settings"),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| this.edit(edit_key.clone(), window, cx),
                        )),
                    ),
            );
        }
        body.child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .child(
                    action(cx, "repair", tr(l, "repair"), |this, cx| {
                        this.submit(
                            Action::Repair {
                                request: request_id(),
                            },
                            cx,
                        )
                    })
                    .disabled(s.runtime.state == RuntimeState::Unsupported),
                )
                .child(
                    action(cx, "clean", tr(l, "clean"), |this, _| {
                        this.page = Page::ConfirmClean
                    })
                    .disabled(s.runtime.disk == 0),
                )
                .child(
                    action(cx, "diagnostics", tr(l, "diagnostics"), |this, _| {
                        this.page = Page::Diagnostics
                    })
                    .disabled(s.diagnostics.is_empty()),
                ),
        )
    }

    fn commands(&self, s: &Snapshot, r: &Reference, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let mut body = v_flex().gap_2().child(format!(
            "{} · {} {}",
            r.app_id,
            tr(l, kind(r.kind)),
            r.language
        ));
        if !self.verified {
            return body.child(tr(l, "unverified")).child(action(
                cx,
                "retry",
                tr(l, "retry"),
                |this, cx| this.verify(cx),
            ));
        }
        for (id, p) in &s.plugins {
            if !p.enabled || p.paused.is_some() {
                continue;
            }
            let m = &p.package.manifest;
            for c in m
                .commands
                .iter()
                .filter(|c| c.location == r.kind.location())
            {
                let (id, command, generation) = (id.clone(), c.id.clone(), p.generation.clone());
                let title = format!(
                    "{} · {}",
                    localized(l, &m.name, &m.name_en),
                    localized(l, &c.title, &c.title_en)
                );
                body = body.child(
                    action(
                        cx,
                        SharedString::from(format!("command-{id}-{command}")),
                        title,
                        move |this, cx| {
                            let Some(reference) = this.source.clone() else {
                                return;
                            };
                            this.generation = Some((id.clone(), generation.clone()));
                            this.submit(
                                Action::Authorize {
                                    id: id.clone(),
                                    command: command.clone(),
                                    reference,
                                    locale: l.as_str().into(),
                                    request: request_id(),
                                },
                                cx,
                            );
                        },
                    )
                    .disabled(s.runtime.state == RuntimeState::Unsupported),
                );
            }
        }
        body
    }

    fn permission(&self, p: &Prompt, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let mut body = v_flex()
            .gap_2()
            .child(format!("{} · {} · {}", p.account, p.repo, p.command))
            .children(self.source.as_ref().map(|r| {
                format!(
                    "{} · {} {}",
                    tr(l, kind(r.kind)),
                    r.language,
                    r.tag.as_deref().unwrap_or("")
                )
            }))
            .child(selectable_text(
                "permission-details",
                info(l, &p.plugin.package, Some(&p.plugin.settings)),
            ))
            .child(tr(l, "scope"));
        if !p.granted && p.plugin.package.source != Source::Development {
            let mut buttons = h_flex().flex_wrap().gap_2();
            for access in [Access::Once, Access::Session, Access::Always] {
                let b = action(
                    cx,
                    duration(access),
                    tr(l, duration(access)),
                    move |this, _| this.access = access,
                );
                buttons = buttons.child(if self.access == access {
                    b.primary()
                } else {
                    b
                });
            }
            body = body.child(buttons);
        }
        let permit = p.permit.clone();
        body.child(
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
            .primary(),
        )
    }

    fn preview(&self, p: &Preview, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let mut body = v_flex().gap_2();
        if let Some(current) = &p.current {
            body = body.child(tr(l, "current")).child(selectable_text(
                "current",
                info(l, &current.package, Some(&current.settings)),
            ));
        }
        body = body
            .child(tr(l, "selected"))
            .child(selectable_text(
                "preview",
                info(l, &p.package, Some(&p.settings)),
            ))
            .child(tr(l, "trust_note"));
        let token = p.token.clone();
        let mut buttons = h_flex().flex_wrap().gap_2().child(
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
                            enable: false,
                        },
                        cx,
                    );
                },
            )
            .primary(),
        );
        if p.current.is_none() {
            let token = p.token.clone();
            buttons = buttons.child(action(
                cx,
                "install-enabled",
                format!("{} · {}", tr(l, "trust"), tr(l, "enable_install")),
                move |this, cx| {
                    this.submit(
                        Action::Install {
                            token: token.clone(),
                            enable: true,
                        },
                        cx,
                    );
                },
            ));
        }
        body.child(buttons)
    }

    fn editor(
        &self,
        p: &Installed,
        e: &Editor,
        runtime: RuntimeState,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let mut body = v_flex().gap_2().child(selectable_text(
            "settings-info",
            info(l, &p.package, Some(&p.settings)),
        ));
        if !p.package.manifest.settings.is_empty() {
            body = body.child(tr(l, "no_secret"));
        }
        for s in &p.package.manifest.settings {
            let mut row = h_flex()
                .gap_2()
                .flex_wrap()
                .child(localized(l, &s.title, &s.title_en).to_owned());
            if let Some(field) = e.fields.get(&s.id) {
                row = row.child(div().flex_1().min_w_0().child(Input::new(field)));
            } else {
                let values = e.options.get(&s.id).unwrap_or(&s.options);
                for (index, v) in values.iter().enumerate() {
                    let value = v.clone();
                    let key = s.id.clone();
                    let button = action(
                        cx,
                        SharedString::from(format!("opt-{key}-{index}")),
                        value.clone(),
                        move |this, _| {
                            if let Page::Editor(edit) = &mut this.page {
                                edit.settings.insert(key.clone(), value.clone());
                            }
                        },
                    );
                    row = row.child(if e.settings.get(&s.id) == Some(v) {
                        button.primary()
                    } else {
                        button
                    });
                }
                if s.kind == SettingKind::Dynamic {
                    let key = s.id.clone();
                    let id = e.id.clone();
                    row = row.child(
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
                        .disabled(!p.can_read_options(runtime)),
                    );
                }
            }
            body = body.child(row);
        }
        let mut buttons = h_flex().gap_2().flex_wrap();
        if !p.package.manifest.settings.is_empty() {
            buttons = buttons.child(
                action(cx, "save", t(l, "common.save"), |this, cx| {
                    if let Page::Editor(edit) = &this.page {
                        let mut settings = edit.settings.clone();
                        for (key, field) in &edit.fields {
                            settings.insert(key.clone(), field.read(cx).value().to_string());
                        }
                        this.submit(
                            Action::Configure {
                                id: edit.id.clone(),
                                settings,
                            },
                            cx,
                        );
                    }
                })
                .primary(),
            );
        }
        for g in &p.grants {
            body = body.child(format!(
                "{} · {} · {} · {}",
                g.account,
                g.command,
                tr(l, kind(g.kind)),
                tr(l, duration(g.duration))
            ));
        }
        let id = e.id.clone();
        buttons = buttons.child(action(cx, "revoke", tr(l, "revoke"), move |this, cx| {
            this.submit(Action::Revoke { id: id.clone() }, cx)
        }));
        if p.previous.is_some() {
            let id = e.id.clone();
            buttons = buttons.child(action(cx, "rollback", tr(l, "rollback"), move |this, _| {
                this.page = Page::ConfirmRollback(id.clone())
            }));
        }
        let id = e.id.clone();
        body.child(
            buttons.child(
                action(cx, "remove", tr(l, "remove"), move |this, _| {
                    this.page = Page::ConfirmRemove(id.clone())
                })
                .danger(),
            ),
        )
    }
}

impl Render for PluginDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let mut body = v_flex()
            .w_full()
            .gap_3()
            .text_size(theme.typography.md)
            .text_color(theme.palette.text_primary);
        let snapshot = self.store.read(cx).plugins.clone();
        if let Some(s) = snapshot {
            if s.storage_error {
                body = body.child(tr(l, "storage_error"));
            }
            if !matches!(self.page, Page::Output(_)) {
                body = body.child(runtime(&s, l));
            }
            if let Some(e) = self.error {
                body = body.child(
                    div()
                        .text_color(theme.palette.status_warning)
                        .child(format!("{} · {e:?}", tr(l, error_key(e)))),
                );
            }
            if self.busy {
                body = body.child(tr(l, "busy"));
                if self.source.is_some() {
                    body = body.child(tr(l, "cancel_note"));
                }
                if self.can_cancel() {
                    body = body.child(action(cx, "cancel", t(l, "common.cancel"), |this, cx| {
                        this.reset(cx)
                    }));
                }
            } else {
                let page = match &self.page {
                    Page::List => {
                        if let Some(r) = &self.source {
                            self.commands(&s, r, l, cx)
                        } else {
                            self.management(&s, l, cx)
                        }
                    }
                    Page::Preview(p) => self.preview(p, l, cx),
                    Page::Permission(p) => self.permission(p, l, cx),
                    Page::Editor(e) => s
                        .plugins
                        .get(&e.id)
                        .map(|p| self.editor(p, e, s.runtime.state, l, cx))
                        .unwrap_or_else(v_flex),
                    Page::ConfirmClean => v_flex().gap_2().child(tr(l, "clean_note")).child(
                        action(cx, "clean-now", tr(l, "clean"), |this, cx| {
                            this.submit(Action::Clean, cx)
                        })
                        .danger(),
                    ),
                    Page::ConfirmRemove(id) => {
                        let mut row = h_flex().gap_2().flex_wrap();
                        for purge in [false, true] {
                            let id = id.clone();
                            let key = if purge { "purge" } else { "remove" };
                            row = row.child(
                                action(cx, key, tr(l, key), move |this, cx| {
                                    this.submit(
                                        Action::Remove {
                                            id: id.clone(),
                                            purge,
                                        },
                                        cx,
                                    )
                                })
                                .danger(),
                            );
                        }
                        v_flex()
                            .gap_2()
                            .child(id.clone())
                            .child(tr(l, "remove_note"))
                            .child(row)
                    }
                    Page::ConfirmRollback(id) => {
                        let id = id.clone();
                        v_flex()
                            .gap_2()
                            .children(
                                s.plugins
                                    .get(&id)
                                    .and_then(|p| p.previous.as_ref())
                                    .map(|pkg| selectable_text("previous", info(l, pkg, None))),
                            )
                            .child(
                                action(cx, "rollback", tr(l, "rollback"), move |this, cx| {
                                    this.submit(Action::Rollback { id: id.clone() }, cx)
                                })
                                .warning(),
                            )
                    }
                    Page::Output(text) => v_flex()
                        .gap_2()
                        .child(selectable_text("output", text))
                        .child(
                            Button::new("copy")
                                .small()
                                .icon(copy_icon(
                                    self.copied.is(&()),
                                    YeziIcon::Copy,
                                    gpui::px(13.),
                                    cx,
                                ))
                                .label(tr(l, "copy"))
                                .accessibility_label(tr(
                                    l,
                                    if self.copied.is(&()) {
                                        "copied"
                                    } else {
                                        "copy"
                                    },
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Page::Output(text) = &this.page {
                                        let text = text.clone();
                                        CopyMark::copy(this, |d| &mut d.copied, (), text, cx);
                                    }
                                })),
                        ),
                    Page::Diagnostics => v_flex().gap_2().children(s.diagnostics.iter().map(|d| {
                        format!(
                            "{} · {} · {} · {} ms · {:?}",
                            d.id, d.version, d.phase, d.elapsed_ms, d.error
                        )
                    })),
                };
                body = body.child(page);
                if !matches!(self.page, Page::List) {
                    body = body.child(action(cx, "back", tr(l, "back"), |this, cx| this.reset(cx)));
                }
            }
        } else {
            body = body.child(tr(l, "busy"));
        }
        ModalShell::new("plugins")
            .size(ModalSize::Md)
            .fill_height()
            .focus_handle(self.focus.clone())
            .title(tr(
                l,
                match self.page {
                    Page::Output(_) => "result",
                    Page::Permission(_) => "access",
                    _ => "title",
                },
            ))
            .body(body)
            .on_close(cx.listener(|this, _, _, cx| this.close(cx)))
    }
}
