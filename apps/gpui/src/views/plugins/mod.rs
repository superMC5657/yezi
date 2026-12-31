//! The plugin page and the dialogs that run plugin commands. Both are drawn from one
//! controller, so a request has the same owner and the same cancellation everywhere.
mod catalog;
mod detail;
pub use detail::CatalogDetail;
mod library;
use library::Library;
mod result;
mod review;
pub use review::PluginReview;
mod saving;
use saving::{Exit, Saves};
mod text;
pub(crate) use text::{TextCommands, TextSource};
#[cfg(all(test, debug_assertions))]
pub(crate) mod tests;
mod view;
use result::{Choice, Output};
use yezi_core::services::plugins::{PublicApp, SelectionRow};

use crate::{
    app_runtime::{spawn_core, YeziGlobal},
    components::{selectable_text, ActionButton, CopyMark},
    i18n::{t, Locale},
    modals::{ModalShell, ModalSize},
    stores::{AppEvent, AppStore, OpenModal, PluginSetup},
    theme::YeziTheme,
};
use gpui::{
    div, prelude::*, px, App, Context, Entity, FocusHandle, Focusable, SharedString, Window,
};
use gpui_component::{
    h_flex,
    input::{InputEvent, InputState},
    v_flex,
};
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
    Builtin,
    Discover,
    Installed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Maintenance {
    Clean,
    Repair,
}

#[derive(Default)]
enum Page {
    #[default]
    List,
    Picker,
    ConfirmRuntime(Maintenance),
    Editor(Editor),
    Tools,
    Permission(Box<Prompt>),
    Output(Output),
}

// Separate from dynamic settings. A discovered list never constrains the typed model ID.
const MODEL_LIST: &str = "ai.models";

struct Editor {
    key_field: Option<Entity<InputState>>,
    id: String,
    /// The package this form belongs to.
    digest: String,
    /// What the form shows: the saved settings and the changes that are being saved.
    settings: Settings,
    fields: BTreeMap<String, Entity<InputState>>,
    options: BTreeMap<String, Vec<Choice>>,
}

pub struct PluginPanel {
    store: Entity<AppStore>,
    /// Set on the page only.
    library: Option<Library>,
    focus: FocusHandle,
    command_focus: FocusHandle,
    origin: Option<(String, String)>,
    focus_on_return: bool,
    /// Set when the dialog covers the text of an app.
    setup: Option<PluginSetup>,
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
    /// The runtime has failed and is not repaired yet.
    runtime_raised: bool,
    expanded_details: bool,
    saves: Saves,
    guide_setup: Option<Setup>,
    maintenance_error: Option<Error>,
    enable_on_install: bool,
    copied: CopyMark<()>,
    error: Option<Error>,
}

impl Focusable for PluginPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PluginPanel {
    pub(crate) fn setup(
        store: Entity<AppStore>,
        setup: PluginSetup,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut dialog = Self::build(store, cx);
        dialog.setup = Some(setup);
        dialog
    }

