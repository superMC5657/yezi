//! 新建草稿的第一步（`PendingRepoDialog`）：填写 GitHub 仓库地址，由核心取得资料并存为草稿。

use super::fields::single_field_body;
use crate::app_runtime::YeziGlobal;
use crate::components::{ActionButton, FeedbackState};
use crate::i18n::{t, Locale};
use crate::modals::{ModalShell, ModalSize};
use crate::stores::{
    AppStore, DraftEditorIntro, DraftEditorTarget, OpenModal, ViewFocus, ViewType,
};
use crate::theme::{NoticeTone, YeziTheme};
use gpui::{
    div, px, App, AppContext as _, Context, Entity, FocusHandle, Focusable, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window,
};
use gpui_component::h_flex;
use gpui_component::input::{InputEvent, InputState};
use yezi_core::services::catalog_draft::parse_github_repo;

pub struct PendingRepoDialog {
    app_store: Entity<AppStore>,
    focus: FocusHandle,
    input: Entity<InputState>,
    value: SharedString,
    feedback: Entity<FeedbackState>,
    fetching: bool,
    _subscriptions: [Subscription; 2],
}

impl Focusable for PendingRepoDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PendingRepoDialog {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t(Locale::current(cx), "pending.from_repo.placeholder");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let feedback = cx.new(|_| FeedbackState::new());
        let subscriptions = [
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => this.on_edited(cx),
                InputEvent::PressEnter { .. } => this.fetch(cx),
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
            focus: cx.focus_handle(),
            input,
            value: SharedString::default(),
            feedback,
            fetching: false,
            _subscriptions: subscriptions,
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

    fn show(&self, tone: NoticeTone, text: String, cx: &mut Context<Self>) {
        self.feedback.update(cx, |f, cx| f.show(text, tone, cx));
    }

    /// 取资料期间可以关闭弹窗，关闭后结果由轻提示告知，也不再打开编辑弹窗。
    fn fetch(&mut self, cx: &mut Context<Self>) {
        let repo = self.value.trim().to_string();
        if self.fetching || repo.is_empty() || YeziGlobal::try_global(cx).is_none() {
            return;
        }
        self.fetching = true;
        self.feedback.update(cx, |f, cx| f.clear(cx));
        let dialog = cx.weak_entity();
        self.app_store.update(cx, |store, cx| {
            store.draft_from_repo(
                repo,
                move |store, write, cx| {
                    let open = dialog
                        .update(cx, |this, cx| {
                            this.fetching = false;
                            if !write.done {
                                this.show(write.tone, write.message.clone(), cx);
                            }
                            cx.notify();
                        })
                        .is_ok();
                    if let Some(entry) = write.entry.as_ref().filter(|_| open) {
                        let warning =
                            (write.tone == NoticeTone::Warning).then(|| write.message.clone());
                        store.navigate_with_focus(
                            ViewType::Pending,
                            Some(ViewFocus::PendingDrafts),
                            cx,
                        );
                        let target = DraftEditorTarget::Edit {
                            id: entry.id.clone(),
                            intro: DraftEditorIntro::Created { warning },
                        };
                        open_editor(store, target, cx);
                    }
                    open
                },
                cx,
            );
        });
        cx.notify();
    }

    /// 改为手动填写，带上已经能识别的仓库。
    fn fill_manually(&mut self, cx: &mut Context<Self>) {
        let (owner, repo) = parse_github_repo(&self.value)
            .map(|coord| (coord.owner, coord.repo))
            .unwrap_or_default();
        self.app_store.update(cx, |store, cx| {
            open_editor(store, DraftEditorTarget::Blank { owner, repo }, cx)
        });
    }

    fn close(&self, cx: &mut Context<Self>) {
        self.app_store
            .update(cx, |store, cx| store.close_modal(&OpenModal::DraftRepo, cx));
    }
}

/// 用编辑弹窗接替这个弹窗。
fn open_editor(store: &mut AppStore, target: DraftEditorTarget, cx: &mut Context<AppStore>) {
    store.close_modal(&OpenModal::DraftRepo, cx);
    store.open_modal(OpenModal::DraftEditor(target), cx);
}

impl Render for PendingRepoDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let blank = self.value.trim().is_empty();
        let next = if self.fetching {
            "pending.from_repo.fetching"
        } else {
            "pending.from_repo.next"
        };
        ModalShell::new("pending-repo")
            .focus_handle(self.focus.clone())
            .size(ModalSize::Sm)
            .title(t(locale, "pending.new_draft"))
            .on_close(cx.listener(|this, _, _, cx| this.close(cx)))
            .body(single_field_body(
                &self.input,
                "pending.fields.coords",
                self.fetching,
                self.feedback.read(cx).feedback(),
                locale,
                theme,
            ))
            .footer(
                h_flex()
                    .w_full()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        // 无底色按钮的文字与弹窗内容左对齐
                        div().ml(px(-12.0)).child(
                            ActionButton::new(
                                "pending-repo-manual",
                                t(locale, "pending.from_repo.manual"),
                            )
                            .ghost()
                            .in_dialog()
                            .disabled(self.fetching)
                            .on_click(cx.listener(|this, _, _, cx| this.fill_manually(cx))),
                        ),
                    )
                    .child(
                        ActionButton::new("pending-repo-next", t(locale, next))
                            .primary()
                            .in_dialog()
                            .disabled(blank || self.fetching)
                            .on_click(cx.listener(|this, _, _, cx| this.fetch(cx))),
                    ),
            )
    }
}
