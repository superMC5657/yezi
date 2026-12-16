//! 共享目录仅安装用户确认过目标路径的独立程序。
use crate::{
    components::InlineNotice,
    i18n::{t, Locale},
    modals::{ModalShell, ModalSize},
    stores::{AppStore, OpenModal},
    theme::NoticeTone,
};
use gpui::{
    div, prelude::*, px, App, AsyncApp, Context, Entity, FocusHandle, Focusable, PathPromptOptions,
    Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex, Disableable as _, Sizable as _,
};
use std::path::PathBuf;

pub struct SingleInstallDialog {
    store: Entity<AppStore>,
    app_id: String,
    asset: String,
    focus: FocusHandle,
    directory: Option<PathBuf>,
    filename: Entity<InputState>,
    preview: Option<(String, String)>,
    error: Option<String>,
    busy: bool,
}

impl Focusable for SingleInstallDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SingleInstallDialog {
    pub(super) fn new(
        store: Entity<AppStore>,
        app_id: String,
        asset: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filename = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&filename, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.preview = None;
                this.error = None;
                cx.notify();
            }
        })
        .detach();
        Self {
            store,
            app_id,
            asset,
            focus: cx.focus_handle(),
            filename,
            directory: None,
            preview: None,
            error: None,
            busy: false,
        }
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.preview = None;
        self.error = None;
        cx.notify();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let result = rx.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(Ok(Some(paths))) => this.directory = paths.into_iter().next(),
                    Ok(Err(e)) => this.error = Some(e.to_string()),
                    _ => (),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn preview(&mut self, cx: &mut Context<Self>) {
        let Some(directory) = &self.directory else {
            return;
        };
        let name = self.filename.read(cx).value().to_string();
        if self.busy || name.is_empty() {
            return;
        }
        self.busy = true;
        self.preview = None;
        self.error = None;
        cx.notify();
        let dir = directory.display().to_string();
        let task = cx.background_executor().spawn(async move {
            let result = yezi_core::services::preview_single_file(dir, name.clone());
            (name, result)
        });
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let (name, result) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                if this.filename.read(cx).value().as_ref() == name {
                    match result {
                        Ok(path) => this.preview = Some((name, path)),
                        Err(err) => this.error = Some(err.to_string()),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn is_top(&self, store: &AppStore) -> bool {
        matches!(store.navigation.top_modal(),
            Some(OpenModal::SingleInstall { app_id, asset_name })
                if app_id == &self.app_id && asset_name == &self.asset)
    }

    fn close(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            if self.is_top(store) {
                store.close_top_modal(cx);
            }
        });
    }

    fn submit(&self, cx: &mut Context<Self>) {
        let (Some(dir), Some((name, _))) = (&self.directory, &self.preview) else {
            return;
        };
        if self.busy || self.filename.read(cx).value().as_ref() != name {
            return;
        }
        self.store.update(cx, |store, cx| {
            if !self.is_top(store) {
                return;
            }
            store.close_top_modal(cx);
            if !store.library.is_installed(&self.app_id) {
                store.install_with_destination(
                    &self.app_id,
                    Some(self.asset.clone()),
                    Some(dir.clone()),
                    Some(name.clone()),
                    false,
                    cx,
                );
            }
        });
    }
}

impl Render for SingleInstallDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let mut body = v_flex()
            .gap_3()
            .child(t(locale, "uninstall_review.shared_hint"))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("single-choose")
                            .debug_selector(|| "single-choose".into())
                            .flex_shrink_0()
                            .small()
                            .label(t(locale, "uninstall_review.choose"))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.choose(cx))),
                    )
                    .children(self.directory.as_ref().map(|dir| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .child(dir.display().to_string())
                    })),
            )
            .child(t(locale, "uninstall_review.filename"))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .debug_selector(|| "single-name".into())
                            .child(Input::new(&self.filename).disabled(self.busy)),
                    )
                    .child(
                        Button::new("single-preview")
                            .debug_selector(|| "single-preview".into())
                            .small()
                            .label(t(locale, "uninstall_review.preview"))
                            .disabled(
                                self.busy
                                    || self.directory.is_none()
                                    || self.filename.read(cx).value().is_empty(),
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.preview(cx))),
                    ),
            );
        if let Some((_, target)) = &self.preview {
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .debug_selector(|| "single-target".into())
                    .child(target.clone()),
            );
        }
        if let Some(error) = &self.error {
            body = body.child(
                div()
                    .debug_selector(|| "single-error".into())
                    .child(InlineNotice::new(NoticeTone::Error, error.clone())),
            );
        }
        ModalShell::new("single-install")
            .focus_handle(self.focus.clone())
            .size(ModalSize::Sm)
            .padding(px(20.))
            .title(t(locale, "uninstall_review.shared"))
            .subtitle(self.asset.clone())
            .on_close(cx.listener(|this, _, _, cx| this.close(cx)))
            .body(body)
            .footer(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("single-cancel")
                            .label(t(locale, "common.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        Button::new("single-submit")
                            .debug_selector(|| "single-submit".into())
                            .primary()
                            .label(t(locale, "uninstall_review.confirm_install"))
                            .disabled(self.busy || self.preview.is_none())
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            )
    }
}
