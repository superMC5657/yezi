//! Plugin commands for a README or release notes. The confirmation and the result open above
//! the text, and the page that shows the text keeps owning it.
use super::*;
use crate::{
    components::markdown_view::MarkdownDocument,
    stores::{ViewFocus, ViewType},
};
use gpui::ScrollHandle;

/// The text on screen and where it came from.
#[derive(Clone)]
pub(crate) struct TextSource {
    pub app_id: String,
    pub kind: Kind,
    pub language: String,
    pub release_id: Option<String>,
    pub tag: Option<String>,
    pub text: MarkdownDocument,
}

impl TextSource {
    fn same(&self, other: &Self) -> bool {
        self.text.is_same(&other.text)
            && self.app_id == other.app_id
            && self.kind == other.kind
            && self.language == other.language
            && self.release_id == other.release_id
            && self.tag == other.tag
    }

    /// The digest is left out. It is computed away from the UI thread.
    fn reference(&self) -> Reference {
        Reference {
            app_id: self.app_id.clone(),
            kind: self.kind,
            language: self.language.clone(),
            digest: String::new(),
            release_id: self.release_id.clone(),
            tag: self.tag.clone(),
        }
    }
}

pub(super) enum Check {
    Idle,
    Running,
    Verified(Reference),
    Failed,
}

pub(super) enum Phase {
    Preparing,
    Confirm(Box<Prompt>),
    Running,
    Failed(Error),
    /// Only the result is shown.
    Done,
}

/// One command the user opened.
pub(super) struct Run {
    pub id: String,
    pub command: String,
    pub generation: String,
    pub phase: Phase,
    pub access: Access,
    pub expanded: bool,
    /// Stays on screen while the command runs again.
    pub output: Option<Output>,
    pub original: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Refocus {
    /// The command was just opened.
    Open,
    /// The control in use disappeared with the previous step.
    Step,
    /// Back to the command button.
    Button,
}

pub(crate) struct TextCommands {
    pub(super) store: Entity<AppStore>,
    pub(super) focus: FocusHandle,
    pub(super) button: FocusHandle,
    /// The command that `button` follows.
    pub(super) origin: Option<(String, String)>,
    pub(super) refocus: Option<Refocus>,
    pub(super) source: Option<TextSource>,
    pub(super) check: Check,
    pub(super) run: Option<Run>,
    pub(super) copied: CopyMark<()>,
    /// Limits the height of a result when the text itself scrolls inside a box.
    pub(super) max_height: Option<f32>,
    /// Scroll position of a text that scrolls inside a box. It outlives the text being hidden.
    pub(crate) scroll: ScrollHandle,
    pub(super) request: Option<String>,
    pub(super) epoch: u64,
}

impl TextCommands {
    pub(crate) fn new(store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, cx| this.cancel(cx)).detach();
        cx.observe(&store, |this, _, cx| this.follow(cx)).detach();
        cx.subscribe(&store, |this, _, event: &AppEvent, cx| {
            if matches!(event, AppEvent::OAuthChanged) {
                this.recheck(cx);
            }
        })
        .detach();
        Self {
            store,
            focus: cx.focus_handle(),
            button: cx.focus_handle().tab_stop(true),
            origin: None,
            refocus: None,
            source: None,
            check: Check::Idle,
            run: None,
            copied: Default::default(),
            max_height: None,
            scroll: ScrollHandle::new(),
            request: None,
            epoch: 0,
        }
    }

    pub(crate) fn max_height(mut self, height: f32) -> Self {
        self.max_height = Some(height);
        self
    }

    /// Whether a result is shown in place of the text.
    pub(crate) fn replaces(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(|run| !run.original && matches!(run.output, Some(Output::Markdown { .. })))
    }

