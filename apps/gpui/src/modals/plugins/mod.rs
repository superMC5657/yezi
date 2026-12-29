//! User-owned permission prompts and local package management.
mod catalog;
mod detail;
pub use detail::CatalogDetail;
mod result;
#[cfg(all(test, debug_assertions))]
mod tests;
mod view;
use result::{Choice, Output};
use yezi_core::services::plugins::{PublicApp, SelectionRow};

use crate::{
    app_runtime::{spawn_core, YeziGlobal},
    components::{copy_icon, selectable_text, ActionButton, CopyMark},
    i18n::{t, Locale},
    modals::{ModalShell, ModalSize},
    stores::{AppEvent, AppStore, OpenModal},
    theme::YeziTheme,
};
use gpui::{div, prelude::*, App, Context, Entity, FocusHandle, Focusable, SharedString, Window};
use gpui_component::{h_flex, input::InputState, v_flex};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
};
use yezi_core::services::plugins::{
    Access, Action, CatalogEntry, CatalogPage, CatalogResult, Command, Error, Input, Installed,
    Kind, Package, Preview, Prompt, Reference, Reply, Result, RuntimeState, SettingKind, Settings,
    Setup, Snapshot, Source,
};

fn request_id() -> String {
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    format!("gpui-{}", SERIAL.fetch_add(1, Ordering::Relaxed))
}

pub(crate) fn has_commands(kind: Kind, cx: &App) -> bool {
    AppStore::try_global(cx).is_some_and(|store| {
        store.read(cx).plugins.as_ref().is_some_and(|s| {
            s.plugins.values().any(|p| {
                p.enabled
                    && p.paused.is_none()
                    && p.package
                        .manifest
                        .commands
                        .iter()
                        .any(|c| c.location == kind.location())
            })
        })
    })
}

