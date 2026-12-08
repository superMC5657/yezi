//! 收录工作台视图（`PendingView`）：
//! 顶栏 4 个扁平 `<CountLabel>` 分组签（`草稿` / `本地收录` / `提交` / `归档`）+ 智能非空默认着陆、
//! 左右分栏主从工作台 + 可折叠 `PendingPreviewLane`、GitHub Issue 预填提交流程（8000 字符兜底）、
//! 全状态机扭转（草稿 ↔ 本地收录 ↔ 已提交 ↔ 复制为新草稿）。

pub mod draft_form;
pub mod draft_model;
pub mod list_column;
pub mod preview_lane;
pub mod submit_flow;

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    EmptyState, FeedbackState, FilterEmptyState, InlineConfirmState, InlineNotice,
    SegmentedControl, SegmentedOption, SegmentedSize, StatusTag,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{
    classify_pending_bucket, match_platform_set, AppEvent, AppStore, PendingBucket, PlatformCounts,
    ViewType,
};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use draft_form::PendingDraftForm;
use draft_model::{
    compute_pending_platform_counts, duplicate_archived_as_draft, make_blank_draft_item,
    partition_pending_entries, pick_default_pending_bucket, PendingBuckets,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, AppContext as _, ClipboardItem, Context,
    Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputState};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use list_column::render_pending_list_column;
use preview_lane::render_pending_preview_lane;
use std::sync::Arc;
use std::time::Duration;
use submit_flow::run_submit_prefill_with_effects;
use yezi_core::db::custom_apps::CustomAppEntry;

pub struct PendingView {
    app_store: Entity<AppStore>,
    draft_form: Entity<PendingDraftForm>,
    active_bucket: PendingBucket,
    initial_bucket_picked: bool,
    selected_id: Option<String>,
    /// 当前载入草稿表单的条目 ID（与 `selected_id` 分离，避免在非草稿签切换时误覆盖表单）。
    form_entry_id: Option<String>,
    is_new_draft_mode: bool,
    /// 表单有未保存修改时首次切换仅提示，再次操作才放弃修改。
    discard_armed: bool,
    preview_collapsed: bool,
    submitting_issue: bool,
    notice: Entity<FeedbackState>,
    pr_url_input: Entity<InputState>,
    revert_confirm: Entity<InlineConfirmState>,
    withdraw_confirm: Entity<InlineConfirmState>,
    delete_confirm: Entity<InlineConfirmState>,
    last_reported_counts: Option<PlatformCounts>,
    _subscriptions: Vec<Subscription>,
}

