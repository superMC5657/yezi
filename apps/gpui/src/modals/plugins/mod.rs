//! User-owned permission prompts and local package management.
mod result;
#[cfg(all(test, debug_assertions))]
mod tests;
mod view;
use result::{Choice, Output};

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
    Access, Action, Error, Installed, Kind, Package, Preview, Prompt, Reference, Reply, Result,
    RuntimeState, SettingKind, Settings, Setup, Snapshot, Source,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Maintenance {
    Clean,
    Repair,
}

#[derive(Default)]
enum Page {
    #[default]
    List,
    ConfirmRuntime(Maintenance),
    Preview(Box<Preview>),
    Editor(Editor),
    ConfirmRemove(String),
    ConfirmRollback(String),
    Tools,
    Permission(Box<Prompt>),
    Output(Output),
}

struct Editor {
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
    verified: bool,
    page: Page,
    request: Option<String>,
    generation: Option<(String, String)>,
    epoch: u64,
    busy: bool,
    runtime_expanded: bool,
    expanded_details: bool,
    library: bool,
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
            if !matches!(
                store.read(cx).navigation.top_modal(),
                Some(OpenModal::Plugins(_))
            ) {
                this.cancel(cx);
                this.page = Page::List;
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
                if !snap.plugins.get(id).is_some_and(|p| {
                    (this.source.is_none() || p.enabled) && &p.generation == generation
                }) {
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
            runtime_expanded: false,
            expanded_details: false,
            library: false,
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
        let Some(reference) = self.source.clone() else {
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
                tokio::task::spawn_blocking(move || core.plugin_reference(reference))
                    .await
                    .map_err(|_| Error::Io)?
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
        self.generation = None;
        if let (Some(request), Some(g)) = (self.request.take(), YeziGlobal::try_global(cx)) {
            let plugins = g.core.plugins.clone();
            g.tokio.spawn(async move {
                let _ = plugins.dispatch(Action::Cancel { request }).await;
            });
        }
    }

    fn cancel_operation(&mut self, cx: &mut Context<Self>) {
        if matches!(self.page, Page::Editor(_)) {
            let generation = self.generation.take();
            self.cancel(cx);
            self.generation = generation;
            cx.notify();
        } else {
            self.reset(cx);
        }
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        self.cancel(cx);
        self.page = Page::List;
        self.guide_setup = None;
        self.maintenance_error = None;
        self.copied = Default::default();
        self.access = Access::Once;
        self.error = None;
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.cancel(cx);
        self.store.update(cx, |s, cx| {
            if matches!(s.navigation.top_modal(), Some(OpenModal::Plugins(_))) {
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

    fn submit(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.dismiss_confirmation(cx);
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.maintenance_error = None;
        let maintenance = matches!(action, Action::Repair { .. } | Action::Clean);
        let service = global.core.plugins.clone();
        let installing = matches!(&action, Action::Install { .. });
        let mut option = None;
        match &action {
            Action::Options { request, key, .. } => {
                self.request = Some(request.clone());
                option = Some(key.clone());
            }
            Action::Remove { .. } => {
                self.generation = None;
                self.page = Page::List;
            }
            Action::Repair { request } => self.request = Some(request.clone()),
            Action::Authorize { request, .. } => self.request = Some(request.clone()),
            _ => {}
        }
        self.epoch += 1;
        let epoch = self.epoch;
        self.busy = true;
        self.error = None;
        cx.notify();
        spawn_core(
            cx,
            async move { service.dispatch(action).await },
            move |this, res, cx| {
                if !this.accepts(epoch, cx) {
                    return;
                }
                this.busy = false;
                if maintenance {
                    this.finish_maintenance(res);
                } else {
                    if installing && res.is_ok() && this.source.is_none() {
                        this.library = true;
                    }
                    this.receive(res, option);
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn accepts(&self, epoch: u64, cx: &App) -> bool {
        self.busy
            && self.epoch == epoch
            && self.store.read(cx).navigation.top_modal()
                == Some(&OpenModal::Plugins(self.source.clone()))
    }

    fn finish_maintenance(&mut self, result: Result<Reply>) {
        self.request = None;
        self.maintenance_error = result.err();
    }

    fn receive(&mut self, res: Result<Reply>, option: Option<String>) {
        if !matches!(res, Ok(Reply::Prompt(_))) {
            self.request = None;
        }
        match res {
            Ok(Reply::Preview(p)) => {
                self.enable_on_install = false;
                self.page = Page::Preview(p);
            }
            Ok(Reply::Prompt(p)) => self.page = Page::Permission(p),
            Ok(Reply::Output(data)) => {
                if let Some(key) = option {
                    if let Page::Editor(editor) = &mut self.page {
                        if let Ok(values) = serde_json::from_value::<Vec<Choice>>(data) {
                            editor.options.insert(key, values);
                        } else {
                            self.error = Some(Error::Protocol)
                        }
                    }
                } else if let Ok(output) = serde_json::from_value(data) {
                    self.page = Page::Output(output);
                } else {
                    self.error = Some(Error::Protocol)
                }
            }
            Ok(Reply::Setup(commit)) => {
                self.page = Page::List;
                if self.source.is_none() {
                    self.library = true;
                    self.guide_setup = Some(commit);
                }
            }
            Ok(Reply::Done) => self.page = Page::List,
            Ok(Reply::Snapshot(_)) => {}
            Err(err) => {
                self.error = Some(err);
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

    fn edit(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = self.store.read(cx).plugins.clone() else {
            return;
        };
        let Some(p) = snapshot.plugins.get(&id) else {
            return;
        };
        let fields = p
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
        self.generation = Some((id.clone(), p.generation.clone()));
        self.expanded_details = false;
        self.page = Page::Editor(Editor {
            id,
            settings: p.settings.clone(),
            fields,
            options: BTreeMap::new(),
        });
        self.error = None;
        cx.notify();
    }
}
