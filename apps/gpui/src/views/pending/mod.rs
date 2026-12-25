//! 收录页（`PendingView`）：四个状态标签页的条目列表，首次进入时落在有内容的标签页。
//! 点击一行打开编辑弹窗或应用详情，行尾是这个状态的主要动作与更多菜单；
//! 新建、编辑与填写 Issue 链接都在弹窗里完成。

pub mod draft_dialog;
pub mod draft_model;
mod entry_row;
mod fields;
pub mod issue_dialog;
pub mod repo_dialog;
pub mod submit_flow;

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    ActionButton, EmptyState, InlineConfirmState, PageHeader, SegmentedControl, SegmentedOption,
    SegmentedSize,
};
use crate::i18n::{t, Locale};
use crate::stores::{
    AppEvent, AppStore, DraftEditorIntro, DraftEditorTarget, EntryChange, OpenModal, PendingBucket,
    PlatformCounts, ViewFocus, ViewType,
};
use crate::theme::{NoticeTone, YeziTheme};
use draft_model::{
    compute_pending_platform_counts, partition_pending_entries, pick_default_pending_bucket,
    validate_for_submit, PendingBuckets,
};
use gpui::{
    div, px, AnyElement, AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window,
};
use gpui_component::v_flex;
use std::sync::Arc;
use std::time::Duration;
use submit_flow::run_submit_prefill_with_effects;
use yezi_core::db::custom_apps::CustomAppEntry;
use yezi_core::services::catalog_custom::get_license_allowlist;

/// 行上的动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowAction {
    Collect,
    Submit,
    Edit,
    Link,
    Duplicate,
    Delete,
    Revert,
    Withdraw,
}

impl RowAction {
    const fn label(self) -> &'static str {
        match self {
            Self::Collect => "pending.collect_local",
            Self::Submit => "pending.pr.submit_pr",
            Self::Edit => "pending.edit",
            Self::Link => "pending.add_issue_link",
            Self::Duplicate => "pending.duplicate_as_new_draft",
            Self::Delete => "pending.delete",
            Self::Revert => "pending.revert_to_draft",
            Self::Withdraw => "pending.withdraw_submitted",
        }
    }

    const fn icon(self) -> YeziIcon {
        match self {
            Self::Collect => YeziIcon::Check,
            Self::Submit => YeziIcon::ExternalLink,
            Self::Edit => YeziIcon::Pencil,
            Self::Link => YeziIcon::Link2,
            Self::Duplicate => YeziIcon::Copy,
            Self::Delete => YeziIcon::Trash2,
            Self::Revert | Self::Withdraw => YeziIcon::Undo2,
        }
    }

    /// 需要再次确认时，确认按钮的文字。
    const fn confirm_label(self) -> Option<&'static str> {
        match self {
            Self::Delete => Some("pending.confirm_delete"),
            Self::Revert | Self::Withdraw => Some("pending.confirm_revert"),
            _ => None,
        }
    }
}

pub struct PendingView {
    app_store: Entity<AppStore>,
    active_bucket: PendingBucket,
    initial_bucket_picked: bool,
    /// 等待再次确认的条目与动作，超时由 `confirm` 复位。
    confirming: Option<(String, RowAction, String)>,
    confirm: Entity<InlineConfirmState>,
    /// 一次只能回填一条链接，预填页打开前就为它留出弹窗。
    submitting: bool,
    last_reported_counts: Option<PlatformCounts>,
    _subscriptions: [Subscription; 2],
}

impl PendingView {
    pub fn new(app_store: Entity<AppStore>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let confirm = cx.new(|_| InlineConfirmState::new(Duration::from_millis(4000)));
        let subscriptions = [
            cx.observe(&confirm, |this, _, cx| this.notify_if_active(cx)),
            cx.observe(&app_store, |this, _, cx| {
                if !this.is_active(cx) {
                    this.last_reported_counts = None;
                    return;
                }
                this.sync_route_and_counts(cx);
                cx.notify();
            }),
        ];
        let mut view = Self {
            app_store,
            active_bucket: PendingBucket::Draft,
            initial_bucket_picked: false,
            confirming: None,
            confirm,
            submitting: false,
            last_reported_counts: None,
            _subscriptions: subscriptions,
        };
        view.sync_route_and_counts(cx);
        view
    }

    pub fn active_bucket(&self) -> PendingBucket {
        self.active_bucket
    }

