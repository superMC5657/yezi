//! 填写 Issue 链接（`PendingIssueDialog`）：提交后把链接贴回来，条目转入「提交」。

use super::fields::single_field_body;
use crate::components::{ActionButton, FeedbackState};
use crate::i18n::{t, Locale};
use crate::modals::{ModalShell, ModalSize};
use crate::stores::{AppStore, EntryChange, OpenModal};
use crate::theme::{NoticeTone, YeziTheme};
use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window,
};
use gpui_component::h_flex;
use gpui_component::input::{InputEvent, InputState};

pub struct PendingIssueDialog {
    app_store: Entity<AppStore>,
    app_id: String,
    /// 应用名称，没有名称时为 ID。
    name: SharedString,
    focus: FocusHandle,
    input: Entity<InputState>,
    value: SharedString,
    feedback: Entity<FeedbackState>,
    writing: bool,
    _subscriptions: [Subscription; 2],
}

impl Focusable for PendingIssueDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PendingIssueDialog {
    pub fn new(
        app_store: Entity<AppStore>,
        app_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t(Locale::current(cx), "pending.issue_link_placeholder");
        let entries = &app_store.read(cx).library.custom_app_entries;
        let entry = entries
            .as_deref()
            .and_then(|entries| entries.iter().find(|entry| entry.id == app_id));
        let name = entry
            .map(|entry| entry.item.name.trim())
            .filter(|name| !name.is_empty())
            .unwrap_or(&app_id)
            .to_string();
        let url = entry
            .and_then(|entry| entry.pr_url.clone())
            .unwrap_or_default();
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(placeholder);
            input.set_value(url, window, cx);
            input
        });
        let feedback = cx.new(|_| FeedbackState::new());
        let subscriptions = [
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => this.on_edited(cx),
                InputEvent::PressEnter { .. } => this.submit(cx),
                _ => {}
            }),
            cx.observe(&feedback, |_, _, cx| cx.notify()),
        ];
        // 弹窗宿主随后会把焦点放到弹窗上，等它完成再移到输入框。
        cx.defer_in(window, |this, window, cx| {
            this.input.update(cx, |input, cx| input.focus(window, cx));
        });
        Self {
            app_store,
            app_id,
            name: name.into(),
            focus: cx.focus_handle(),
            value: input.read(cx).value(),
            input,
            feedback,
            writing: false,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn is_writing(&self) -> bool {
        self.writing
    }

    fn spec(&self) -> OpenModal {
        OpenModal::IssueLink {
            app_id: self.app_id.clone(),
        }
    }

    /// 内容改动后撤掉上一次操作留下的提示。回车也会触发改动事件，此时内容没有变。
    fn on_edited(&mut self, cx: &mut Context<Self>) {
        let value = self.input.read(cx).value();
        if self.value != value {
            self.value = value;
            self.feedback.update(cx, |f, cx| f.clear(cx));
            cx.notify();
        }
    }

    fn show(&self, tone: NoticeTone, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.feedback.update(cx, |f, cx| f.show(text, tone, cx));
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let url = self.value.trim().to_string();
        if self.writing || url.is_empty() {
            return;
        }
        if !url.starts_with("https://") {
            let hint = t(Locale::current(cx), "pending.errors.pr_url_scheme");
            self.show(NoticeTone::Warning, hint, cx);
            return;
        }
        self.feedback.update(cx, |f, cx| f.clear(cx));
        let (dialog, spec) = (cx.weak_entity(), self.spec());
        self.writing = self.app_store.update(cx, |store, cx| {
            store.change_custom_entry(
                &self.app_id,
                EntryChange::MarkSubmitted(url),
                move |store, write, cx| {
                    if write.done {
                        store.close_modal(&spec, cx);
                        return false;
                    }
                    dialog
                        .update(cx, |this, cx| {
                            this.writing = false;
                            this.show(write.tone, write.message.clone(), cx);
                            cx.notify();
                        })
                        .is_ok()
                },
                cx,
            )
        });
        cx.notify();
    }

    fn close(&self, cx: &mut Context<Self>) {
        let spec = self.spec();
        self.app_store
            .update(cx, |store, cx| store.close_modal(&spec, cx));
    }
}

impl Render for PendingIssueDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let blank = self.value.trim().is_empty();
        ModalShell::new("pending-issue")
            .focus_handle(self.focus.clone())
            .size(ModalSize::Sm)
            .title(t(locale, "pending.issue_link"))
            .subtitle(self.name.clone())
            .close_disabled(self.writing)
            .on_close(cx.listener(|this, _, _, cx| this.close(cx)))
            .body(single_field_body(
                &self.input,
                "pending.issue_link",
                self.writing,
                self.feedback.read(cx).feedback(),
                locale,
                theme,
            ))
            .footer(
                h_flex().w_full().justify_end().child(
                    ActionButton::new(
                        "pending-mark-submitted",
                        t(locale, "pending.mark_submitted"),
                    )
                    .primary()
                    .in_dialog()
                    .disabled(blank || self.writing)
                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                ),
            )
    }
}
