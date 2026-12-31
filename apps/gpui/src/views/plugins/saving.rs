//! Settings are saved as soon as they change. Saves run one after another and outlive the form,
//! so leaving it never loses one. The API address and its key are the exception: they belong
//! together and are saved by the connect button.
use super::*;
use gpui::AnyWindowHandle;
use std::sync::Arc;
use tokio::sync::watch;
use yezi_core::services::plugins::ApiKey;

const ENDPOINT: &str = "endpoint";
/// Stands for a saved key. The key itself never reaches the form.
const KEY_PLACEHOLDER: &str = "••••••••";

/// A change on its way to the core.
struct Pending {
    serial: u64,
    id: String,
    key: String,
    value: String,
}

/// A change the core refused. It stays until the setting is saved, dropped or shown in a new form.
struct Refused {
    id: String,
    key: String,
    value: String,
    error: Error,
}

/// How a dialog leaves its form.
#[derive(Clone, Copy)]
pub(super) enum Exit {
    Close,
    /// To the page of the dialog that opened the form.
    Back,
}

pub(super) struct Saves {
    /// Number of the last save that was started.
    last: u64,
    /// Number of the last save that is finished.
    done: Arc<watch::Sender<u64>>,
    pending: Vec<Pending>,
    /// The connect button is saving the address and the key.
    linking: bool,
    refused: Vec<Refused>,
    /// The refused change that already kept the dialog open once.
    warned: Option<(String, String, String)>,
    /// The form that closes as soon as its changes are saved.
    leaving: Option<(String, Exit)>,
    /// The plugin whose settings were saved a moment ago.
    note: CopyMark<String>,
}

impl Default for Saves {
    fn default() -> Self {
        Self {
            last: 0,
            done: Arc::new(watch::channel(0).0),
            pending: Vec::new(),
            linking: false,
            refused: Vec::new(),
            warned: None,
            leaving: None,
            note: Default::default(),
        }
    }
}

impl Saves {
    /// Resolves when every save started so far is finished.
    pub(super) fn settled(&self) -> impl std::future::Future<Output = ()> + Send + 'static {
        let (last, mut done) = (self.last, self.done.subscribe());
        async move {
            let _ = done.wait_for(|n| *n >= last).await;
        }
    }

    /// The form then shows values that the snapshot does not have yet.
    pub(super) fn running(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(super) fn linking(&self) -> bool {
        self.linking
    }

    pub(super) fn just_saved(&self, id: &String) -> bool {
        self.note.is(id)
    }

    pub(super) fn error(&self, id: &str) -> Option<Error> {
        self.last_refused(id).map(|v| v.error)
    }

    fn last_refused(&self, id: &str) -> Option<&Refused> {
        self.refused.iter().rev().find(|v| v.id == id)
    }

    /// Drops the problems of one setting, or of the whole plugin.
    pub(super) fn forget(&mut self, id: &str, key: Option<&str>) {
        self.refused
            .retain(|v| v.id != id || key.is_some_and(|key| key != v.key));
    }

    /// The values of this plugin that are being saved, oldest first.
    pub(super) fn unfinished(&self, id: &str) -> Settings {
        self.pending
            .iter()
            .filter(|v| v.id == id)
            .map(|v| (v.key.clone(), v.value.clone()))
            .collect()
    }

    /// A refused change keeps the form open once, so the reason can be read.
    fn holds(&mut self, id: &str) -> bool {
        let mark = self
            .last_refused(id)
            .map(|v| (v.id.clone(), v.key.clone(), v.value.clone()));
        if mark.is_none() || mark == self.warned {
            return false;
        }
        self.warned = mark;
        true
    }

    pub(super) fn stay(&mut self) {
        self.leaving = None;
    }
}

impl Editor {
    pub(super) fn value(&self, key: &str) -> &str {
        self.settings.get(key).map(String::as_str).unwrap_or("")
    }

    /// The typed address without surrounding spaces.
    pub(super) fn address(&self, cx: &App) -> String {
        self.fields
            .get(ENDPOINT)
            .map(|field| field.read(cx).value().trim().to_owned())
            .unwrap_or_default()
    }

    fn typed_key(&self, cx: &App) -> Option<ApiKey> {
        let key = self.key_field.as_ref()?.read(cx).value().to_string();
        (!key.is_empty()).then(|| key.into())
    }

    /// The address or the key differs from what is saved.
    pub(super) fn relinks(&self, cx: &App) -> bool {
        self.typed_key(cx).is_some() || self.address(cx) != self.value(ENDPOINT)
    }

    /// Saved by the connect button instead of on its own.
    fn linked(&self, key: &str) -> bool {
        key == ENDPOINT && self.key_field.is_some()
    }
}

/// What follows a save of the address and the key.
struct Link {
    window: AnyWindowHandle,
    /// Set by the connect button. Clearing the key leaves a newly typed address alone.
    connect: bool,
}