impl PendingView {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let draft_form = cx.new(|cx| PendingDraftForm::new(app_store.clone(), window, cx));
        let pr_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://github.com/superMC5657/yezi-catalog/issues/...")
        });
        let revert_confirm = cx.new(|_| InlineConfirmState::new(Duration::from_millis(2400)));
        let withdraw_confirm = cx.new(|_| InlineConfirmState::new(Duration::from_millis(2400)));
        let delete_confirm = cx.new(|_| InlineConfirmState::new(Duration::from_millis(2400)));
        let notice = cx.new(|_| FeedbackState::new());

        let sub_form = cx.observe(&draft_form, |_, _, cx| cx.notify());
        let sub_revert = cx.observe(&revert_confirm, |_, _, cx| cx.notify());
        let sub_withdraw = cx.observe(&withdraw_confirm, |_, _, cx| cx.notify());
        let sub_delete = cx.observe(&delete_confirm, |_, _, cx| cx.notify());
        let sub_notice = cx.observe(&notice, |_, _, cx| cx.notify());
        let sub_store = cx.observe(&app_store, |this, _, cx| {
            this.sync_route_and_counts(cx);
            cx.notify();
        });
        let sub_events = cx.subscribe(&app_store, |this, _, event: &AppEvent, cx| {
            if matches!(
                event,
                AppEvent::CustomAppsChanged { .. } | AppEvent::DataImported
            ) {
                this.reconcile_after_library_change(cx);
                this.sync_route_and_counts(cx);
                cx.notify();
            }
        });

        let mut view = Self {
            app_store,
            draft_form,
            active_bucket: PendingBucket::Draft,
            initial_bucket_picked: false,
            selected_id: None,
            form_entry_id: None,
            is_new_draft_mode: false,
            discard_armed: false,
            preview_collapsed: false,
            submitting_issue: false,
            notice,
            pr_url_input,
            revert_confirm,
            withdraw_confirm,
            delete_confirm,
            last_reported_counts: None,
            _subscriptions: vec![
                sub_form,
                sub_revert,
                sub_withdraw,
                sub_delete,
                sub_notice,
                sub_store,
                sub_events,
            ],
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

    fn sync_route_and_counts(&mut self, cx: &mut Context<Self>) {
        let current_view = self.app_store.read(cx).navigation.current_view;
        if current_view != ViewType::Pending {
            if self.last_reported_counts.is_some() {
                self.last_reported_counts = None;
                self.app_store.update(cx, |s, cx| {
                    s.report_view_platform_counts(ViewType::Pending, None, cx);
                });
            }
            return;
        }

        // 收录池尚未加载（`None`）时不锁定默认分组，待首批数据到达再智能着陆。
        let entries_loaded = self.app_store.read(cx).library.custom_app_entries.is_some();
        if !self.initial_bucket_picked && entries_loaded {
            self.initial_bucket_picked = true;
            let buckets = self.buckets(cx);
            self.active_bucket = pick_default_pending_bucket(&buckets);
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

    fn show_notice(&self, tone: NoticeTone, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice.update(cx, |n, cx| n.show(text, tone, cx));
    }

    fn clear_notice(&self, cx: &mut Context<Self>) {
        self.notice.update(cx, |n, cx| n.clear(cx));
    }

    fn reset_confirms(&self, cx: &mut Context<Self>) {
        self.revert_confirm.update(cx, |t, cx| t.reset(cx));
        self.withdraw_confirm.update(cx, |t, cx| t.reset(cx));
        self.delete_confirm.update(cx, |t, cx| t.reset(cx));
    }

    /// 草稿表单有未保存修改时拦截一次离开操作并提示；再次触发才放行。
    fn allow_leave_form(&mut self, cx: &mut Context<Self>) -> bool {
        let editing = self.is_new_draft_mode || self.active_bucket == PendingBucket::Draft;
        if !editing || !self.draft_form.read(cx).is_dirty() || self.discard_armed {
            self.discard_armed = false;
            return true;
        }
        self.discard_armed = true;
        let msg = t(Locale::current(cx), "pending.unsaved_discard_hint");
        self.draft_form.update(cx, |form, cx| {
            form.show_feedback(NoticeTone::Warning, msg, cx)
        });
        false
    }

    /// 收录池变更后修正选中项：新草稿保存后退出新建模式，被删除项清空选中，状态迁移项跟随到新分组。
    fn reconcile_after_library_change(&mut self, cx: &mut Context<Self>) {
        if self.is_new_draft_mode {
            let (form_is_new, form_id) = {
                let form = self.draft_form.read(cx);
                (form.is_new_draft(), form.current_item().id.clone())
            };
            if !form_is_new && !form_id.is_empty() {
                self.is_new_draft_mode = false;
                self.selected_id = Some(form_id.clone());
                self.form_entry_id = Some(form_id);
            }
        }
        let Some(sid) = self.selected_id.clone() else {
            return;
        };
        let store = self.app_store.read(cx);
        let entries = store.library.custom_app_entries.as_deref().unwrap_or(&[]);
        match entries.iter().find(|e| e.id == sid) {
            None => {
                self.selected_id = None;
                if self.form_entry_id.as_deref() == Some(sid.as_str()) {
                    self.form_entry_id = None;
                }
            }
            Some(entry) => {
                let bucket = classify_pending_bucket(entry);
                let visible = match_platform_set(
                    &entry.item.platforms,
                    &store.platform_filter.selected_platforms,
                );
                if bucket != self.active_bucket && visible {
                    self.active_bucket = bucket;
                    self.reset_confirms(cx);
                }
            }
        }
    }

    fn select_bucket(
        &mut self,
        bucket: PendingBucket,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_bucket == bucket && !self.is_new_draft_mode {
            return;
        }
        if !self.allow_leave_form(cx) {
            cx.notify();
            return;
        }
        self.active_bucket = bucket;
        self.is_new_draft_mode = false;
        self.clear_notice(cx);
        self.reset_confirms(cx);

        let buckets = self.buckets(cx);
        let list = buckets.entries_for(bucket);
        if let Some(first) = list.first() {
            self.load_entry(first.clone(), window, cx);
        } else {
            self.selected_id = None;
        }
        self.sync_route_and_counts(cx);
        cx.notify();
    }

    fn select_entry(&mut self, entry: CustomAppEntry, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_id.as_deref() == Some(entry.id.as_str()) && !self.is_new_draft_mode {
            return;
        }
        if !self.allow_leave_form(cx) {
            cx.notify();
            return;
        }
        self.load_entry(entry, window, cx);
    }

    fn load_entry(&mut self, entry: CustomAppEntry, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_id = Some(entry.id.clone());
        self.is_new_draft_mode = false;
        self.clear_notice(cx);
        self.reset_confirms(cx);
        if self.active_bucket == PendingBucket::Draft {
            self.form_entry_id = Some(entry.id.clone());
            self.draft_form.update(cx, |form, cx| {
                form.load_item(entry.item.clone(), false, window, cx);
            });
        } else {
            let pr_url = entry.pr_url.clone().unwrap_or_default();
            self.pr_url_input
                .update(cx, |inp, cx| inp.set_value(pr_url, window, cx));
        }
        cx.notify();
    }

    fn start_new_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.allow_leave_form(cx) {
            cx.notify();
            return;
        }
        self.active_bucket = PendingBucket::Draft;
        self.selected_id = None;
        self.form_entry_id = None;
        self.is_new_draft_mode = true;
        self.clear_notice(cx);
        self.draft_form.update(cx, |form, cx| {
            form.load_item(make_blank_draft_item(), true, window, cx);
        });
        self.sync_route_and_counts(cx);
        cx.notify();
    }

    fn handle_duplicate_as_draft(
        &mut self,
        source: &CustomAppEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cloned = duplicate_archived_as_draft(&source.item);
        self.active_bucket = PendingBucket::Draft;
        self.selected_id = None;
        self.form_entry_id = None;
        self.is_new_draft_mode = true;
        self.discard_armed = false;
        self.clear_notice(cx);
        let hint = t(Locale::current(cx), "pending.duplicated_hint");
        self.draft_form.update(cx, |form, cx| {
            form.load_item(cloned, true, window, cx);
            form.show_feedback(NoticeTone::Info, hint, cx);
        });
        self.sync_route_and_counts(cx);
        cx.notify();
    }

    fn handle_submit_issue(&mut self, entry_id: String, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.submitting_issue = true;
        self.clear_notice(cx);
        cx.notify();

        let id_owned = entry_id.clone();
        spawn_core(
            cx,
            async move {
                let url = core.custom().get_custom_app_pr_url(&id_owned)?;
                let payload = core.custom().get_custom_app_pr_payload(&id_owned).ok();
                Ok::<(String, Option<String>), yezi_core::error::AppError>((url, payload))
            },
            |this, res, cx| {
                this.submitting_issue = false;
                let locale = Locale::current(cx);
                match res {
                    Ok((pr_url, payload)) => {
                        let Some(global) = YeziGlobal::try_global(cx) else {
                            return;
                        };
                        let core_sys = Arc::clone(&global.core);
                        let feedback = run_submit_prefill_with_effects(
                            locale,
                            &pr_url,
                            payload.as_deref(),
                            |txt| {
                                cx.write_to_clipboard(ClipboardItem::new_string(txt.to_string()));
                                Ok(())
                            },
                            |url| {
                                core_sys
                                    .system()
                                    .open_url(url)
                                    .map(|_| ())
                                    .map_err(|e| e.to_string())
                            },
                        );
                        this.show_notice(feedback.tone, feedback.message, cx);
                    }
                    Err(err) => {
                        this.show_notice(NoticeTone::Error, err.to_string(), cx);
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn render_non_draft_workbench(
        &self,
        entry: &CustomAppEntry,
        locale: Locale,
        theme: &YeziTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = &theme.palette;
        let revert_confirming = self.revert_confirm.read(cx).is_confirming();
        let withdraw_confirming = self.withdraw_confirm.read(cx).is_confirming();
        let delete_confirming = self.delete_confirm.read(cx).is_confirming();
        let id_for_delete = entry.id.clone();
        let id_for_submit = entry.id.clone();
        let id_for_mark = entry.id.clone();
        let id_for_revert = entry.id.clone();
        let id_for_withdraw = entry.id.clone();
        let entry_for_dup = entry.clone();
        let open_pr_url = entry.pr_url.clone();

        v_flex()
            .id("pending-non-draft-detail")
            .w_full()
            .flex_1()
            .min_w(px(320.0))
            .p(px(16.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_card)
            .gap(px(14.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        v_flex()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(theme.typography.md)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .child(if entry.item.name.trim().is_empty() {
                                        entry.id.clone()
                                    } else {
                                        entry.item.name.clone()
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_tertiary)
                                    .child(entry.id.clone()),
                            ),
                    )
                    .child(match self.active_bucket {
                        PendingBucket::ToSubmit => {
                            StatusTag::new(t(locale, "pending.groups.to_submit"))
                                .tone(NoticeTone::Info)
                        }
                        PendingBucket::Submitted => {
                            StatusTag::new(t(locale, "pending.submitted_badge"))
                                .tone(NoticeTone::Info)
                        }
                        _ => StatusTag::new(t(locale, "pending.archived_badge"))
                            .tone(NoticeTone::Success),
                    }),
            )
            .when_some(self.notice.read(cx).feedback().cloned(), |this, entry| {
                this.child(InlineNotice::new(entry.tone, entry.text))
            })
            .when(self.active_bucket == PendingBucket::Archived, |this| {
                this.child(InlineNotice::new(
                    NoticeTone::Info,
                    t(locale, "pending.archived_readonly_hint"),
                ))
            })
            .when(self.active_bucket == PendingBucket::ToSubmit, |this| {
                this.child(
                    v_flex()
                        .w_full()
                        .p(px(12.0))
                        .rounded(theme.radii.md)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(theme.typography.sm)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(t(locale, "pending.submit_title").to_string()),
                        )
                        .child(
                            h_flex().items_center().gap(px(8.0)).child(
                                Button::new("pending-submit-issue-btn")
                                    .primary()
                                    .small()
                                    .disabled(self.submitting_issue)
                                    .icon(Icon::new(YeziIcon::Send).size(px(13.0)))
                                    .label(if self.submitting_issue {
                                        t(locale, "pending.pr.submitting")
                                    } else {
                                        t(locale, "pending.pr.submit_pr")
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.handle_submit_issue(id_for_submit.clone(), cx);
                                    })),
                            ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap(px(8.0))
                                .child(div().flex_1().child(Input::new(&self.pr_url_input).small()))
                                .child(
                                    Button::new("pending-mark-submitted-btn")
                                        .secondary()
                                        .small()
                                        .label(t(locale, "pending.mark_submitted"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let url = this
                                                .pr_url_input
                                                .read(cx)
                                                .value()
                                                .trim()
                                                .to_string();
                                            if !url.starts_with("https://") {
                                                this.show_notice(
                                                    NoticeTone::Warning,
                                                    t(
                                                        Locale::current(cx),
                                                        "pending.errors.pr_url_scheme",
                                                    ),
                                                    cx,
                                                );
                                                return;
                                            }
                                            let id = id_for_mark.clone();
                                            this.app_store.update(cx, |s, cx| {
                                                s.mark_custom_submitted(&id, &url, cx);
                                            });
                                            this.show_notice(
                                                NoticeTone::Success,
                                                t_args(
                                                    Locale::current(cx),
                                                    "pending.marked_submitted",
                                                    &[("id", id.as_str())],
                                                ),
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .when(self.active_bucket == PendingBucket::Submitted, |this| {
                        let url_opt = open_pr_url.clone();
                        this.when_some(url_opt, |b, pr| {
                            b.child(
                                Button::new("pending-open-pr-url")
                                    .secondary()
                                    .small()
                                    .icon(Icon::new(YeziIcon::ExternalLink).size(px(13.0)))
                                    .label(t(locale, "pending.pr.open_pr"))
                                    .on_click(move |_, _, cx| {
                                        if let Some(g) = YeziGlobal::try_global(cx) {
                                            let _ = g.core.system().open_url(&pr);
                                        }
                                    }),
                            )
                        })
                        .child(
                            Button::new("pending-withdraw-btn")
                                .secondary()
                                .small()
                                .label(if withdraw_confirming {
                                    t(locale, "pending.confirm_withdraw")
                                } else {
                                    t(locale, "pending.withdraw_submitted")
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.withdraw_confirm.read(cx).is_confirming() {
                                        this.withdraw_confirm.update(cx, |t, cx| t.begin(cx));
                                        return;
                                    }
                                    this.withdraw_confirm.update(cx, |t, cx| t.reset(cx));
                                    let id = id_for_withdraw.clone();
                                    this.app_store.update(cx, |s, cx| {
                                        s.withdraw_submitted(&id, cx);
                                    });
                                })),
                        )
                    })
                    .when(
                        matches!(
                            self.active_bucket,
                            PendingBucket::ToSubmit | PendingBucket::Submitted
                        ),
                        |this| {
                            this.child(
                                Button::new("pending-revert-draft-btn")
                                    .ghost()
                                    .small()
                                    .label(if revert_confirming {
                                        t(locale, "pending.confirm_revert")
                                    } else {
                                        t(locale, "pending.revert_to_draft")
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !this.revert_confirm.read(cx).is_confirming() {
                                            this.revert_confirm.update(cx, |t, cx| t.begin(cx));
                                            return;
                                        }
                                        this.revert_confirm.update(cx, |t, cx| t.reset(cx));
                                        let id = id_for_revert.clone();
                                        this.app_store.update(cx, |s, cx| {
                                            s.revert_collected_to_draft(&id, cx);
                                        });
                                    })),
                            )
                        },
                    )
                    .child(
                        Button::new("pending-duplicate-draft-btn")
                            .secondary()
                            .small()
                            .icon(Icon::new(YeziIcon::Copy).size(px(13.0)))
                            .label(t(locale, "pending.duplicate_as_new_draft"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.handle_duplicate_as_draft(&entry_for_dup, window, cx);
                            })),
                    )
                    .when(self.active_bucket == PendingBucket::Archived, |this| {
                        this.child(
                            Button::new("pending-archived-delete-btn")
                                .danger()
                                .small()
                                .icon(Icon::new(YeziIcon::Trash2).size(px(13.0)))
                                .label(if delete_confirming {
                                    t(locale, "pending.confirm_delete")
                                } else {
                                    t(locale, "pending.delete")
                                })
                                .tooltip(t(locale, "pending.delete_hint"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.delete_confirm.read(cx).is_confirming() {
                                        this.delete_confirm.update(cx, |t, cx| t.begin(cx));
                                        return;
                                    }
                                    this.delete_confirm.update(cx, |t, cx| t.reset(cx));
                                    let id = id_for_delete.clone();
                                    this.app_store.update(cx, |s, cx| {
                                        s.delete_custom_app(&id, cx);
                                    });
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Render for PendingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let palette = &theme.palette;

        let buckets = self.buckets(cx);
        let active_entries = buckets.entries_for(self.active_bucket);

        // 选中项须属于当前分组：悬空（被删除/迁移/被平台筛掉）时回落到首项，并保证草稿表单载入的是选中项。
        let selected_entry = resolve_selected_entry(
            active_entries,
            self.selected_id.as_deref(),
            self.is_new_draft_mode,
        );
        match selected_entry {
            Some(ref entry) => {
                if self.selected_id.as_deref() != Some(entry.id.as_str()) {
                    self.selected_id = Some(entry.id.clone());
                }
                if self.active_bucket == PendingBucket::Draft
                    && self.form_entry_id.as_deref() != Some(entry.id.as_str())
                {
                    self.form_entry_id = Some(entry.id.clone());
                    let item = entry.item.clone();
                    self.draft_form.update(cx, |form, cx| {
                        form.load_item(item, false, window, cx);
                    });
                }
            }
            None if !self.is_new_draft_mode => {
                self.selected_id = None;
            }
            None => {}
        }

        let tabs = vec![
            SegmentedOption::new("draft", t(locale, "pending.groups.draft"))
                .count(buckets.filtered_counts.draft),
            SegmentedOption::new("to_submit", t(locale, "pending.groups.to_submit"))
                .count(buckets.filtered_counts.to_submit),
            SegmentedOption::new("submitted", t(locale, "pending.groups.submitted"))
                .count(buckets.filtered_counts.submitted),
            SegmentedOption::new("archived", t(locale, "pending.groups.archived"))
                .count(buckets.filtered_counts.archived),
        ];

        let total_for_active_bucket = match self.active_bucket {
            PendingBucket::Draft => buckets.total_counts.draft,
            PendingBucket::ToSubmit => buckets.total_counts.to_submit,
            PendingBucket::Submitted => buckets.total_counts.submitted,
            PendingBucket::Archived => buckets.total_counts.archived,
        };

        let platform_empty = self
            .app_store
            .read(cx)
            .platform_filter
            .selected_platforms
            .is_empty();
        let store_reset = self.app_store.clone();
        let preview_item = if self.active_bucket == PendingBucket::Draft || self.is_new_draft_mode {
            Some(self.draft_form.read(cx).current_item().clone())
        } else {
            selected_entry.as_ref().map(|e| e.item.clone())
        };

        let weak_self = cx.entity().downgrade();
        let entries_owned = active_entries.to_vec();

        let body: AnyElement = if active_entries.is_empty() && !self.is_new_draft_mode {
            if platform_empty || total_for_active_bucket > 0 {
                FilterEmptyState::new(
                    "pending-reset-platform",
                    t(locale, "pending.platform_empty_title"),
                    t(locale, "pending.platform_empty_reset"),
                    move |_, _, cx| {
                        store_reset.update(cx, |s, cx| {
                            s.reset_platform_filter(cx);
                        });
                    },
                )
                .icon(YeziIcon::Package)
                .description(t(locale, "pending.platform_empty_desc"))
                .into_any_element()
            } else {
                let empty_key = match self.active_bucket {
                    PendingBucket::Draft => "pending.group_empty.draft.title",
                    PendingBucket::ToSubmit => "pending.group_empty.to_submit.title",
                    PendingBucket::Submitted => "pending.group_empty.submitted.title",
                    PendingBucket::Archived => "pending.group_empty.archived.title",
                };
                let mut empty = EmptyState::new()
                    .icon(YeziIcon::FilePlus)
                    .title(t(locale, empty_key));
                if self.active_bucket == PendingBucket::Draft {
                    empty = empty.description(t(locale, "pending.empty_desc")).action(
                        Button::new("pending-empty-new-draft")
                            .primary()
                            .small()
                            .icon(Icon::new(YeziIcon::Plus).size(px(13.0)))
                            .label(t(locale, "pending.new_draft"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_new_draft(window, cx);
                            })),
                    );
                }
                empty.into_any_element()
            }
        } else {
            let list_col = render_pending_list_column(
                &entries_owned,
                self.active_bucket,
                selected_entry.as_ref().map(|e| e.id.as_str()),
                locale,
                &theme,
                {
                    let weak = weak_self.clone();
                    let lookup = entries_owned.clone();
                    move |id, window, cx| {
                        if let Some(found) = lookup.iter().find(|e| e.id == id).cloned() {
                            let _ = weak.update(cx, |this, cx| {
                                this.select_entry(found, window, cx);
                            });
                        }
                    }
                },
                {
                    let weak = weak_self.clone();
                    move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.start_new_draft(window, cx);
                        });
                    }
                },
            );

            let detail_pane: AnyElement =
                if self.is_new_draft_mode || self.active_bucket == PendingBucket::Draft {
                    self.draft_form.clone().into_any_element()
                } else if let Some(ref entry) = selected_entry {
                    self.render_non_draft_workbench(entry, locale, &theme, cx)
                } else {
                    EmptyState::new()
                        .icon(YeziIcon::FilePlus)
                        .title(t(locale, "pending.pick_hint_title"))
                        .into_any_element()
                };

            let preview_pane = preview_item.map(|item| {
                let weak = weak_self.clone();
                render_pending_preview_lane(
                    &item,
                    self.preview_collapsed,
                    locale,
                    &theme,
                    move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.preview_collapsed = !this.preview_collapsed;
                            cx.notify();
                        });
                    },
                )
            });

            h_flex()
                .w_full()
                .items_start()
                .gap(px(16.0))
                .child(list_col)
                .child(detail_pane)
                .when_some(preview_pane, |this, lane| this.child(lane))
                .into_any_element()
        };

        v_flex()
            .id("pending-view")
            .w_full()
            .px(px(24.0))
            .py(px(20.0))
            .gap(px(16.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .pb(px(8.0))
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .child(
                        SegmentedControl::new(
                            "pending-group-tabs",
                            match self.active_bucket {
                                PendingBucket::Draft => "draft",
                                PendingBucket::ToSubmit => "to_submit",
                                PendingBucket::Submitted => "submitted",
                                PendingBucket::Archived => "archived",
                            },
                            tabs,
                            cx.listener(|this, key: &&str, window, cx| {
                                let next = match *key {
                                    "to_submit" => PendingBucket::ToSubmit,
                                    "submitted" => PendingBucket::Submitted,
                                    "archived" => PendingBucket::Archived,
                                    _ => PendingBucket::Draft,
                                };
                                this.select_bucket(next, window, cx);
                            }),
                        )
                        .size(SegmentedSize::Compact),
                    ),
            )
            .child(body)
    }
}

/// 解析当前分组内的有效选中项：新建草稿模式无选中；选中 ID 不在当前分组时回落到首项。
pub fn resolve_selected_entry(
    active_entries: &[CustomAppEntry],
    selected_id: Option<&str>,
    is_new_draft_mode: bool,
) -> Option<CustomAppEntry> {
    if is_new_draft_mode {
        return None;
    }
    selected_id
        .and_then(|sid| active_entries.iter().find(|e| e.id == sid))
        .or_else(|| active_entries.first())
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::NavigationStore;
    use gpui::TestAppContext;

    fn sample_entry(id: &str, status: &str, archived: bool, platforms: &[&str]) -> CustomAppEntry {
        let mut item = make_blank_draft_item();
        item.id = id.to_string();
        item.name = format!("App {id}");
        item.owner = "acme".to_string();
        item.repo = id.split('/').nth(1).unwrap_or("app").to_string();
        item.platforms = platforms.iter().map(|s| (*s).to_string()).collect();
        CustomAppEntry {
            id: id.to_string(),
            item,
            status: status.to_string(),
            pr_url: if status == "submitted" {
                Some("https://github.com/superMC5657/yezi-catalog/issues/1".to_string())
            } else {
                None
            },
            created_at: 100,
            updated_at: 100,
            archived,
        }
    }

    #[test]
    fn dangling_selection_falls_back_to_first_entry_in_bucket() {
        let entries = vec![
            sample_entry("acme/d1", "draft", false, &["windows"]),
            sample_entry("acme/d2", "draft", false, &["windows"]),
        ];
        assert_eq!(
            resolve_selected_entry(&entries, Some("acme/d2"), false).map(|e| e.id),
            Some("acme/d2".to_string())
        );
        assert_eq!(
            resolve_selected_entry(&entries, Some("acme/gone"), false).map(|e| e.id),
            Some("acme/d1".to_string())
        );
        assert!(resolve_selected_entry(&entries, Some("acme/d1"), true).is_none());
        assert!(resolve_selected_entry(&[], Some("acme/d1"), false).is_none());
    }

    #[gpui::test]
    fn initial_bucket_waits_for_loaded_entries_before_locking(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            crate::theme::init(cx);
            AppStore::init(cx)
        });
        store.update(cx, |s, cx| {
            s.library.custom_app_entries = None;
            s.navigation.current_view = ViewType::Pending;
            cx.notify();
        });
        let window = cx.add_window(|window, cx| PendingView::new(store.clone(), window, cx));
        let view = window.root(cx).unwrap();
        view.read_with(cx, |v, _| {
            assert!(!v.initial_bucket_picked);
            assert_eq!(v.active_bucket(), PendingBucket::Draft);
        });

        store.update(cx, |s, cx| {
            s.library.custom_app_entries = Some(vec![sample_entry(
                "acme/c1",
                "collected",
                false,
                &["windows"],
            )]);
            cx.notify();
        });
        cx.run_until_parked();
        view.read_with(cx, |v, _| {
            assert!(v.initial_bucket_picked);
            assert_eq!(v.active_bucket(), PendingBucket::ToSubmit);
        });
    }

    #[gpui::test]
    fn pending_tab_counts_match_buckets_and_sidebar_pending_count(cx: &mut TestAppContext) {
        let store = cx.new(|cx| AppStore::new(cx));
        let entries = vec![
            sample_entry("acme/d1", "draft", false, &["windows"]),
            sample_entry("acme/c1", "collected", false, &["windows", "linux"]),
            sample_entry("acme/s1", "submitted", false, &["windows"]),
            sample_entry("acme/a1", "submitted", true, &["windows"]),
        ];

        store.update(cx, |s, cx| {
            s.library.custom_app_entries = Some(entries.clone());
            s.navigation = NavigationStore::new();
            s.navigation.current_view = ViewType::Pending;
            cx.notify();
        });

        store.read_with(cx, |s, _| {
            let buckets =
                partition_pending_entries(&entries, &s.platform_filter.selected_platforms);
            assert_eq!(buckets.draft.len(), buckets.filtered_counts.draft);
            assert_eq!(buckets.to_submit.len(), buckets.filtered_counts.to_submit);
            assert_eq!(buckets.submitted.len(), buckets.filtered_counts.submitted);
            assert_eq!(buckets.archived.len(), buckets.filtered_counts.archived);
            assert_eq!(
                buckets.filtered_counts.unarchived_total(),
                s.sidebar_pending_count()
            );
        });
    }
}