    /// Follows the text on screen. Any other app, language or text drops the current run.
    pub(crate) fn show(&mut self, source: Option<TextSource>, cx: &mut Context<Self>) {
        let same = match (&self.source, &source) {
            (Some(a), Some(b)) => a.same(b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.source = source;
        self.origin = None;
        self.scroll = ScrollHandle::new();
        self.recheck(cx);
    }

    pub(super) fn recheck(&mut self, cx: &mut Context<Self>) {
        self.cancel(cx);
        self.run = None;
        self.check = Check::Idle;
        self.follow(cx);
        cx.notify();
    }

    /// Shows a finished command without running one.
    #[cfg(test)]
    pub(crate) fn show_result(&mut self, output: serde_json::Value, cx: &mut Context<Self>) {
        self.run = Some(Run {
            id: "sample.one".into(),
            command: "echo".into(),
            generation: "first".into(),
            phase: Phase::Running,
            access: Access::Once,
            expanded: false,
            output: None,
            original: false,
        });
        self.receive(self.epoch, Ok(Reply::Output(output)), cx);
    }

    #[cfg(test)]
    pub(crate) fn show_original(&mut self, original: bool, cx: &mut Context<Self>) {
        self.run.as_mut().unwrap().original = original;
        cx.notify();
    }

    fn snapshot(&self, cx: &App) -> Option<std::sync::Arc<Snapshot>> {
        self.store.read(cx).plugins.clone()
    }

    pub(super) fn available<'a>(
        &self,
        s: &'a Snapshot,
    ) -> Vec<(&'a String, &'a Installed, &'a Command)> {
        let Some(source) = &self.source else {
            return vec![];
        };
        s.plugins
            .iter()
            .filter(|(_, p)| p.enabled)
            .flat_map(|(id, p)| p.package.manifest.commands.iter().map(move |c| (id, p, c)))
            .filter(|(_, _, c)| c.location == source.kind.location())
            .collect()
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.snapshot(cx) else {
            return;
        };
        if let Some(run) = &self.run {
            let current = s
                .plugins
                .get(&run.id)
                .is_some_and(|p| p.enabled && p.generation == run.generation);
            if !current {
                self.cancel(cx);
                self.run = None;
            }
        }
        if matches!(self.check, Check::Idle) && !self.available(&s).is_empty() {
            self.verify(cx);
        }
        cx.notify();
    }

    /// Nothing is read or sent here. The core only confirms that the text is a public original.
    fn verify(&mut self, cx: &mut Context<Self>) {
        let (Some(source), Some(global)) = (self.source.clone(), YeziGlobal::try_global(cx)) else {
            return;
        };
        let core = global.core.clone();
        self.check = Check::Running;
        self.epoch += 1;
        let epoch = self.epoch;
        let mut reference = source.reference();
        let text = source.text.source().clone();
        spawn_core(
            cx,
            async move {
                tokio::task::spawn_blocking(move || {
                    reference.digest = yezi_core::sha256_digest_hex(text.as_bytes());
                    core.plugin_reference(reference)
                })
                .await
                .map_err(|_| Error::Io)?
            },
            move |this, result, cx| {
                if this.epoch == epoch {
                    this.check = result.map_or(Check::Failed, Check::Verified);
                    cx.notify();
                }
            },
        )
        .detach();
    }

    fn cancel(&mut self, cx: &App) {
        self.epoch += 1;
        if let (Some(request), Some(g)) = (self.request.take(), YeziGlobal::try_global(cx)) {
            let plugins = g.core.plugins.clone();
            g.tokio.spawn(async move {
                let _ = plugins.dispatch(Action::Cancel { request }).await;
            });
        }
    }

    pub(super) fn toggle(&mut self, id: String, command: String, cx: &mut Context<Self>) {
        let open = self
            .run
            .as_ref()
            .is_some_and(|run| run.id == id && run.command == command);
        if open {
            return self.close(cx);
        }
        let Some(p) = self.snapshot(cx).and_then(|s| s.plugins.get(&id).cloned()) else {
            return;
        };
        self.cancel(cx);
        self.origin = Some((id.clone(), command.clone()));
        if !p.needs_configuration.is_empty() {
            self.run = None;
            return self.set_up(PluginSetup::Plugin(id), cx);
        }
        self.run = Some(Run {
            id,
            command,
            generation: p.generation,
            phase: Phase::Preparing,
            access: Access::Once,
            expanded: false,
            output: None,
            original: false,
        });
        self.prepare(cx);
        self.refocus = Some(Refocus::Open);
    }

    /// Asks for a permit. The text is not delivered before the user runs the command.
    pub(super) fn prepare(&mut self, cx: &mut Context<Self>) {
        let Check::Verified(reference) = &self.check else {
            return;
        };
        let reference = reference.clone();
        self.cancel(cx);
        let Some(run) = &mut self.run else {
            return;
        };
        run.phase = Phase::Preparing;
        run.access = Access::Once;
        run.expanded = false;
        let request = request_id();
        let action = Action::Authorize {
            id: run.id.clone(),
            command: run.command.clone(),
            reference,
            locale: Locale::current(cx).as_str().into(),
            request: request.clone(),
        };
        self.request = Some(request);
        self.dispatch(action, cx);
    }

    pub(super) fn start(&mut self, permit: String, cx: &mut Context<Self>) {
        let Some(run) = &mut self.run else {
            return;
        };
        run.phase = Phase::Running;
        let access = run.access;
        self.dispatch(Action::Run { permit, access }, cx);
    }

    pub(super) fn resume(&mut self, id: String, cx: &mut Context<Self>) {
        self.dispatch(Action::Enable { id, enabled: true }, cx);
    }

    fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        self.refocus = Some(Refocus::Step);
        cx.notify();
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let service = global.core.plugins.clone();
        self.epoch += 1;
        let epoch = self.epoch;
        spawn_core(
            cx,
            async move { service.dispatch(action).await },
            move |this, result, cx| this.receive(epoch, result, cx),
        )
        .detach();
    }