    fn buckets(&self, cx: &gpui::App) -> PendingBuckets {
        let store = self.app_store.read(cx);
        let entries = store.library.custom_app_entries.as_deref().unwrap_or(&[]);
        partition_pending_entries(entries, &store.platform_filter.selected_platforms)
    }

    fn is_active(&self, cx: &gpui::App) -> bool {
        self.app_store.read(cx).current_view() == ViewType::Pending
    }

    fn notify_if_active(&self, cx: &mut Context<Self>) {
        if self.is_active(cx) {
            cx.notify();
        }
    }

    fn sync_route_and_counts(&mut self, cx: &mut Context<Self>) {
        if !self.is_active(cx) {
            return;
        }

        // 收录池尚未加载（`None`）时不锁定默认分组，待首批数据到达再智能着陆。
        let entries_loaded = self.app_store.read(cx).library.custom_app_entries.is_some();
        if !self.initial_bucket_picked && entries_loaded {
            self.initial_bucket_picked = true;
            let buckets = self.buckets(cx);
            self.active_bucket = pick_default_pending_bucket(&buckets);
        }
        // 刚建好的草稿在「草稿」里，切过去才看得到。
        if self.app_store.read(cx).navigation.view_focus == Some(ViewFocus::PendingDrafts) {
            self.app_store
                .update(cx, |s, _| s.navigation.view_focus = None);
            self.active_bucket = PendingBucket::Draft;
            self.cancel_confirm(cx);
        }

        let next_counts = {
            let store = self.app_store.read(cx);
            let entries = store.library.custom_app_entries.as_deref().unwrap_or(&[]);
            compute_pending_platform_counts(
                entries,
                self.active_bucket,
                &store.platform_filter.resolved_other_ids,
            )
        };
        if self.last_reported_counts != next_counts {
            self.last_reported_counts = next_counts;
            self.app_store.update(cx, |s, cx| {
                s.report_view_platform_counts(ViewType::Pending, next_counts, cx);
            });
        }
    }

    fn select_bucket(&mut self, bucket: PendingBucket, cx: &mut Context<Self>) {
        if self.active_bucket == bucket {
            return;
        }
        self.active_bucket = bucket;
        self.cancel_confirm(cx);
        self.sync_route_and_counts(cx);
        cx.notify();
    }

    fn find_entry(&self, id: &str, cx: &gpui::App) -> Option<CustomAppEntry> {
        let entries = &self.app_store.read(cx).library.custom_app_entries;
        entries
            .as_deref()?
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
    }

    fn is_entry_busy(&self, id: &str, cx: &gpui::App) -> bool {
        self.submitting
            || self
                .app_store
                .read(cx)
                .library
                .changing_custom_ids
                .contains(id)
    }

    fn confirming_action(
        &self,
        entry: &CustomAppEntry,
        cx: &gpui::App,
    ) -> Option<(RowAction, &'static str)> {
        let (target, action, token) = self.confirming.as_ref()?;
        (target == &entry.id
            && token == &entry.version_token
            && self.confirm.read(cx).is_confirming())
        .then(|| action.confirm_label().map(|label| (*action, label)))?
    }

    fn cancel_confirm(&mut self, cx: &mut Context<Self>) {
        self.confirming = None;
        self.confirm.update(cx, |confirm, cx| confirm.reset(cx));
    }

    fn open_modal(&self, modal: OpenModal, cx: &mut Context<Self>) {
        self.app_store
            .update(cx, |store, cx| store.open_modal(modal, cx));
    }

    /// 等待结果期间用户可能已经离开或打开了别的弹窗，此时不打扰。
    fn open_modal_if_idle(&self, modal: OpenModal, cx: &mut Context<Self>) {
        if self.is_active(cx) && !self.app_store.read(cx).navigation.has_open_modal() {
            self.open_modal(modal, cx);
        }
    }

    /// 点击整行：草稿打开编辑弹窗，其余打开应用详情。
    fn open_entry(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.is_entry_busy(id, cx) {
            return;
        }
        if self.active_bucket == PendingBucket::Draft {
            self.run_action(RowAction::Edit, id, cx);
            return;
        }
        let app_id = id.to_string();
        self.open_modal(
            OpenModal::AppDetail {
                app_id,
                force_refresh: false,
            },
            cx,
        );
    }

