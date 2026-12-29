mod discovery;
mod editor;
mod management;
mod market;
mod picker;
use super::*;
use crate::assets::YeziIcon;
use crate::components::settings_row::settings_switch;
use gpui_component::{button::Button, Sizable};

fn tr(locale: Locale, key: &str) -> String {
    t(locale, &format!("plugins.{key}")).to_owned()
}

fn network_access(pkg: &Package) -> Vec<String> {
    let permissions = &pkg.manifest.permissions;
    let mut names = permissions.network.clone();
    names.extend(
        permissions
            .services
            .iter()
            .map(|s| format!("{} · {}", s.service, s.host)),
    );
    if let Some(path) = &permissions.endpoint {
        names.push(format!("POST /{path}"));
    }
    if let Some(path) = &permissions.models_path {
        names.push(format!("GET /{path}"));
    }
    names
}

fn localized<'a>(locale: Locale, base: &'a str, en: &'a Option<String>) -> &'a str {
    if locale == Locale::EnUs {
        en.as_deref().unwrap_or(base)
    } else {
        base
    }
}

fn option_label<'a>(
    l: Locale,
    s: &'a yezi_core::services::plugins::Setting,
    value: &str,
) -> Option<&'a str> {
    s.option_labels
        .get(value)
        .map(|o| localized(l, &o.title, &o.title_en))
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
            Source::Market => "market",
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

mod confirmation;
use confirmation::info;

fn error_key(e: Error) -> &'static str {
    match e {
        Error::Bundle => "bundle_error",
        Error::Delisted => "market_withdrawn",
        Error::Revoked
        | Error::Unreviewed
        | Error::Signature
        | Error::History
        | Error::Incompatible => market::reason(e),
        Error::Busy => "queue_busy",
        Error::Storage => "provider_storage",
        Error::ModelsUnavailable => "models_unavailable",
        Error::InvalidEndpoint => "invalid_endpoint",
        Error::InvalidKey => "invalid_key",
        Error::ReplaceKey => "replace_key",
        Error::ProviderRequired => "provider_required",
        Error::ConfigurationRequired => "configuration_required",
        Error::ServiceUnavailable => "service_unavailable",
        Error::InvalidInput => "invalid_input",
        Error::InvalidOutput => "invalid_output",
        Error::RateLimited => "rate_limited",
        Error::GatewayAuth => "gateway_auth",
        Error::GatewayTimeout => "gateway_timeout",
        Error::Limit => "limit",
        Error::UnsupportedApi => "missing_api",
        Error::UnsupportedCapability => "missing_capability",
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
                let control = SharedString::from(format!("command-{id}-{command}"));
                let configure = !p.needs_configuration.is_empty();
                let selected = self
                    .origin
                    .as_ref()
                    .is_some_and(|(i, c)| *i == id && *c == command);
                let title = if configure {
                    format!("{} · {}", title, tr(l, "configure"))
                } else {
                    title
                };
                let button = ActionButton::new(control, title)
                    .disabled(!configure && s.runtime.state == RuntimeState::Unsupported)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let Some(reference) = this.source.clone() else {
                            return;
                        };
                        this.origin = Some((id.clone(), command.clone()));
                        this.focus_on_return = true;
                        window.focus(&this.focus, cx);
                        if configure {
                            this.edit(id.clone(), window, cx);
                        } else {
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
                        }
                    }));
                body = body.child(if selected {
                    button.track_focus(&self.command_focus)
                } else {
                    button
                });
            }
        }
        body
    }
}

