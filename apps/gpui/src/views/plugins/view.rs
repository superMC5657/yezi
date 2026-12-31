mod discovery;
mod editor;
mod inline;
mod management;
mod market;
mod overview;
mod page;
mod picker;
mod setup;
use super::*;
use crate::assets::YeziIcon;
use crate::components::{settings_row::settings_switch, PageHeader};
use crate::stores::ViewFocus;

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
    cx: &Context<PluginPanel>,
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    click: impl Fn(&mut PluginPanel, &mut Context<PluginPanel>) + 'static,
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

/// Locale key of the page where a command appears.
fn command_page(c: &Command) -> &'static str {
    match c.location.as_str() {
        "app.detail.actions" => "app_detail",
        "app.changelog.actions" => "changelog",
        _ => "readme",
    }
}

mod confirmation;
use confirmation::{context_line, disclosure, info};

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

impl Render for PluginPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.manager() {
            self.render_page(window, cx).into_any_element()
        } else {
            self.render_dialog(window, cx).into_any_element()
        }
    }
}

impl PluginPanel {
    fn render_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let l = Locale::current(cx);
        if self.store.read(cx).navigation.view_focus == Some(ViewFocus::BuiltinPlugins) {
            self.store
                .update(cx, |s, _| s.navigation.consume_view_focus());
            if self.detail().is_some() {
                self.close_detail(window, cx);
            }
            self.show_shelf(Shelf::Builtin, window, cx);
        }
        let snapshot = self.store.read(cx).plugins.clone();
        if let (Some(s), Some(commit)) = (&snapshot, &self.guide_setup) {
            if s.revision >= commit.revision {
                let open = s.plugins.get(&commit.id).is_some_and(|p| {
                    p.generation == commit.generation
                        && p.enabled
                        && !p.needs_configuration.is_empty()
                });
                let id = commit.id.clone();
                self.guide_setup = None;
                if open && self.detail() != Some(&id) {
                    self.open_detail(id, window, cx);
                }
            }
        }
        let body = match &snapshot {
            Some(s) => self.page_body(s, l, window, cx),
            None => v_flex()
                .child(PageHeader::new(tr(l, "title")))
                .child(tr(l, "busy")),
        };
        let theme = YeziTheme::global(cx);
        body.track_focus(&self.focus)
            .text_size(theme.typography.md)
            .text_color(theme.palette.text_primary)
    }

    fn render_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> ModalShell {
        let snapshot = self.store.read(cx).plugins.clone();
        if let Some(s) = &snapshot {
            self.follow_setup(s, window, cx);
        }
        // A submitted button disappears while awaiting a reply. Keep Esc and Tab
        // inside this dialog on both the pending and completed pages.
        if self
            .catalog
            .as_mut()
            .is_some_and(|c| std::mem::take(&mut c.refocus))
            && self.store.read(cx).navigation.top_modal() == self.modal().as_ref()
        {
            window.focus(&self.focus, cx);
        }
        let l = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let mut body = v_flex()
            .w_full()
            .gap_3()
            .text_size(theme.typography.md)
            .text_color(theme.palette.text_primary);
        let mut shell = ModalShell::new("plugins")
            .size(ModalSize::Md)
            .when(
                self.in_catalog()
                    && matches!(
                        self.page,
                        Page::Picker | Page::Permission(_) | Page::Output(_)
                    ),
                ModalShell::fill_height,
            )
            .focus_handle(self.focus.clone());
        let mut heading = tr(
            l,
            match self.page {
                Page::Output(_) => "result",
                Page::Permission(_) => "catalog_consent",
                Page::Picker => "catalog_pick",
                Page::Editor(_) => "editor_title",
                _ if self.setup.is_some() => "group_ai",
                _ => "title",
            },
        );
        if let Some(ref s) = snapshot {
            if !self.busy {
                match &self.page {
                    Page::Output(_) => {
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
                            .subtitle(context_line(p, None, l))
                            .footer(self.permission_footer(p, s.runtime.state, l, cx));
                    }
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
                        .icon(page::tile(&page::entry(s, &e.id), false, false, theme))
                        .subtitle(subtitle)
                        .footer(self.editor_footer(l, cx));
                    if let Some(reason) = s.market.installed.get(&e.id) {
                        body = body.child(market::restriction(reason.reason, l, theme));
                    }
                }
            }
            let can_go_back = self.setup != Some(PluginSetup::Plugin(self.editing().into()));
            if matches!(self.page, Page::Editor(_)) && !self.busy && can_go_back {
                shell = shell.header_extra(
                    action(cx, "back", tr(l, "back"), |this, cx| {
                        this.leave(Exit::Back, cx)
                    })
                    .ghost()
                    .icon(YeziIcon::ArrowLeft),
                );
            }
            if s.storage_error {
                body = body.child(tr(l, "storage_error"));
            }
            let show_runtime = matches!(self.page, Page::Permission(_) | Page::Editor(_))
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
                                } else {
                                    error_key(e)
                                }
                            )
                        )),
                );
            }
            if self.error == Some(Error::ProviderRequired) && !self.busy {
                body = body.child(action(cx, "chat-setup", tr(l, "connect"), |this, cx| {
                    this.store.update(cx, |store, cx| {
                        store.open_modal(OpenModal::PluginSetup(PluginSetup::Providers), cx)
                    });
                }));
            }
            if self.busy && !matches!(self.page, Page::Editor(_)) {
                body = body.child(tr(l, "busy"));
                if self.can_cancel() {
                    body = body.child(action(cx, "cancel", t(l, "common.cancel"), |this, cx| {
                        this.cancel_operation(cx)
                    }));
                }
            } else {
                let page = match &self.page {
                    Page::List | Page::ConfirmRuntime(_) | Page::Tools => {
                        if self.setup.is_some() {
                            self.setup_list(s, l, cx)
                        } else if let Some(session) = &self.catalog {
                            shell = shell.subtitle(session.current.clone());
                            self.catalog_commands(s, l, window, cx)
                        } else {
                            v_flex()
                        }
                    }
                    Page::Picker => self.catalog_picker(l, cx),
                    Page::Permission(p) => disclosure(p, l, cx),
                    Page::Editor(e) => s
                        .plugins
                        .get(&e.id)
                        .map(|p| self.editor(p, e, s, l, cx))
                        .unwrap_or_else(v_flex),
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
                        .child(output.body(l, self.result(), cx)),
                };
                body = body.child(page);
            }
        } else {
            body = body.child(tr(l, "busy"));
        }
        shell
            .title(heading)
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