    /// 从菜单选择动作：需要确认的先在行尾换成确认按钮，其余直接执行。
    fn choose_action(&mut self, action: RowAction, id: &str, token: &str, cx: &mut Context<Self>) {
        if action.confirm_label().is_none() {
            self.run_action(action, id, cx);
            return;
        }
        self.confirming = Some((id.to_string(), action, token.to_string()));
        self.confirm.update(cx, |confirm, cx| confirm.begin(cx));
        cx.notify();
    }

    fn run_action(&mut self, action: RowAction, id: &str, cx: &mut Context<Self>) {
        if self.is_entry_busy(id, cx) {
            return;
        }
        let id = id.to_string();
        match action {
            RowAction::Collect => self.collect(id, cx),
            RowAction::Submit => self.submit_issue(id, cx),
            RowAction::Edit => {
                let intro = DraftEditorIntro::None;
                let target = DraftEditorTarget::Edit { id, intro };
                self.open_modal(OpenModal::DraftEditor(target), cx);
            }
            RowAction::Link => self.open_modal(OpenModal::IssueLink { app_id: id }, cx),
            RowAction::Duplicate => {
                let target = DraftEditorTarget::Duplicate { id };
                self.open_modal(OpenModal::DraftEditor(target), cx);
            }
            RowAction::Delete => {
                if let Some((target, RowAction::Delete, token)) = &self.confirming {
                    if target == &id {
                        self.change_entry(&id, EntryChange::Delete(token.clone()), cx);
                    }
                }
            }
            RowAction::Revert => self.change_entry(&id, EntryChange::Revert, cx),
            RowAction::Withdraw => self.change_entry(&id, EntryChange::Withdraw, cx),
        }
    }

    /// 结果由轻提示告知，页面停在当前标签页。
    fn change_entry(&self, id: &str, change: EntryChange, cx: &mut Context<Self>) {
        self.app_store.update(cx, |store, cx| {
            store.change_custom_entry(id, change, |_, _, _| false, cx);
        });
    }

    /// 校验没通过时打开编辑弹窗并标出问题，通过则直接收录已保存的内容。
    fn collect(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(entry) = self.find_entry(&id, cx) else {
            return;
        };
        if validate_for_submit(&entry.item, &get_license_allowlist()).is_empty() {
            self.change_entry(&id, EntryChange::Collect, cx);
            return;
        }
        let intro = DraftEditorIntro::FixErrors;
        let target = DraftEditorTarget::Edit { id, intro };
        self.open_modal(OpenModal::DraftEditor(target), cx);
    }

