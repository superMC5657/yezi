use crate::{
    app_runtime::{spawn_core, YeziGlobal},
    components::InlineNotice,
    i18n::{t, Locale},
    modals::{ModalShell, ModalSize},
    stores::{AppStore, OpenModal},
    theme::{NoticeTone, YeziTheme},
};
use gpui::{div, prelude::*, px, App, Context, Entity, FocusHandle, Focusable, Window};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex, Disableable as _, Sizable as _,
};
use yezi_core::services::{LifecycleAction, ToolOptions};

pub struct ToolOptionsDialog {
    store: Entity<AppStore>,
    id: String,
    name: String,
    focus: FocusHandle,
    cwd: Entity<InputState>,
    options: Option<ToolOptions>,
    error: Option<String>,
    launch_error: bool,
    pub(super) busy: bool,
}

impl Focusable for ToolOptionsDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ToolOptionsDialog {
    pub(super) fn new(
        store: Entity<AppStore>,
        id: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if let Some(global) = YeziGlobal::try_global(cx) {
            let core = global.core.clone();
            let source = id.clone();
            spawn_core(
                cx,
                async move { core.installer().tool_options(&source).await },
                |this, result, cx| {
                    match result {
                        Ok(options) => this.options = Some(options),
                        Err(e) => this.error = Some(e.to_string()),
                    }
                    cx.notify();
                },
            )
            .detach();
        }
        let cwd = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&cwd, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) && this.launch_error {
                this.error = None;
                this.launch_error = false;
                cx.notify();
            }
        })
        .detach();
        Self {
            store,
            id,
            name,
            focus: cx.focus_handle(),
            cwd,
            launch_error: false,
            options: None,
            error: None,
            busy: false,
        }
    }

    fn close(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            if matches!(store.navigation.top_modal(), Some(OpenModal::ToolOptions { app_id, .. }) if *app_id == self.id) {
                store.close_top_modal(cx);
            }
        });
    }

    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        self.launch_error = false;
        cx.notify();
        let window = window.window_handle();
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx: &mut gpui::AsyncApp| {
            let result = rx.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(dir) = paths.first() {
                            let _ = window.update(cx, |_, window, cx| {
                                this.cwd.update(cx, |input, cx| {
                                    input.set_value(dir.display().to_string(), window, cx)
                                });
                            });
                        }
                    }
                    Ok(Err(e)) => this.error = Some(e.to_string()),
                    _ => (),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn launch(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = global.core.clone();
        let id = self.id.clone();
        let cwd = self.cwd.read(cx).value().to_string();
        let dir = (!cwd.is_empty()).then_some(cwd);
        self.busy = true;
        self.error = None;
        self.launch_error = false;
        cx.notify();
        spawn_core(
            cx,
            async move { core.installer().launch_terminal(&id, dir).await },
            |this, result, cx| {
                this.busy = false;
                match result {
                    Ok(()) => this.close(cx),
                    Err(e) => {
                        this.error = Some(e.to_string());
                        this.launch_error = true;
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn preview(&mut self, action: LifecycleAction, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let dialog = cx.weak_entity();
        self.error = None;
        self.launch_error = false;
        self.busy = self.store.update(cx, |store, cx| {
            let target = self.id.clone();
            store.preview_lifecycle_with(
                self.id.clone(), action, self.name.clone(),
                move |store, error, cx| {
                    let accepted = dialog.update(cx, |this, cx| {
                        this.busy = false;
                        this.error = error;
                        cx.notify();
                        this.error.is_none()
                    }).unwrap_or(false);
                    let top = store.navigation.top_modal();
                    if accepted && matches!(top, Some(OpenModal::ToolOptions { app_id, .. }) if *app_id == target) {
                        store.close_top_modal(cx);
                        return true;
                    }
                    false
                },
                cx,
            )
        });
        cx.notify();
    }
}

impl Render for ToolOptionsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let palette = &YeziTheme::global(cx).palette;
        let mut body = v_flex().gap_3().text_sm();
        if let Some(options) = &self.options {
            if options.terminal {
                body = body
                    .child(t(locale, "uninstall_review.cwd"))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.cwd).disabled(self.busy)),
                            )
                            .child(
                                Button::new("tools-choose")
                                    .small()
                                    .disabled(self.busy)
                                    .label(t(locale, "uninstall_review.choose"))
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.choose(window, cx)),
                                    ),
                            ),
                    )
                    .child(
                        h_flex().child(
                            Button::new("tools-launch")
                                .small()
                                .primary()
                                .debug_selector(|| "tools-launch".into())
                                .disabled(self.busy)
                                .label(t(locale, "uninstall_review.terminal"))
                                .on_click(cx.listener(|this, _, _, cx| this.launch(cx))),
                        ),
                    );
            } else if options.actions.is_empty() {
                body = body.child(t(locale, "uninstall_review.tools_empty"));
            }
            use LifecycleAction::*;
            for (section, items) in [
                (
                    "uninstall_review.permission",
                    &[
                        (BindFile, "uninstall_review.bind_file"),
                        (RevokeRemoval, "uninstall_review.revoke_removal"),
                    ][..],
                ),
                (
                    "uninstall_review.path",
                    &[
                        (PathAdd, "uninstall_review.path_add"),
                        (PathRemove, "uninstall_review.path_remove"),
                    ][..],
                ),
            ] {
                let mut visible = items
                    .iter()
                    .filter(|(action, _)| options.actions.contains(action))
                    .peekable();
                let Some((first, _)) = visible.peek() else {
                    continue;
                };
                body = body.child(t(locale, section));
                if *first == BindFile {
                    body = body.child(
                        div()
                            .text_color(palette.text_secondary)
                            .child(t(locale, "uninstall_review.file_hint")),
                    );
                }
                let mut buttons = h_flex().flex_wrap().gap_2();
                for &(action, key) in visible {
                    buttons = buttons.child(
                        Button::new(key)
                            .small()
                            .disabled(self.busy)
                            .debug_selector(move || key.into())
                            .label(t(locale, key))
                            .on_click(cx.listener(move |this, _, _, cx| this.preview(action, cx))),
                    );
                }
                body = body.child(buttons);
            }
        } else if self.error.is_none() {
            body = body.child(t(locale, "uninstall_review.tools_loading"));
        }
        if let Some(error) = &self.error {
            body = body.child(
                div()
                    .debug_selector(|| "tools-error".into())
                    .child(InlineNotice::new(NoticeTone::Error, error.clone())),
            );
        }
        ModalShell::new("tool-options")
            .focus_handle(self.focus.clone())
            .size(ModalSize::Sm)
            .padding(px(20.))
            .title(t(locale, "uninstall_review.tools"))
            .subtitle(self.name.clone())
            .close_disabled(self.busy)
            .on_close(cx.listener(|this, _, _, cx| this.close(cx)))
            .body(body)
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use crate::modals::{ModalHost, ModalViewInstance};
    use gpui::{size, TestAppContext, VisualTestContext};
    use gpui_component::Root;

    #[gpui::test]
    fn tool_options_are_scoped_to_the_open_dialog(cx: &mut TestAppContext) {
        let (store, host, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            let mut host = None;
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let view = cx.new(|cx| ModalHost::new(store.clone(), window, cx));
                    host = Some(view.clone());
                    cx.new(|cx| Root::new(view, window, cx))
                })
                .unwrap();
            (store, host.unwrap(), handle)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(720.), px(520.)));
        let open = |vcx: &mut VisualTestContext| {
            store.update(vcx, |s, cx| {
                s.open_modal(
                    OpenModal::ToolOptions {
                        app_id: "org/tool".into(),
                        name: "Tool".into(),
                    },
                    cx,
                );
            });
            vcx.run_until_parked();
            host.read_with(vcx, |h, _| match &h.stack().top().unwrap().view {
                ModalViewInstance::ToolOptions(dialog) => dialog.clone(),
                _ => panic!("expected tool options"),
            })
        };
        let draw = |vcx: &mut VisualTestContext| {
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        };
        let late = open(&mut vcx).downgrade();
        vcx.simulate_keystrokes("escape");
        draw(&mut vcx);
        let dialog = open(&mut vcx);
        assert!(late.upgrade().is_none());
        assert!(vcx.debug_bounds("tools-launch").is_none());
        dialog.update(&mut vcx, |m, cx| {
            m.options = Some(ToolOptions {
                terminal: true,
                actions: vec![LifecycleAction::RevokeRemoval, LifecycleAction::PathRemove],
            });
            m.busy = true;
            cx.notify();
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("tools-launch").is_some());
        assert!(vcx.debug_bounds("uninstall_review.allow_removal").is_none());
        assert!(vcx.debug_bounds("uninstall_review.path_add").is_none());
        assert!(vcx
            .debug_bounds("uninstall_review.revoke_removal")
            .is_some());
        assert!(vcx.debug_bounds("uninstall_review.path_remove").is_some());
        vcx.simulate_keystrokes("escape");
        draw(&mut vcx);
        dialog.update(&mut vcx, |m, cx| {
            m.busy = false;
            m.error = Some("preview failed".into());
            cx.notify();
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("tools-error").is_some());
        let input = dialog.update(&mut vcx, |m, _| {
            m.launch_error = true;
            m.error = Some("invalid directory".into());
            m.cwd.clone()
        });
        vcx.update(|window, cx| input.update(cx, |input, cx| input.focus(window, cx)));
        draw(&mut vcx);
        vcx.simulate_input("work");
        draw(&mut vcx);
        assert!(vcx.debug_bounds("tools-error").is_none());
        vcx.simulate_keystrokes("escape");
        draw(&mut vcx);
        store.read_with(&vcx, |s, _| {
            assert!(!s.navigation.has_open_modal());
            assert!(s.library.uninstall_reviews.is_empty());
        });
    }
}