impl PluginPanel {
    /// Shows the new value at once and saves it. A value that cannot be saved is taken back.
    pub(super) fn commit(&mut self, key: &str, value: String, cx: &mut Context<Self>) {
        let Page::Editor(edit) = &mut self.page else {
            return;
        };
        let id = edit.id.clone();
        if edit.value(key) == value {
            self.saves.forget(&id, Some(key));
            return;
        }
        edit.settings.insert(key.to_owned(), value.clone());
        self.save(id, key, value, None, None, cx);
        cx.notify();
    }

    /// Saves text that is typed but not saved, for when the user leaves the form.
    pub(super) fn flush(&mut self, cx: &mut Context<Self>) {
        let Page::Editor(edit) = &self.page else {
            return;
        };
        let typed: Vec<_> = edit
            .fields
            .iter()
            .filter(|(key, _)| !edit.linked(key))
            .map(|(key, field)| (key.clone(), field.read(cx).value().to_string()))
            .collect();
        for (key, value) in typed {
            self.commit(&key, value, cx);
        }
    }

    /// Leaves the form of a dialog once its changes are saved.
    pub(super) fn leave(&mut self, exit: Exit, cx: &mut Context<Self>) {
        self.flush(cx);
        let id = self.editing().to_owned();
        if self.saves.running() && !id.is_empty() {
            self.saves.leaving = Some((id, exit));
        } else {
            self.finish_leaving(&id, exit, cx);
        }
        cx.notify();
    }

    fn finish_leaving(&mut self, id: &str, exit: Exit, cx: &mut Context<Self>) {
        if self.editing() != id || self.saves.holds(id) {
            return;
        }
        match exit {
            Exit::Close => self.shut(cx),
            Exit::Back => self.reset(cx),
        }
    }