    /// 打开预填页后等用户贴回 Issue 链接，不自动标记为已提交。
    fn submit_issue(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(core) = YeziGlobal::try_global(cx).map(|global| Arc::clone(&global.core)) else {
            return;
        };
        self.submitting = true;
        cx.notify();

        let target = id.clone();
        let system = core.system();
        spawn_core(
            cx,
            async move {
                let custom = core.custom();
                let url = custom.get_custom_app_pr_url(&target)?;
                let payload = custom.get_custom_app_pr_payload(&target).ok();
                Ok::<(String, Option<String>), yezi_core::error::AppError>((url, payload))
            },
            move |this, res, cx| {
                this.submitting = false;
                let (notice, opened) = match res {
                    Ok((url, payload)) => {
                        let feedback = run_submit_prefill_with_effects(
                            Locale::current(cx),
                            &url,
                            payload.as_deref(),
                            |txt| {
                                cx.write_to_clipboard(ClipboardItem::new_string(txt.to_string()));
                                Ok(())
                            },
                            |url| system.open_url(url).map(|_| ()).map_err(|e| e.to_string()),
                        );
                        (feedback.notice, feedback.opened_url)
                    }
                    Err(err) => (Some((NoticeTone::Error, err.to_string())), false),
                };
                if let Some((tone, message)) = notice {
                    this.app_store.update(cx, |store, cx| {
                        store.trigger_app_event(AppEvent::toast(message, tone), cx);
                    });
                }
                if opened {
                    this.open_modal_if_idle(OpenModal::IssueLink { app_id: id }, cx);
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn new_draft_button(&self, id: &'static str, cx: &Context<Self>) -> ActionButton {
        ActionButton::new(id, t(Locale::current(cx), "pending.new_draft"))
            .disabled(self.submitting)
            .on_click(cx.listener(|this, _, _, cx| this.open_modal(OpenModal::DraftRepo, cx)))
    }
}

impl Render for PendingView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();

        let buckets = self.buckets(cx);
        let entries = buckets.entries_for(self.active_bucket);
        let tabs = [
            (PendingBucket::Draft, buckets.filtered_counts.draft),
            (PendingBucket::ToSubmit, buckets.filtered_counts.to_submit),
            (PendingBucket::Submitted, buckets.filtered_counts.submitted),
            (PendingBucket::Archived, buckets.filtered_counts.archived),
        ]
        .map(|(bucket, count)| {
            SegmentedOption::new(bucket_key(bucket), t(locale, bucket_label(bucket))).count(count)
        })
        .to_vec();

        let totals = buckets.total_counts;
        let has_entries = totals.draft + totals.to_submit + totals.submitted + totals.archived > 0;
        let total_in_bucket = match self.active_bucket {
            PendingBucket::Draft => totals.draft,
            PendingBucket::ToSubmit => totals.to_submit,
            PendingBucket::Submitted => totals.submitted,
            PendingBucket::Archived => totals.archived,
        };

        let body: AnyElement = if entries.is_empty() {
            let hidden_by_platform = total_in_bucket > 0;
            let empty = EmptyState::new()
                .icon(YeziIcon::Inbox)
                .icon_size(px(28.0))
                .title(t(
                    locale,
                    if hidden_by_platform {
                        "pending.platform_empty_title"
                    } else {
                        bucket_empty_title(self.active_bucket)
                    },
                ));
            if hidden_by_platform {
                let store = self.app_store.clone();
                empty.action(
                    ActionButton::new(
                        "pending-platform-reset",
                        t(locale, "pending.platform_empty_reset"),
                    )
                    .on_click(move |_, _, cx| {
                        store.update(cx, |s, cx| s.reset_platform_filter(cx));
                    }),
                )
            } else if !has_entries {
                empty.action(
                    self.new_draft_button("pending-empty-new-draft", cx)
                        .primary(),
                )
            } else {
                empty
            }
            .into_any_element()
        } else {
            v_flex()
                .w_full()
                .children(
                    entries
                        .iter()
                        .map(|entry| self.render_entry_row(entry, locale, &theme, cx)),
                )
                .into_any_element()
        };

        let mut header = PageHeader::new(t(locale, "pending.title"));
        if has_entries {
            header = header.actions(
                self.new_draft_button("pending-new-draft", cx)
                    .icon(YeziIcon::Plus),
            );
        }

        v_flex()
            .id("pending-view")
            .w_full()
            .child(header)
            .child(
                div().flex().mb(theme.space(12.0)).child(
                    SegmentedControl::new(
                        "pending-group-tabs",
                        bucket_key(self.active_bucket),
                        tabs,
                        cx.listener(|this, key: &&str, _, cx| {
                            let next = match *key {
                                "to_submit" => PendingBucket::ToSubmit,
                                "submitted" => PendingBucket::Submitted,
                                "archived" => PendingBucket::Archived,
                                _ => PendingBucket::Draft,
                            };
                            this.select_bucket(next, cx);
                        }),
                    )
                    .size(SegmentedSize::Default),
                ),
            )
            .child(body)
    }
}

fn bucket_key(bucket: PendingBucket) -> &'static str {
    match bucket {
        PendingBucket::Draft => "draft",
        PendingBucket::ToSubmit => "to_submit",
        PendingBucket::Submitted => "submitted",
        PendingBucket::Archived => "archived",
    }
}

fn bucket_label(bucket: PendingBucket) -> &'static str {
    match bucket {
        PendingBucket::Draft => "pending.groups.draft",
        PendingBucket::ToSubmit => "pending.groups.to_submit",
        PendingBucket::Submitted => "pending.groups.submitted",
        PendingBucket::Archived => "pending.groups.archived",
    }
}

fn bucket_empty_title(bucket: PendingBucket) -> &'static str {
    match bucket {
        PendingBucket::Draft => "pending.group_empty.draft.title",
        PendingBucket::ToSubmit => "pending.group_empty.to_submit.title",
        PendingBucket::Submitted => "pending.group_empty.submitted.title",
        PendingBucket::Archived => "pending.group_empty.archived.title",
    }
}

#[cfg(test)]
mod tests;