    pub(super) fn receive(&mut self, epoch: u64, result: Result<Reply>, cx: &mut Context<Self>) {
        if self.epoch != epoch {
            return;
        }
        let Some(run) = &mut self.run else {
            return;
        };
        self.refocus = Some(Refocus::Step);
        let phase = match result {
            Ok(Reply::Prompt(prompt)) => Phase::Confirm(prompt),
            Ok(Reply::Output(data)) => {
                self.request = None;
                match serde_json::from_value(data) {
                    Ok(output) => {
                        run.output = Some(output);
                        run.original = false;
                        self.copied = Default::default();
                        Phase::Done
                    }
                    Err(_) => Phase::Failed(Error::Protocol),
                }
            }
            Ok(Reply::Done | Reply::Setup(_)) => return self.close(cx),
            Ok(_) => Phase::Failed(Error::Protocol),
            Err(error) => {
                self.request = None;
                Phase::Failed(error)
            }
        };
        run.phase = phase;
        cx.notify();
    }

    /// Drops the pending run. An earlier result stays.
    pub(super) fn dismiss(&mut self, cx: &mut Context<Self>) {
        let Some(run) = &mut self.run else {
            return;
        };
        if matches!(run.phase, Phase::Done) || run.output.is_none() {
            return self.close(cx);
        }
        run.phase = Phase::Done;
        self.cancel(cx);
        self.refocus = Some(Refocus::Step);
        cx.notify();
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        self.cancel(cx);
        self.run = None;
        self.refocus = Some(Refocus::Button);
        cx.notify();
    }

    /// Setup opens over the text, so closing it returns to the same place.
    pub(super) fn set_up(&mut self, setup: PluginSetup, cx: &mut Context<Self>) {
        if self.run.is_some() {
            self.close(cx);
        }
        self.store
            .update(cx, |s, cx| s.open_modal(OpenModal::PluginSetup(setup), cx));
    }

    pub(super) fn open_plugins(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.close_detail_modals(cx);
            s.navigation.view_focus = Some(ViewFocus::BuiltinPlugins);
            s.navigate(ViewType::Plugins, cx);
        });
    }
}