pub(crate) fn has_catalog_commands(cx: &App) -> bool {
    AppStore::try_global(cx).is_some_and(|store| {
        store.read(cx).plugins.as_ref().is_some_and(|s| {
            s.plugins.values().any(|p| {
                p.enabled
                    && p.package
                        .manifest
                        .commands
                        .iter()
                        .any(|c| matches!(c.input, Some(Input::Selection { .. })))
            })
        })
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shelf {
    Discover,
    Installed,
    Updates,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Maintenance {
    Clean,
    Repair,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MarketJob {
    Refresh,
    Package,
}

#[derive(Default)]
enum Page {
    #[default]
    List,
    Picker,
    ConfirmRuntime(Maintenance),
    Preview(Box<Preview>),
    Editor(Editor),
    ConfirmRemove(String),
    ConfirmRollback(String),
    Tools,
    Permission(Box<Prompt>),
    Output(Output),
}

// Separate from dynamic settings. A discovered list never constrains the typed model ID.
const MODEL_LIST: &str = "ai.models";

struct Editor {
    key_field: Option<Entity<InputState>>,
    clear_key: bool,
    id: String,
    settings: Settings,
    fields: BTreeMap<String, Entity<InputState>>,
    options: BTreeMap<String, Vec<Choice>>,
}

pub struct PluginDialog {
    store: Entity<AppStore>,
    focus: FocusHandle,
    command_focus: FocusHandle,
    origin: Option<(String, String)>,
    focus_on_return: bool,
    source: Option<Reference>,
    catalog: Option<catalog::Catalog>,
    verified: bool,
    page: Page,
    request: Option<String>,
    generation: Option<(String, String)>,
    epoch: u64,
    busy: bool,
    probing: bool,
    probe_error: Option<Error>,
    runtime_expanded: bool,
    expanded_details: bool,
    shelf: Shelf,
    market_search: Option<Entity<InputState>>,
    market_job: Option<MarketJob>,
    guide_setup: Option<Setup>,
    maintenance_error: Option<Error>,
    enable_on_install: bool,
    access: Access,
    copied: CopyMark<()>,
    error: Option<Error>,
}

impl Focusable for PluginDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PluginDialog {
    pub(super) fn new(
        store: Entity<AppStore>,
        source: Option<Reference>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(|dialog, cx| dialog.cancel(cx)).detach();
        cx.observe(&store, |this, store, cx| {
            let snapshot = store.read(cx).plugins.clone();
            let top = store.read(cx).navigation.top_modal().cloned();
            let child = this.owns_child(top.as_ref(), cx);
            if !child && (this.child().is_some() || top.as_ref() != Some(&this.modal())) {
                this.reset(cx);
            } else if this.in_catalog()
                && matches!(this.page, Page::List)
                && !this.busy
                && !this.verified
                && this.error.is_none()
            {
                this.verify(cx);
            }
            if let (Page::ConfirmRuntime(action), Some(snap)) = (&this.page, &snapshot) {
                let r = &snap.runtime;
                if matches!(r.state, RuntimeState::Preparing | RuntimeState::Unsupported)
                    || (*action == Maintenance::Clean && r.disk == 0)
                    || (*action == Maintenance::Repair && r.state == RuntimeState::Missing)
                {
                    this.dismiss_confirmation(cx);
                }
            }
            if let (Some((id, generation)), Some(snap)) = (&this.generation, snapshot) {
                if !snap
                    .plugins
                    .get(id)
                    .is_some_and(|p| (this.manager() || p.enabled) && &p.generation == generation)
                {
                    this.reset(cx);
                }
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&store, |this, _, event: &AppEvent, cx| {
            if matches!(event, AppEvent::OAuthChanged) {
                this.reset(cx);
                this.verify(cx);
            }
        })
        .detach();
        let mut dialog = Self {
            store,
            source,
            catalog: None,
            focus: cx.focus_handle(),
            command_focus: cx.focus_handle().tab_stop(true),
            origin: None,
            focus_on_return: false,
            verified: false,
            page: Page::List,
            request: None,
            generation: None,
            epoch: 0,
            busy: false,
            probing: false,
            probe_error: None,
            runtime_expanded: false,
            expanded_details: false,
            shelf: Shelf::Discover,
            market_search: None,
            market_job: None,
            guide_setup: None,
            maintenance_error: None,
            enable_on_install: false,
            access: Access::Once,
            copied: Default::default(),
            error: None,
        };
        dialog.verify(cx);
        dialog
    }

    fn verify(&mut self, cx: &mut Context<Self>) {
        let reference = self.source.clone();
        let current = self.catalog.as_ref().map(|c| c.current.clone());
        if reference.is_none() && current.is_none() {
            return;
        }
        self.verified = false;
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = global.core.clone();
        self.busy = true;
        self.error = None;
        self.epoch += 1;
        let epoch = self.epoch;
        spawn_core(
            cx,
            async move {
                if let Some(current) = current {
                    core.plugins
                        .dispatch(Action::CatalogContext { current })
                        .await
                        .map(|_| ())
                } else {
                    tokio::task::spawn_blocking(move || {
                        core.plugin_reference(reference.ok_or(Error::MissingEvidence)?)
                    })
                    .await
                    .map_err(|_| Error::Io)?
                    .map(|_| ())
                }
            },
            move |this, result, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.verified = result.is_ok();
                this.error = result.err();
                this.busy = false;
                cx.notify();
            },
        )
        .detach();
    }

    fn cancel(&mut self, cx: &App) {
        self.epoch += 1;
        self.market_job = None;
        self.busy = false;
        self.probing = false;
        self.probe_error = None;
        self.generation = None;
        if let (Some(request), Some(g)) = (self.request.take(), YeziGlobal::try_global(cx)) {
            let plugins = g.core.plugins.clone();
            g.tokio.spawn(async move {
                let _ = plugins.dispatch(Action::Cancel { request }).await;
            });
        }
    }

    fn cancel_request(&mut self, cx: &App) {
        let generation = self.generation.take();
        self.cancel(cx);
        self.generation = generation;
    }

    fn cancel_operation(&mut self, cx: &mut Context<Self>) {
        if matches!(self.page, Page::Editor(_)) {
            self.cancel_request(cx);
            cx.notify();
        } else {
            self.reset(cx);
        }
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        self.dismiss_child(cx);
        self.cancel(cx);
        self.page = Page::List;
        if let Some(session) = self.catalog.as_mut() {
            session.picker = None;
            session.result = None;
        }
        self.guide_setup = None;
        self.maintenance_error = None;
        self.copied = Default::default();
        self.access = Access::Once;
        self.error = None;
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.cancel(cx);
        let modal = self.modal();
        self.store.update(cx, |s, cx| {
            if s.navigation.top_modal() == Some(&modal) {
                s.close_top_modal(cx);
            }
        });
    }

    pub(super) fn committing_install(&self) -> bool {
        self.busy && matches!(&self.page, Page::Preview(_))
    }

    fn can_cancel(&self) -> bool {
        self.busy && self.request.is_some() && !self.committing_install()
    }

    fn dismiss_confirmation(&mut self, cx: &mut Context<Self>) {
        if matches!(self.page, Page::ConfirmRuntime(_)) {
            self.page = Page::List;
            cx.notify();
        }
    }

    fn submit(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.probing {
            self.cancel_request(cx);
        }
        self.dismiss_confirmation(cx);
        if let Some(catalog) = self.catalog.as_mut() {
            catalog.refocus = matches!(action, Action::Select { .. } | Action::Run { .. });
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.maintenance_error = None;
        let maintenance = matches!(action, Action::Repair { .. } | Action::Clean);
        let service = global.core.plugins.clone();
        let installing = matches!(&action, Action::Install { .. });
        let show_installed = installing || matches!(&action, Action::Enable { enabled: true, .. });
        self.market_job = match &action {
            Action::RefreshMarket => Some(MarketJob::Refresh),
            Action::Download { .. } => Some(MarketJob::Package),
            Action::Install { .. } if matches!(&self.page, Page::Preview(p) if p.package.source == Source::Market) => {
                Some(MarketJob::Package)
            }
            _ => None,
        };
        let mut option = None;
        match &action {
            // The confirmation consumes the preview. It cannot cancel a committed install.
            Action::Install { .. } => self.request = None,
            Action::ProbeModels { request, .. } => {
                self.request = Some(request.clone());
                self.probing = true;
                self.probe_error = None;
                option = Some(MODEL_LIST.into());
                if let Page::Editor(edit) = &mut self.page {
                    edit.options.remove(MODEL_LIST);
                }
            }
            Action::Options { request, key, .. } => {
                self.request = Some(request.clone());
                option = Some(key.clone());
            }
            Action::Remove { .. } => {
                self.generation = None;
                self.page = Page::List;
            }
            Action::Repair { request } | Action::Download { request, .. } => {
                self.request = Some(request.clone())
            }
            Action::Authorize { request, .. } | Action::Select { request, .. } => {
                self.request = Some(request.clone())
            }
            _ => {}
        }
        self.epoch += 1;
        let epoch = self.epoch;
        self.busy = !self.probing;
        if self.busy {
            self.error = None;
            self.probe_error = None;
        }
        cx.notify();
        spawn_core(
            cx,
            async move { service.dispatch(action).await },
            move |this, res, cx| {
                if !this.accepts(epoch, cx) {
                    return;
                }
                this.busy = false;
                this.probing = false;
                if maintenance {
                    this.finish_maintenance(res);
                } else {
                    if show_installed && res.is_ok() && this.manager() {
                        this.shelf = Shelf::Installed;
                        this.market_search = None;
                    }
                    let command = matches!(this.page, Page::Permission(_)) && this.in_catalog();
                    this.receive(res, option);
                    if command {
                        this.arm_result_timer(cx);
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn accepts(&self, epoch: u64, cx: &App) -> bool {
        (self.busy || self.probing)
            && self.epoch == epoch
            && self.store.read(cx).navigation.top_modal() == Some(&self.modal())
    }

    fn finish_maintenance(&mut self, result: Result<Reply>) {
        self.request = None;
        self.maintenance_error = result.err();
    }

    fn receive(&mut self, res: Result<Reply>, option: Option<String>) {
        if let Some(key) = option {
            self.request = None;
            if let Page::Editor(editor) = &mut self.page {
                let error = if key == MODEL_LIST {
                    &mut self.probe_error
                } else {
                    &mut self.error
                };
                *error = res
                    .and_then(|reply| {
                        let Reply::Output(data) = reply else {
                            return Err(Error::Protocol);
                        };
                        let choices = serde_json::from_value(data).map_err(|_| Error::Protocol)?;
                        editor.options.insert(key, choices);
                        Ok(())
                    })
                    .err();
            }
            return;
        }
        if self.market_job == Some(MarketJob::Refresh) {
            // The market status carries refresh outcomes. Only a refused job has no snapshot.
            self.market_job = None;
            self.error = res.err().filter(|e| *e == Error::Busy);
            return;
        }
        if let Some(catalog) = self.catalog.as_mut() {
            catalog.refocus = !matches!(res, Ok(Reply::Catalog(_)));
        }
        if self.in_catalog() && matches!(self.page, Page::Permission(_)) {
            if let Ok(Reply::Selection(value)) = res {
                self.catalog_result(value);
                return;
            }
        }
        if !matches!(res, Ok(Reply::Prompt(_) | Reply::Preview(_))) {
            self.request = None;
        }
        match res {
            Ok(Reply::Preview(p)) => {
                self.enable_on_install = false;
                self.page = Page::Preview(p);
            }
            Ok(Reply::Prompt(p)) => self.page = Page::Permission(p),
            Ok(Reply::Output(data)) => {
                if let Ok(output) = serde_json::from_value(data) {
                    self.page = Page::Output(output);
                } else {
                    self.error = Some(Error::Protocol)
                }
            }
            Ok(Reply::Setup(commit)) => {
                self.page = Page::List;
                if self.manager() {
                    self.shelf = Shelf::Installed;
                    self.market_search = None;
                    self.guide_setup = Some(commit);
                }
            }
            Ok(Reply::Done) => self.page = Page::List,
            Ok(Reply::Catalog(page)) => {
                if let Some(p) = self.picker_mut() {
                    p.pinned = page.current.clone();
                    p.page = Some(page);
                    p.searching = false;
                }
            }
            Ok(Reply::Detail(_) | Reply::Selection(_)) => self.error = Some(Error::Protocol),
            Ok(Reply::Snapshot(_)) => {}
            Err(err) => {
                self.error = Some(err);
                if self.in_catalog() && matches!(self.page, Page::Permission(_)) {
                    self.page = Page::Picker;
                }
                if self.source.is_some() && !matches!(self.page, Page::Editor(_)) {
                    self.page = Page::List;
                    self.access = Access::Once;
                }
            }
        }
    }

    fn choose(&mut self, development: bool, cx: &mut Context<Self>) {
        self.dismiss_confirmation(cx);
        let prompt = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: !development,
            directories: development,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |weak, cx: &mut gpui::AsyncApp| {
            if let Ok(Ok(Some(paths))) = prompt.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = weak.update(cx, |this, cx| {
                        if development {
                            #[cfg(debug_assertions)]
                            this.submit(Action::Develop { path }, cx);
                        } else {
                            this.submit(Action::Preview { path }, cx);
                        }
                    });
                }
            }
        })
        .detach();
    }

    fn invalidate_models(&mut self, cx: &mut Context<Self>) {
        if let Page::Editor(edit) = &mut self.page {
            edit.options.remove(MODEL_LIST);
            if self.probing {
                self.cancel_request(cx);
            }
            self.probe_error = None;
            cx.notify();
        }
    }

    fn edit(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = self.store.read(cx).plugins.clone() else {
            return;
        };
        let Some(p) = snapshot.plugins.get(&id) else {
            return;
        };
        let fields: BTreeMap<_, _> = p
            .package
            .manifest
            .settings
            .iter()
            .filter(|s| s.kind == SettingKind::Text)
            .map(|s| {
                let field = cx.new(|cx| {
                    let mut state = InputState::new(window, cx);
                    state.set_value(
                        p.settings.get(&s.id).cloned().unwrap_or_default(),
                        window,
                        cx,
                    );
                    state
                });
                cx.observe(&field, |_, _, cx| cx.notify()).detach();
                (s.id.clone(), field)
            })
            .collect();
        self.probe_error = None;
        self.generation = Some((id.clone(), p.generation.clone()));
        self.expanded_details = false;
        let key_field = p
            .package
            .manifest
            .permissions
            .endpoint
            .as_ref()
            .map(|_| cx.new(|cx| InputState::new(window, cx).masked(true)));
        if p.package.manifest.permissions.models_path.is_some() {
            for field in fields.get("endpoint").into_iter().chain(key_field.as_ref()) {
                cx.subscribe_in(
                    field,
                    window,
                    |this, input, event: &gpui_component::input::InputEvent, _, cx| {
                        if !matches!(event, gpui_component::input::InputEvent::Change) {
                            return;
                        }
                        if let Page::Editor(edit) = &this.page {
                            if edit.fields.get("endpoint") == Some(&input)
                                || edit.key_field.as_ref() == Some(&input)
                            {
                                this.invalidate_models(cx);
                            }
                        }
                    },
                )
                .detach();
            }
        }
        self.page = Page::Editor(Editor {
            key_field,
            clear_key: false,
            id,
            settings: p.settings.clone(),
            fields,
            options: BTreeMap::new(),
        });
        self.error = None;
        cx.notify();
    }
}