impl Render for PluginDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.store.read(cx).plugins.clone();
        // A submitted button disappears while awaiting a reply. Keep Esc and Tab
        // inside this dialog on both the pending and completed pages.
        if self
            .catalog
            .as_mut()
            .is_some_and(|c| std::mem::take(&mut c.refocus))
            && self.store.read(cx).navigation.top_modal() == Some(&self.modal())
        {
            window.focus(&self.focus, cx);
        }
        if let (Some(s), Page::ConfirmRollback(id)) = (&snapshot, &self.page) {
            if !self.busy && s.market.rollback.contains_key(id) {
                self.edit(id.clone(), window, cx);
            }
        }
        if let (Some(s), Some(commit)) = (&snapshot, &self.guide_setup) {
            if s.revision >= commit.revision {
                let open = matches!(self.page, Page::List)
                    && s.plugins.get(&commit.id).is_some_and(|p| {
                        p.generation == commit.generation
                            && p.enabled
                            && !p.needs_configuration.is_empty()
                    });
                let id = commit.id.clone();
                self.guide_setup = None;
                if open {
                    self.edit(id, window, cx);
                }
            }
        }
        if self.manager() && self.market_search.is_none() && matches!(self.page, Page::List) {
            self.init_market_input(window, cx);
        }
        let l = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let mut body = v_flex()
            .w_full()
            .gap_3()
            .text_size(theme.typography.md)
            .text_color(theme.palette.text_primary);
        let home = self.manager() && matches!(self.page, Page::List | Page::ConfirmRuntime(_));
        let mut shell = ModalShell::new("plugins")
            .size(ModalSize::Md)
            .when(
                home || (self.in_catalog()
                    && matches!(
                        self.page,
                        Page::Picker | Page::Permission(_) | Page::Output(_)
                    ))
                    || matches!(&self.page, Page::Preview(p) if p.current.is_some()),
                ModalShell::fill_height,
            )
            .focus_handle(self.focus.clone());
        let mut heading = tr(
            l,
            match self.page {
                Page::Output(_) => "result",
                Page::Permission(_) if self.in_catalog() => "catalog_consent",
                Page::Permission(_) => "access",
                Page::Picker => "catalog_pick",
                Page::Editor(_) => "editor_title",
                Page::Tools if snapshot.as_ref().is_some_and(|s| s.development) => "tools",
                Page::Tools => "diagnostics",
                Page::Preview(ref p) if p.current.is_some() => "review_update",
                Page::Preview(_) => "install_title",
                _ if self.manager() => "manager",
                _ => "title",
            },
        );
        if let Some(ref s) = snapshot {
            if !self.busy {
                match &self.page {
                    Page::Output(_) if self.in_catalog() => {
                        shell = shell.footer(self.catalog_output_footer(l, cx));
                    }
                    Page::Picker => {
                        if let Some(p) = self.picker() {
                            heading =
                                localized(l, &p.command.title, &p.command.title_en).to_owned();
                            shell = shell
                                .icon(management::glyph(YeziIcon::Puzzle, false, theme))
                                .subtitle(tr(l, "catalog_local"))
                                .footer(self.catalog_footer(l, cx));
                        }
                    }
                    Page::Permission(p) => {
                        shell = shell
                            .icon(management::glyph(YeziIcon::Shield, false, theme))
                            .subtitle(self.permission_context(p, l))
                            .footer(self.permission_footer(p, s.runtime.state, l, cx));
                    }
                    Page::Preview(p) => shell = shell.footer(self.preview_footer(p, s, l, cx)),
                    _ => {}
                }
            }
            if let Page::Editor(e) = &self.page {
                if let Some(p) = s.plugins.get(&e.id) {
                    let m = &p.package.manifest;
                    heading = localized(l, &m.name, &m.name_en).to_owned();
                    let subtitle = [
                        m.publisher.clone(),
                        format!("v{}", m.version),
                        source(l, &p.package),
                    ]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                    shell = shell
                        .icon(management::glyph(
                            discovery::installed_icon(s, &e.id, &p.package),
                            false,
                            theme,
                        ))
                        .subtitle(subtitle)
                        .footer(self.editor_footer(p, e, &s.market, l, cx));
                    if let Some(reason) = s.market.rollback.get(&e.id) {
                        let label = if *reason == Error::Revoked {
                            "market_previous_revoked"
                        } else {
                            "market_previous_unavailable"
                        };
                        body = body.child(
                            management::secondary(theme, tr(l, label))
                                .text_color(theme.palette.status_warning)
                                .debug_selector(|| "market-rollback-blocked".into()),
                        );
                    }
                    if let Some(reason) = s.market.installed.get(&e.id) {
                        body = body.child(market::restriction(reason.reason, l, theme));
                    }
                }
            }
            if home {
                shell = shell.footer(self.runtime_footer(s, l, cx));
                if s.development && cfg!(debug_assertions) {
                    shell = shell.header_extra(
                        action(cx, "plugin-tools", tr(l, "tools"), |this, _| {
                            this.page = Page::Tools;
                        })
                        .ghost()
                        .icon(YeziIcon::Code2)
                        .disabled(self.busy),
                    );
                }
                if s.bundle_error {
                    body = body.child(
                        management::secondary(theme, tr(l, "bundle_error"))
                            .text_color(theme.palette.status_warning),
                    );
                }
                if !market::visible(s) && s.plugins.is_empty() && !self.busy {
                    body = body.flex_grow(1.).flex_shrink_0().justify_center();
                }
            } else if (self.manager() || matches!(self.page, Page::Editor(_))) && !self.busy {
                shell = shell.header_extra(
                    action(cx, "back", tr(l, "back"), |this, cx| this.reset(cx))
                        .ghost()
                        .icon(YeziIcon::ArrowLeft),
                );
            }
            if s.storage_error {
                body = body.child(tr(l, "storage_error"));
            }
            let show_runtime = (self.in_catalog() && matches!(self.page, Page::Permission(_))
                || self.source.is_some() && !matches!(self.page, Page::Output(_))
                || matches!(self.page, Page::Editor(_)))
                && s.runtime.state != RuntimeState::Ready;
            if show_runtime {
                body = body.child(management::runtime_details(s, l, None, cx));
            }
            if let Some(e) = self
                .error
                .filter(|e| !show_runtime || management::runtime_failure(s) != Some(*e))
            {
                body = body.child(
                    div()
                        .debug_selector(|| "plugin-operation-error".into())
                        .text_color(theme.palette.status_warning)
                        .child(format!(
                            "{} · {e:?}",
                            tr(
                                l,
                                if self.in_catalog()
                                    && matches!(
                                        e,
                                        Error::MissingEvidence
                                            | Error::Denied
                                            | Error::Identity
                                            | Error::Stale
                                            | Error::Expired
                                    )
                                {
                                    "catalog_failed"
                                } else if self.market_job == Some(MarketJob::Package) {
                                    market::operation_error(e)
                                } else {
                                    error_key(e)
                                }
                            )
                        )),
                );
            }
            if self.error == Some(Error::ProviderRequired) && !self.manager() && !self.busy {
                body = body.child(action(cx, "chat-setup", tr(l, "manage"), |this, cx| {
                    this.store.update(cx, |store, cx| {
                        store.open_modal(OpenModal::Plugins(None), cx)
                    });
                }));
            }
            if home && !s.market.downloads.is_empty() {
                body = body.child(self.transfers(s, l, cx));
            }
            if self.busy && self.market_job.is_some() && home {
                if s.market.downloads.is_empty() {
                    body = body.child(tr(
                        l,
                        if self.request.is_some() {
                            "market_download"
                        } else {
                            "market_refreshing"
                        },
                    ));
                    if self.can_cancel() {
                        body = body.child(action(cx, "cancel", tr(l, "market_cancel"), |d, cx| {
                            d.cancel_operation(cx)
                        }));
                    }
                }
            } else if self.busy && !matches!(self.page, Page::Editor(_)) {
                body = body.child(tr(l, "busy"));
                if self.source.is_some() {
                    body = body.child(tr(l, "cancel_note"));
                }
                if self.can_cancel() {
                    body = body.child(action(cx, "cancel", t(l, "common.cancel"), |this, cx| {
                        this.cancel_operation(cx)
                    }));
                }
            } else {
                let page = match &self.page {
                    Page::List | Page::ConfirmRuntime(_) => {
                        if let Some(r) = &self.source {
                            if self.focus_on_return {
                                self.focus_on_return = false;
                                let exists = self.verified
                                    && self.origin.as_ref().is_some_and(|(id, cmd)| {
                                        s.plugins.get(id).is_some_and(|p| {
                                            p.enabled
                                                && p.paused.is_none()
                                                && p.package.manifest.commands.iter().any(|c| {
                                                    &c.id == cmd && c.location == r.kind.location()
                                                })
                                        })
                                    });
                                window.focus(
                                    if exists {
                                        &self.command_focus
                                    } else {
                                        &self.focus
                                    },
                                    cx,
                                );
                            }
                            self.commands(s, r, l, cx)
                        } else if let Some(session) = &self.catalog {
                            shell = shell.subtitle(session.current.clone());
                            self.catalog_commands(s, l, window, cx)
                        } else {
                            self.management(s, l, cx)
                        }
                    }
                    Page::Picker => self.catalog_picker(l, cx),
                    Page::Preview(p) => self.preview(p, l, cx),
                    Page::Permission(p) => self.permission(p, l, cx),
                    Page::Editor(e) => s
                        .plugins
                        .get(&e.id)
                        .map(|p| self.editor(p, e, s.runtime.state, l, cx))
                        .unwrap_or_else(v_flex),
                    Page::Tools => self.tools(s, l, cx),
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
                                    .map(|pkg| info("previous", l, pkg, None, cx)),
                            )
                            .child(
                                action(cx, "rollback", tr(l, "rollback"), move |this, cx| {
                                    this.submit(Action::Rollback { id: id.clone() }, cx)
                                })
                                .warning(),
                            )
                    }
                    Page::Output(output) => v_flex()
                        .gap_2()
                        .child(
                            self.generation
                                .as_ref()
                                .and_then(|(id, _)| s.plugins.get(id))
                                .map(|p| {
                                    let m = &p.package.manifest;
                                    format!(
                                        "{} · {} · {} · {}",
                                        tr(l, "generated"),
                                        localized(l, &m.name, &m.name_en),
                                        source(l, &p.package),
                                        m.publisher
                                    )
                                })
                                .unwrap_or_else(|| tr(l, "generated")),
                        )
                        .child(output.body(l, self.result(), cx))
                        .when(!self.in_catalog(), |body| {
                            body.child(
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
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Page::Output(text) = &this.page {
                                            let text = text.copy_text(l);
                                            CopyMark::copy(this, |d| &mut d.copied, (), text, cx);
                                        }
                                    })),
                            )
                        }),
                };
                body = body.child(page);
                if self.source.is_some()
                    && !matches!(
                        self.page,
                        Page::List | Page::Editor(_) | Page::Permission(_)
                    )
                {
                    body = body.child(action(cx, "back", tr(l, "back"), |this, cx| this.reset(cx)));
                }
            }
        } else {
            body = body.child(tr(l, "busy"));
        }
        shell
            .title(heading)
            .close_disabled(self.committing_install())
            .body(body)
            .on_close(cx.listener(|this, _, _, cx| {
                if this.in_catalog() {
                    this.back_in_catalog(false, cx)
                } else {
                    this.close(cx)
                }
            }))
    }
}