    /// Escape on the page: the focused field shows the saved value again.
    pub(super) fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Page::Editor(edit) = &self.page else {
            return;
        };
        let focused =
            |field: &Entity<InputState>| field.read(cx).focus_handle(cx).is_focused(window);
        let found = if let Some(field) = edit.key_field.as_ref().filter(|v| focused(v)) {
            Some((ENDPOINT.to_owned(), field.clone(), String::new()))
        } else {
            edit.fields
                .iter()
                .find(|(_, field)| focused(field))
                .map(|(key, field)| (key.clone(), field.clone(), edit.value(key).to_owned()))
        };
        let Some((key, field, saved)) = found else {
            return;
        };
        let (id, linked) = (edit.id.clone(), edit.linked(&key));
        if field.read(cx).value() == saved.as_str() {
            return;
        }
        field.update(cx, |state, cx| state.set_value(saved, window, cx));
        self.saves.forget(&id, Some(&key));
        if linked {
            self.invalidate_models(cx);
        }
        cx.notify();
    }

    /// Follows a new generation of the same package without losing what is typed.
    pub(super) fn renew(&mut self, p: &Installed, window: &mut Window, cx: &mut Context<Self>) {
        let Page::Editor(edit) = &mut self.page else {
            return;
        };
        for (key, field) in &edit.fields {
            let saved = p.settings.get(key).cloned().unwrap_or_default();
            let shown = edit.settings.get(key).map(String::as_str).unwrap_or("");
            let text = field.read(cx).value();
            if text == shown && text != saved.as_str() {
                field.update(cx, |state, cx| state.set_value(saved, window, cx));
            }
        }
        if let Some(field) = &edit.key_field {
            field.update(cx, |state, cx| {
                state.set_placeholder(key_placeholder(p.has_api_key), window, cx)
            });
        }
        edit.settings.clone_from(&p.settings);
        self.generation = Some((edit.id.clone(), p.generation.clone()));
    }

    /// Text is saved on blur or Enter. Text that could not be saved stays in the field.
    pub(super) fn follow_text(
        &mut self,
        key: &str,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Page::Editor(edit) = &self.page else {
            return;
        };
        if edit.fields.get(key) != Some(input) {
            return;
        }
        if edit.linked(key) {
            self.follow_link(event, window, cx);
        } else if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
            let value = input.read(cx).value().to_string();
            self.commit(key, value, cx);
        }
    }

    pub(super) fn follow_link(
        &mut self,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => self.invalidate_models(cx),
            InputEvent::PressEnter { .. } => self.link(window, cx),
            _ => {}
        }
    }

    /// Saves the address together with a newly typed key, then reads the models of that service.
    pub(super) fn link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Page::Editor(edit) = &self.page else {
            return;
        };
        let address = edit.address(cx);
        if self.busy || self.probing || self.saves.linking || address.is_empty() {
            return;
        }
        if !edit.relinks(cx) {
            self.probe(cx);
            return;
        }
        let (id, key) = (edit.id.clone(), edit.typed_key(cx));
        self.invalidate_models(cx);
        let link = Link {
            window: window.window_handle(),
            connect: true,
        };
        self.save(id, ENDPOINT, address, key, Some(link), cx);
    }

    pub(super) fn clear_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Page::Editor(edit) = &self.page else {
            return;
        };
        if self.saves.linking {
            return;
        }
        let (id, address) = (edit.id.clone(), edit.value(ENDPOINT).to_owned());
        self.invalidate_models(cx);
        let link = Link {
            window: window.window_handle(),
            connect: false,
        };
        let none = Some(String::new().into());
        self.save(id, ENDPOINT, address, none, Some(link), cx);
    }

    /// Reads the models with the saved address and key.
    fn probe(&mut self, cx: &mut Context<Self>) {
        let (Page::Editor(edit), Some((_, generation))) = (&self.page, &self.generation) else {
            return;
        };
        let active = self.store.read(cx).plugins.as_ref().is_some_and(|s| {
            s.plugins
                .get(&edit.id)
                .is_some_and(|p| p.enabled && p.paused.is_none())
        });
        if !active {
            return;
        }
        let action = Action::ProbeModels {
            id: edit.id.clone(),
            generation: generation.clone(),
            request: request_id(),
            endpoint: edit.value(ENDPOINT).to_owned(),
            api_key: None,
        };
        self.submit(action, cx);
    }

    /// Saves one setting and keeps the others. An empty API key clears the saved one.
    fn save(
        &mut self,
        id: String,
        key: &str,
        value: String,
        api_key: Option<ApiKey>,
        link: Option<Link>,
        cx: &mut Context<Self>,
    ) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let service = global.core.plugins.clone();
        let earlier = self.saves.settled();
        self.saves.last += 1;
        self.saves.linking |= link.is_some();
        let (serial, done) = (self.saves.last, self.saves.done.clone());
        let settings: Settings = [(key.to_owned(), value.clone())].into();
        self.saves.pending.push(Pending {
            serial,
            id: id.clone(),
            key: key.to_owned(),
            value,
        });
        let (target, with_key) = (id.clone(), link.is_some());
        spawn_core(
            cx,
            async move {
                earlier.await;
                let action = if with_key {
                    let plugins = service.snapshot().plugins;
                    Action::ConfigureEndpoint {
                        generation: plugins
                            .get(&target)
                            .map(|p| p.generation.clone())
                            .unwrap_or_default(),
                        id: target,
                        settings,
                        api_key,
                    }
                } else {
                    Action::Configure {
                        id: target,
                        settings,
                    }
                };
                let result = service.dispatch(action).await;
                done.send_replace(serial);
                (result.err(), service.snapshot())
            },
            move |this, (error, latest), cx| {
                let Some(at) = this.saves.pending.iter().position(|v| v.serial == serial) else {
                    return;
                };
                let Pending { key, value, .. } = this.saves.pending.remove(at);
                this.adopt(&id, latest, cx);
                this.saves.forget(&id, Some(&key));
                if link.is_some() {
                    this.saves.linking = false;
                }
                if let Some(error) = error {
                    this.saves.refused.push(Refused {
                        id,
                        key,
                        value,
                        error,
                    });
                } else {
                    if let Some(link) = link {
                        this.linked(&id, link, cx);
                    }
                    CopyMark::mark(this, |panel| Some(&mut panel.saves.note), id, cx);
                }
                if !this.saves.running() {
                    if let Some((id, exit)) = this.saves.leaving.take() {
                        this.finish_leaving(&id, exit, cx);
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// A save starts a new generation of the same installation, so the open form goes on with it.
    fn adopt(&mut self, id: &str, latest: Snapshot, cx: &mut Context<Self>) {
        if let (Page::Editor(edit), Some(p), false) =
            (&mut self.page, latest.plugins.get(id), self.saves.running())
        {
            if edit.id == id && edit.digest == p.package.digest {
                edit.settings.clone_from(&p.settings);
                self.generation = Some((id.to_owned(), p.generation.clone()));
            }
        }
        self.store
            .update(cx, |store, cx| store.show_plugins(latest, cx));
    }

    fn linked(&mut self, id: &str, link: Link, cx: &mut Context<Self>) {
        let Page::Editor(edit) = &self.page else {
            return;
        };
        if edit.id != id {
            return;
        }
        let saved = self.store.read(cx).plugins.as_ref();
        let has_key = saved.is_some_and(|s| s.plugins.get(id).is_some_and(|p| p.has_api_key));
        // The core completes the address, so the field shows what is saved instead of what was typed.
        let address = edit.value(ENDPOINT).to_owned();
        let (address_field, key_field) =
            (edit.fields.get(ENDPOINT).cloned(), edit.key_field.clone());
        let _ = link.window.update(cx, |_, window, cx| {
            if let Some(field) = address_field.filter(|_| link.connect) {
                field.update(cx, |state, cx| state.set_value(address, window, cx));
            }
            if let Some(field) = key_field {
                field.update(cx, |state, cx| {
                    state.set_value("", window, cx);
                    state.set_placeholder(key_placeholder(has_key), window, cx);
                });
            }
        });
        if link.connect {
            self.probe(cx);
        }
    }
}

fn key_placeholder(saved: bool) -> &'static str {
    if saved {
        KEY_PLACEHOLDER
    } else {
        ""
    }
}

/// The password field for a key, which only says whether one is saved.
pub(super) fn key_field(
    saved: bool,
    window: &mut Window,
    cx: &mut Context<InputState>,
) -> InputState {
    InputState::new(window, cx)
        .masked(true)
        .placeholder(key_placeholder(saved))
}