    fn build(store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        cx.on_release(|dialog, cx| {
            dialog.cancel(cx);
            dialog.release_downloads(cx);
        })
        .detach();
        cx.observe(&store, |this, store, cx| {
            if this.library.is_some() {
                this.sync_library(cx);
                return;
            }
            let snapshot = store.read(cx).plugins.clone();
            let top = store.read(cx).navigation.top_modal().cloned();
            let child = this.owns_child(top.as_ref(), cx);
            if !child && (this.child().is_some() || top != this.modal()) {
                this.reset(cx);
            } else if this.in_catalog()
                && matches!(this.page, Page::List)
                && !this.busy
                && !this.verified
                && this.error.is_none()
            {
                this.verify(cx);
            }
            if let (Some((id, generation)), Some(snap)) = (&this.generation, snapshot) {
                let saving = this.saves.running();
                if !snap
                    .plugins
                    .get(id)
                    .is_some_and(|p| p.enabled && (saving || &p.generation == generation))
                {
                    if matches!(this.setup, Some(PluginSetup::Plugin(_))) {
                        this.shut(cx);
                    } else {
                        this.reset(cx);
                    }
                }
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&store, |this, _, event: &AppEvent, cx| {
            if !matches!(event, AppEvent::OAuthChanged) {
                return;
            }
            if this.library.is_some() {
                this.stop_reading(cx);
            } else {
                this.reset(cx);
                this.verify(cx);
            }
        })
        .detach();
        Self {
            store,
            library: None,
            setup: None,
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
            runtime_raised: false,
            expanded_details: false,
            saves: Default::default(),
            guide_setup: None,
            maintenance_error: None,
            enable_on_install: false,
            copied: Default::default(),
            error: None,
        }
    }

    fn verify(&mut self, cx: &mut Context<Self>) {
        let Some(current) = self.catalog.as_ref().map(|c| c.current.clone()) else {
            return;
        };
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
                core.plugins
                    .dispatch(Action::CatalogContext { current })
                    .await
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
        self.saves.stay();
        self.page = Page::List;
        if let Some(session) = self.catalog.as_mut() {
            session.picker = None;
            session.result = None;
        }
        self.guide_setup = None;
        self.maintenance_error = None;
        self.error = None;
        cx.notify();
    }

    /// Closes the dialog after saving text that is still being typed. Only Esc drops that text.
    pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
        self.leave(Exit::Close, cx);
    }

    fn shut(&mut self, cx: &mut Context<Self>) {
        self.cancel(cx);
        let Some(modal) = self.modal() else {
            return;
        };
        self.store.update(cx, |s, cx| {
            if s.navigation.top_modal() == Some(&modal) {
                s.close_top_modal(cx);
            }
        });
    }

    fn can_cancel(&self) -> bool {
        self.busy && self.request.is_some()
    }

    fn dismiss_confirmation(&mut self, cx: &mut Context<Self>) {
        if matches!(self.page, Page::ConfirmRuntime(_)) {
            self.page = Page::List;
            cx.notify();
        }
    }

    fn submit(&mut self, mut action: Action, cx: &mut Context<Self>) {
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
        let saves = self.saves.settled();
        if let Some(library) = &mut self.library {
            library.begin(&action);
        }
        let mut option = None;
        match &action {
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
            Action::Remove { id, .. } => {
                self.saves.forget(id, None);
                self.generation = None;
                self.page = Page::List;
            }
            Action::Repair { request } => self.request = Some(request.clone()),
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
            async move {
                saves.await;
                if let Action::ProbeModels { id, generation, .. } = &mut action {
                    if let Some(p) = service.snapshot().plugins.get(id) {
                        generation.clone_from(&p.generation);
                    }
                }
                service.dispatch(action).await
            },
            move |this, res, cx| {
                if !this.accepts(epoch, cx) {
                    return;
                }
                this.busy = false;
                this.probing = false;
                if maintenance {
                    this.finish_maintenance(res);
                } else {
                    let command = matches!(this.page, Page::Permission(_)) && this.in_catalog();
                    this.receive(res, option);
                    if command {
                        this.arm_result_timer(cx);
                    }
                    this.sync_review(cx);
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn accepts(&self, epoch: u64, cx: &App) -> bool {
        (self.busy || self.probing)
            && self.epoch == epoch
            && (self.library.is_some()
                || self.store.read(cx).navigation.top_modal() == self.modal().as_ref())
    }

    fn finish_maintenance(&mut self, result: Result<Reply>) {
        self.request = None;
        self.maintenance_error = result.err();
    }

    fn receive(&mut self, res: Result<Reply>, option: Option<String>) {
        if let Some(key) = option {
            self.request = None;
            if let Page::Editor(editor) = &mut self.page {
                let models = key == MODEL_LIST;
                let error = if models {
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
                    .err()
                    // A save made while reading ends the read. Only the model list says so.
                    .filter(|error| models || *error != Error::Cancelled);
            }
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
        if !matches!(res, Ok(Reply::Prompt(_))) {
            self.request = None;
        }
        match res {
            Ok(Reply::Preview(p)) => {
                self.enable_on_install = false;
                if let Some(library) = &mut self.library {
                    library.review = Some(library::Review::local(p));
                }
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
                self.show_list();
                if let Some(library) = &mut self.library {
                    library.installed();
                }
                if self.library.is_some() || self.setup.is_some() {
                    self.guide_setup = Some(commit);
                }
            }
            Ok(Reply::Done) => {
                self.show_list();
                // A plugin without required settings is installed without a setup step.
                if let Some(library) = &mut self.library {
                    library.installed();
                }
            }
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
                if let Some(review) = self.library.as_mut().and_then(|l| l.review.as_mut()) {
                    review.committing = false;
                }
                self.error = Some(err);
                if self.in_catalog() && matches!(self.page, Page::Permission(_)) {
                    self.page = Page::Picker;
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

    /// The detail page keeps its form, because it may hold text that is not saved yet.
    fn show_list(&mut self) {
        if self.library.is_none() || !matches!(self.page, Page::Editor(_)) {
            self.page = Page::List;
        }
    }

    /// The plugin whose form is open, or an empty ID.
    fn editing(&self) -> &str {
        match &self.page {
            Page::Editor(edit) => &edit.id,
            _ => "",
        }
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
        // Reopened while a save is running, the form starts with the new value.
        let mut settings = p.settings.clone();
        settings.extend(self.saves.unfinished(&id));
        self.saves.forget(&id, None);
        let fields: BTreeMap<_, _> = p
            .package
            .manifest
            .settings
            .iter()
            .filter(|s| s.kind == SettingKind::Text)
            .map(|s| {
                let field = cx.new(|cx| {
                    let mut state = InputState::new(window, cx);
                    state.set_value(settings.get(&s.id).cloned().unwrap_or_default(), window, cx);
                    state
                });
                cx.observe(&field, |_, _, cx| cx.notify()).detach();
                let key = s.id.clone();
                cx.subscribe_in(&field, window, move |this, input, event, window, cx| {
                    this.follow_text(&key, input, event, window, cx)
                })
                .detach();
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
            .map(|_| cx.new(|cx| saving::key_field(p.has_api_key, window, cx)));
        if let Some(field) = &key_field {
            cx.observe(field, |_, _, cx| cx.notify()).detach();
            cx.subscribe_in(field, window, |this, input, event, window, cx| {
                if matches!(&this.page, Page::Editor(e) if e.key_field.as_ref() == Some(input)) {
                    this.follow_link(event, window, cx);
                }
            })
            .detach();
        }
        self.page = Page::Editor(Editor {
            key_field,
            id,
            digest: p.package.digest.clone(),
            settings,
            fields,
            options: BTreeMap::new(),
        });
        self.error = None;
        cx.notify();
    }
}
