//! 广场项目的 GitHub 讨论。
//!
//! - 调用 `get_launchpad_discussion(repo, number)`（已登录走 GraphQL，未登录自动降级匿名 REST 只读）；
//! - 主贴与全部评论复用 `MarkdownView`（ADR-0025 全图走 `AssetImageCache`）；
//! - 支持主贴/评论顶帖、8 种 GitHub Reaction、底部分层评论框以及未登录跳转 `#settings-account`。

use crate::app_runtime::{spawn_core, TaskSlot, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    localized_category_label, resolve_verified_badge_variant, skeleton_box, AppIconFrame,
    AppIconFrameSize, CachedAvatar, CountBadge, MarkdownRepoContext, MarkdownView, StatusBanner,
    StatusTag, VerifiedBadge, VerifiedBadgeSize,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::developer_profile::model::format_relative_push_time;
use crate::modals::{modal_icon_button, ModalShell, ModalSize};
use crate::stores::{AppStore, AssetImageCache, OpenModal, ViewFocus, ViewType};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::views::launchpad::launchpad_card::{resolve_maker_note, MakerHome};
use crate::views::launchpad::LaunchpadView;
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, transparent_black, AnyElement, App,
    AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::HashSet;
use std::sync::Arc;
use yezi_core::launchpad::{
    LaunchpadDiscussionComment, LaunchpadDiscussionDetail, LaunchpadReactionGroup,
    LaunchpadReactionResult,
};
use yezi_core::services::ReactionContent;

mod model;
mod view;

#[cfg(test)]
pub(crate) mod tests;

use model::*;

enum DiscussionUpdate {
    Replace(LaunchpadDiscussionDetail),
    Append(LaunchpadDiscussionDetail),
    Created(Option<String>, LaunchpadDiscussionComment),
}

struct CommentTarget {
    repo: String,
    number: u64,
    discussion_id: Option<String>,
    reply_to_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ComposerPopover {
    Image,
    Emoji,
}

pub(super) const COMPOSER_EMOJIS: &[&str] = &[
    "👍", "❤️", "🎉", "🚀", "👀", "🔥", "✨", "😄", "👏", "🙌", "💡", "🤔", "😮", "😅", "🙏", "💯",
    "🐛", "⚡",
];

pub struct LaunchpadDiscussionModal {
    discussion_read: TaskSlot,
    comments_read: TaskSlot,
    app_store: Entity<AppStore>,
    discussion_repo: String,
    discussion_number: u64,
    app_id: Option<String>,
    source: gpui::WeakEntity<LaunchpadView>,
    reads_closed: bool,
    read_epoch: u64,
    req_seq: u64,
    waiting_for_vote: bool,
    login_nudged: bool,
    loading: bool,
    refreshing: bool,
    loading_more: bool,
    error: Option<String>,
    detail: Option<LaunchpadDiscussionDetail>,
    documents:
        std::collections::HashMap<String, crate::components::markdown_view::MarkdownDocument>,
    open_reaction_for: Option<String>,
    voting_comments: HashSet<String>,
    reacting_subjects: HashSet<String>,
    upvoting_topic: bool,
    sending_comment: bool,
    reply_to: Option<ReplyTarget>,
    composer_input: Entity<TextareaState>,
    image_url_input: Entity<InputState>,
    image_alt_input: Entity<InputState>,
    image_url_error: Option<String>,
    composer_preview: bool,
    composer_preview_doc: Option<crate::components::markdown_view::MarkdownDocument>,
    composer_popover: Option<ComposerPopover>,
    draft_text: String,
    draft_needs_confirmation: bool,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for LaunchpadDiscussionModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl LaunchpadDiscussionModal {
    pub fn new(
        app_store: Entity<AppStore>,
        source: gpui::WeakEntity<LaunchpadView>,
        discussion_repo: String,
        discussion_number: u64,
        app_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = Locale::current(cx);
        let composer_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder(t(locale, "launchpad.comment_placeholder"))
        });
        let image_url_input = cx.new(|cx| InputState::new(window, cx).placeholder("https://..."));
        let image_alt_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "launchpad.image_alt_default"))
        });
        let sub_input = cx.subscribe_in(
            &composer_input,
            window,
            |this, st, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.draft_text = st.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let sub_store = cx.observe(&app_store, |_, _, cx| {
            cx.notify();
        });
        let account = cx.subscribe_in(
            &app_store,
            window,
            |this, _, event: &crate::stores::AppEvent, window, cx| {
                if matches!(event, crate::stores::AppEvent::OAuthChanged) {
                    this.reset_discussion(window, cx);
                    this.draft_text.clear();
                    this.draft_needs_confirmation = false;
                    this.composer_input
                        .update(cx, |input, cx| input.set_value(String::new(), window, cx));
                    this.load_discussion(false, cx);
                    cx.notify();
                }
            },
        );
        let mut subs = vec![sub_input, sub_store, account];
        if let Some(view) = source.upgrade() {
            subs.push(cx.observe_in(&view, window, |this, source, window, cx| {
                if this.sync_binding(window, cx) {
                    this.load_discussion(false, cx);
                } else if this.waiting_for_vote && !this.card_vote_pending(cx) {
                    this.waiting_for_vote = false;
                    this.load_discussion(true, cx);
                }
                if let Some(entry) = this
                    .app_id
                    .as_deref()
                    .and_then(|id| source.read(cx).discussion_entry(id))
                    .filter(|entry| this.same_discussion(entry))
                {
                    if let Some(detail) = &mut this.detail {
                        if !this.upvoting_topic && !detail.is_stale && !detail.id.is_empty() {
                            detail.upvote_count = entry.discussion_upvotes;
                            detail.viewer_has_upvoted = entry.viewer_has_upvoted;
                        }
                    }
                }
                cx.notify();
            }));
        }

        let mut modal = Self {
            discussion_read: TaskSlot::default(),
            comments_read: TaskSlot::default(),
            app_store,
            discussion_repo,
            discussion_number,
            app_id,
            source,
            reads_closed: false,
            read_epoch: 0,
            req_seq: 0,
            waiting_for_vote: false,
            login_nudged: false,
            loading: false,
            refreshing: false,
            loading_more: false,
            error: None,
            detail: None,
            documents: Default::default(),
            open_reaction_for: None,
            voting_comments: HashSet::new(),
            reacting_subjects: HashSet::new(),
            upvoting_topic: false,
            sending_comment: false,
            reply_to: None,
            composer_input,
            image_url_input,
            image_alt_input,
            image_url_error: None,
            composer_preview: false,
            composer_preview_doc: None,
            composer_popover: None,
            draft_text: String::new(),
            draft_needs_confirmation: false,
            focus_handle: cx.focus_handle(),
            _subscriptions: subs,
        };
        modal.sync_binding(window, cx);
        modal.load_discussion(false, cx);
        modal
    }

    fn toggle_app_star(&mut self, cx: &mut Context<Self>) {
        if self.app_store.read(cx).library.active_login().is_none() {
            self.open_account_settings(cx);
            return;
        }
        if let Some(id) = &self.app_id {
            let _ = self
                .source
                .update(cx, |view, cx| view.handle_toggle_star(id, cx));
        }
    }

    fn preview_document(&mut self) -> Option<crate::components::markdown_view::MarkdownDocument> {
        if !self.composer_preview {
            return None;
        }
        if self.draft_text.trim().is_empty() {
            self.composer_preview_doc = None;
            return None;
        }
        if !self
            .composer_preview_doc
            .as_ref()
            .is_some_and(|doc| doc.matches(&self.draft_text))
        {
            self.composer_preview_doc = Some(self.draft_text.clone().into());
        }
        self.composer_preview_doc.clone()
    }

    fn edit_composer(
        &mut self,
        edit: ComposerEdit<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = Locale::current(cx);
        self.draft_text = self.composer_input.update(cx, |input, cx| {
            let change = edit.change(&input.value(), input.selected_range(), locale);
            input.set_selected_range(change.range, cx);
            input.replace(change.text, window, cx);
            input.set_selected_range(change.selection, cx);
            input.focus(window, cx);
            input.value().to_string()
        });
        self.composer_preview = false;
        self.composer_popover = None;
        cx.notify();
    }

    pub fn insert_image_from_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = Locale::current(cx);
        let url = self.image_url_input.read(cx).value().trim().to_string();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            self.image_url_error = Some(t(locale, "launchpad.image_url_invalid").to_string());
            cx.notify();
            return;
        }
        let alt_raw = self.image_alt_input.read(cx).value().trim().to_string();
        let alt = if alt_raw.is_empty() {
            t(locale, "launchpad.image_alt_default").to_string()
        } else {
            alt_raw
        };
        let snippet = format!("![{alt}]({url})\n");
        self.composer_popover = None;
        self.clear_image_inputs(window, cx);
        self.edit_composer(ComposerEdit::Image(&snippet), window, cx);
    }

    fn clear_image_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.image_url_error = None;
        self.image_url_input
            .update(cx, |st, cx| st.set_value(String::new(), window, cx));
        self.image_alt_input
            .update(cx, |st, cx| st.set_value(String::new(), window, cx));
    }

    pub fn can_write(&self, cx: &App) -> bool {
        let oauth = self.app_store.read(cx).library.oauth_user.as_ref();
        let logged_in = oauth.is_some_and(|u| !u.is_expired);
        logged_in
            && self.binding_is_current(cx)
            && !self.refreshing
            && self
                .detail
                .as_ref()
                .is_some_and(|d| !d.auth_required_for_write && !d.locked)
    }

    fn same_discussion(&self, entry: &yezi_core::launchpad::LaunchpadEntry) -> bool {
        self.discussion_number == entry.discussion_number
            && self
                .discussion_repo
                .eq_ignore_ascii_case(&entry.discussion_repo)
    }

    /// 同批次中清单可以先于观察器更新。写入和回执都要对照此刻的项目绑定。
    fn binding_is_current(&self, cx: &App) -> bool {
        let (Some(source), Some(id)) = (self.source.upgrade(), self.app_id.as_deref()) else {
            return true;
        };
        source
            .read(cx)
            .discussion_binding(id)
            .is_none_or(|(repo, number)| {
                self.discussion_number == number && self.discussion_repo.eq_ignore_ascii_case(repo)
            })
    }

    fn accepts_receipt(&self, seq: u64, cx: &App) -> bool {
        self.req_seq == seq && self.binding_is_current(cx)
    }

    /// 没有绑定讨论的项目只显示清单内容。
    fn has_discussion(&self) -> bool {
        self.discussion_number > 0 && !self.discussion_repo.trim().is_empty()
    }

    fn sync_write_lifetime(&self, cx: &mut Context<Self>) {
        let pending = self.upvoting_topic
            || self.sending_comment
            || !self.voting_comments.is_empty()
            || !self.reacting_subjects.is_empty();
        let held = pending.then(|| cx.entity());
        let _ = self.source.update(cx, |source, cx| {
            source.track_discussion_write(
                &self.discussion_repo,
                self.discussion_number,
                self.app_id.as_deref(),
                held,
                cx,
            );
        });
    }

    fn reset_pending_actions(&mut self) {
        self.loading_more = false;
        self.open_reaction_for = None;
        self.voting_comments.clear();
        self.reacting_subjects.clear();
        self.upvoting_topic = false;
        self.sending_comment = false;
    }

    fn reset_discussion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.req_seq += 1;
        self.read_epoch = self.read_epoch.wrapping_add(1);
        self.discussion_read.cancel();
        self.comments_read.cancel();
        self.waiting_for_vote = false;
        self.login_nudged = false;
        self.detail = None;
        self.documents.clear();
        self.reset_pending_actions();
        // 旧写入的回执已作废，在替换坐标前释放旧讨论的保留引用。
        self.sync_write_lifetime(cx);
        self.loading = false;
        self.refreshing = false;
        self.error = None;
        self.reply_to = None;
        self.composer_preview = false;
        self.composer_preview_doc = None;
        self.composer_popover = None;
        self.clear_image_inputs(window, cx);
    }

    fn sync_binding(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (Some(source), Some(id)) = (self.source.upgrade(), self.app_id.as_deref()) else {
            return false;
        };
        let Some((repo, number)) = source.read(cx).discussion_binding(id) else {
            return false;
        };
        if number == self.discussion_number && repo.eq_ignore_ascii_case(&self.discussion_repo) {
            return false;
        }
        let repo = repo.to_owned();
        self.reset_discussion(window, cx);
        self.draft_needs_confirmation = !self.draft_text.trim().is_empty();
        self.discussion_repo = repo;
        self.discussion_number = number;
        true
    }

    pub(crate) fn close_reads(&mut self) {
        self.reads_closed = true;
        self.read_epoch = self.read_epoch.wrapping_add(1);
        self.discussion_read.cancel();
        self.comments_read.cancel();
        self.waiting_for_vote = false;
        self.loading = false;
        self.refreshing = false;
        self.loading_more = false;
        // req_seq also protects write receipts. A retained write still has to
        // settle and release this controller after the modal has closed.
    }

    pub(crate) fn reopen_reads(&mut self) {
        self.reads_closed = false;
    }

    pub fn load_discussion(&mut self, force_refresh: bool, cx: &mut Context<Self>) {
        if self.reads_closed || !self.has_discussion() {
            return;
        }
        if force_refresh
            && (self.refreshing
                || self.sending_comment
                || self.upvoting_topic
                || !self.voting_comments.is_empty()
                || !self.reacting_subjects.is_empty())
        {
            return;
        }
        if self.card_vote_pending(cx) {
            self.waiting_for_vote = true;
            self.loading = true;
            cx.notify();
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.comments_read.cancel();
        self.loading_more = false;
        self.reset_pending_actions();
        if let Some(id) = self.app_id.as_deref() {
            self.app_store.update(cx, |store, cx| {
                store.request_repository_star(id, None, cx, |_| {});
            });
        }
        self.req_seq += 1;
        let seq = self.req_seq;
        let read_epoch = self.read_epoch;
        let repo = self.discussion_repo.clone();
        let num = self.discussion_number;
        if force_refresh {
            self.refreshing = true;
        } else {
            self.loading = true;
        }
        self.error = None;
        cx.notify();

        let task = spawn_core(
            cx,
            async move {
                core.launchpad()
                    .get_launchpad_discussion(&repo, num, None, force_refresh)
                    .await
            },
            move |this, res, cx| this.finish_discussion_read(seq, read_epoch, res, cx),
        );
        self.discussion_read.replace(task);
    }

    fn finish_discussion_read(
        &mut self,
        seq: u64,
        read_epoch: u64,
        result: yezi_core::AppResult<LaunchpadDiscussionDetail>,
        cx: &mut Context<Self>,
    ) {
        if self.reads_closed || self.read_epoch != read_epoch || !self.accepts_receipt(seq, cx) {
            return;
        }
        self.loading = false;
        self.refreshing = false;
        match result {
            Ok(detail) => self.apply_detail(detail, cx),
            Err(err) => {
                self.error = Some(err.to_string());
                cx.notify();
            }
        }
    }

    fn update_content(&mut self, update: DiscussionUpdate, cx: &mut Context<Self>) {
        fn visit(comments: &[LaunchpadDiscussionComment], add: &mut impl FnMut(&str, &str)) {
            for comment in comments {
                add(&comment.id, &comment.body);
                visit(&comment.replies, add);
            }
        }

        let cache = AssetImageCache::try_global(cx);
        let repo = self.markdown_repo_context();
        let mut urls = HashSet::new();
        if matches!(update, DiscussionUpdate::Replace(_)) {
            self.documents.clear();
        }
        let mut add = |id: &str, body: &str| {
            self.documents.insert(id.to_owned(), body.to_owned().into());
            if cache.is_some() {
                urls.extend(crate::components::extract_markdown_image_urls(
                    body,
                    Some(&repo),
                ));
            }
        };
        match update {
            DiscussionUpdate::Replace(detail) => {
                add(&detail.id, &detail.body);
                visit(&detail.comments, &mut add);
                self.detail = Some(detail);
            }
            DiscussionUpdate::Append(mut page) => {
                let Some(cur) = self.detail.as_mut() else {
                    return;
                };
                // A comment posted while this page was loading is already on screen.
                let mut seen: HashSet<_> = cur.comments.iter().map(|c| c.id.clone()).collect();
                page.comments.retain(|c| seen.insert(c.id.clone()));
                visit(&page.comments, &mut add);
                cur.comments.extend(page.comments);
                cur.has_next_page = page.has_next_page;
                cur.end_cursor = page.end_cursor;
            }
            DiscussionUpdate::Created(parent, comment) => {
                let Some(cur) = self.detail.as_mut() else {
                    return;
                };
                visit(std::slice::from_ref(&comment), &mut add);
                insert_created_comment(cur, parent.as_deref(), comment);
            }
        }
        if let Some(cache) = cache.filter(|_| !urls.is_empty()) {
            cache.update(cx, |c, cx| {
                for url in urls {
                    c.ensure_cached(&url, self.app_id.as_deref(), cx);
                }
            });
        }
    }

    fn publish_summary(
        &self,
        vote: Option<(bool, u64)>,
        comments: Option<Option<u64>>,
        cx: &mut Context<Self>,
    ) {
        let _ = self.source.update(cx, |view, cx| {
            view.update_discussion(
                &self.discussion_repo,
                self.discussion_number,
                vote,
                comments,
                cx,
            );
        });
    }

    pub fn apply_detail(&mut self, mut detail: LaunchpadDiscussionDetail, cx: &mut Context<Self>) {
        if detail.auth_required_for_write || detail.is_stale || detail.id.is_empty() {
            if let Some(view) = self.source.upgrade() {
                if let Some(entry) = self
                    .app_id
                    .as_deref()
                    .and_then(|id| view.read(cx).discussion_entry(id))
                    .filter(|entry| self.same_discussion(entry))
                {
                    detail.upvote_count = detail.upvote_count.max(entry.discussion_upvotes);
                    detail.viewer_has_upvoted = entry.viewer_has_upvoted
                        && self.app_store.read(cx).library.active_login().is_some();
                    if detail.is_stale || detail.id.is_empty() {
                        detail.comments_total = entry.discussion_comments_count;
                    }
                }
            }
        }
        if !detail.id.is_empty() && !detail.is_stale {
            self.publish_summary(
                Some((detail.viewer_has_upvoted, detail.upvote_count)),
                Some(detail.comments_total),
                cx,
            );
        }
        self.update_content(DiscussionUpdate::Replace(detail), cx);
        self.loading = false;
        self.refreshing = false;
        self.error = None;
        cx.notify();
    }

    fn markdown_repo_context(&self) -> MarkdownRepoContext {
        if let Some((owner, repo)) = self.discussion_repo.split_once('/') {
            MarkdownRepoContext::new(owner, repo, LAUNCHPAD_FORGE_HOST, self.app_id.clone())
        } else {
            MarkdownRepoContext::new(
                "superMC5657",
                "yezi-launchpad",
                LAUNCHPAD_FORGE_HOST,
                self.app_id.clone(),
            )
        }
    }

    pub fn load_more_comments(&mut self, cx: &mut Context<Self>) {
        if self.reads_closed || self.loading || self.refreshing {
            return;
        }
        let Some(cursor) = self
            .detail
            .as_ref()
            .filter(|d| d.has_next_page)
            .and_then(|d| d.end_cursor.clone())
        else {
            return;
        };
        if self.loading_more {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let repo = self.discussion_repo.clone();
        let num = self.discussion_number;
        let seq = self.req_seq;
        let read_epoch = self.read_epoch;
        self.loading_more = true;
        cx.notify();

        let task = spawn_core(
            cx,
            async move {
                core.launchpad()
                    .get_launchpad_discussion(&repo, num, Some(&cursor), false)
                    .await
            },
            move |this, res, cx| {
                if this.reads_closed
                    || this.read_epoch != read_epoch
                    || !this.accepts_receipt(seq, cx)
                {
                    return;
                }
                this.loading_more = false;
                match res {
                    Ok(next_page) => {
                        this.update_content(DiscussionUpdate::Append(next_page), cx);
                    }
                    Err(err) => this.toast_error(err.to_string(), cx),
                }
                cx.notify();
            },
        );
        self.comments_read.replace(task);
    }

    fn card_vote_pending(&self, cx: &App) -> bool {
        self.source
            .upgrade()
            .zip(self.app_id.as_deref())
            .is_some_and(|(source, id)| source.read(cx).card_vote_pending(id))
    }

    pub fn toggle_topic_upvote(&mut self, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            self.nudge_login(cx);
            return;
        }
        if self.card_vote_pending(cx) {
            return;
        }
        if self.upvoting_topic
            || self
                .detail
                .as_ref()
                .is_some_and(|d| self.reacting_subjects.contains(&d.id))
        {
            return;
        }
        let Some(detail) = self.detail.as_ref() else {
            return;
        };
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let repo = self.discussion_repo.clone();
        let num = self.discussion_number;
        let subject_id = (!detail.id.is_empty()).then(|| detail.id.clone());
        let prev_upvoted = detail.viewer_has_upvoted;
        let seq = self.req_seq;
        self.upvoting_topic = true;
        self.sync_write_lifetime(cx);
        cx.notify();

        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .toggle_launchpad_upvote(&repo, num, subject_id.as_deref(), prev_upvoted)
                    .await
            },
            move |this, res, cx| {
                if !this.accepts_receipt(seq, cx) {
                    return;
                }
                this.upvoting_topic = false;
                match res {
                    Ok(up) => {
                        if let Some(d) = this.detail.as_mut() {
                            d.viewer_has_upvoted = up.viewer_has_upvoted;
                            d.upvote_count = up.upvote_count;
                            if up.mode == yezi_core::launchpad::LaunchpadVoteMode::Reaction {
                                d.viewer_can_upvote = false;
                                d.reaction_groups.retain(|g| g.content != "THUMBS_UP");
                                if up.upvote_count > 0 {
                                    d.reaction_groups.push(LaunchpadReactionGroup {
                                        content: "THUMBS_UP".into(),
                                        count: up.upvote_count,
                                        viewer_has_reacted: up.viewer_has_upvoted,
                                    });
                                }
                            }
                        }
                        this.publish_summary(
                            Some((up.viewer_has_upvoted, up.upvote_count)),
                            None,
                            cx,
                        );
                    }
                    Err(err) => this.toast_error(err.to_string(), cx),
                }
                this.sync_write_lifetime(cx);
                cx.notify();
            },
        )
        .detach();
    }

    pub fn toggle_comment_upvote(&mut self, comment_id: String, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            self.nudge_login(cx);
            return;
        }
        if self.voting_comments.contains(&comment_id) {
            return;
        }
        let cur_upvoted = self
            .detail
            .as_ref()
            .and_then(|d| {
                d.comments
                    .iter()
                    .flat_map(|c| std::iter::once(c).chain(c.replies.iter()))
                    .find(|c| c.id == comment_id)
            })
            .is_some_and(|c| c.viewer_has_upvoted);
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let repo = self.discussion_repo.clone();
        let num = self.discussion_number;
        let cid = comment_id.clone();
        let seq = self.req_seq;
        self.voting_comments.insert(comment_id.clone());
        self.sync_write_lifetime(cx);
        cx.notify();

        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .toggle_launchpad_comment_upvote(&repo, num, &cid, cur_upvoted)
                    .await
            },
            move |this, res, cx| {
                if !this.accepts_receipt(seq, cx) {
                    return;
                }
                this.voting_comments.remove(&comment_id);
                match res {
                    Ok(up) => {
                        if let Some(d) = this.detail.as_mut() {
                            apply_comment_upvote(
                                d,
                                &up.subject_id,
                                up.viewer_has_upvoted,
                                up.upvote_count,
                            );
                        }
                    }
                    Err(err) => this.toast_error(err.to_string(), cx),
                }
                this.sync_write_lifetime(cx);
                cx.notify();
            },
        )
        .detach();
    }

    pub fn toggle_reaction(
        &mut self,
        subject_id: String,
        content_name: &str,
        currently_reacted: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.can_write(cx) {
            self.nudge_login(cx);
            return;
        }
        let Some(content) = reaction_from_name(content_name) else {
            return;
        };
        if self.reacting_subjects.contains(&subject_id)
            || (self.detail.as_ref().is_some_and(|d| d.id == subject_id)
                && (self.upvoting_topic || self.card_vote_pending(cx)))
        {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let repo = self.discussion_repo.clone();
        let num = self.discussion_number;
        let sid = subject_id.clone();
        let seq = self.req_seq;
        self.open_reaction_for = None;
        self.reacting_subjects.insert(subject_id.clone());
        self.sync_write_lifetime(cx);
        cx.notify();

        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .toggle_launchpad_reaction(&repo, num, &sid, content, currently_reacted)
                    .await
            },
            move |this, res, cx| {
                if !this.accepts_receipt(seq, cx) {
                    return;
                }
                this.reacting_subjects.remove(&subject_id);
                match res {
                    Ok(receipt) => {
                        if let Some(d) = this.detail.as_mut() {
                            if let Some(vote) = apply_reaction_result(d, &subject_id, receipt) {
                                this.publish_summary(Some(vote), None, cx);
                            }
                        }
                    }
                    Err(err) => this.toast_error(err.to_string(), cx),
                }
                this.sync_write_lifetime(cx);
                cx.notify();
            },
        )
        .detach();
    }

    fn comment_target(&self) -> Option<CommentTarget> {
        if self.draft_needs_confirmation || !self.has_discussion() {
            return None;
        }
        let detail = self.detail.as_ref()?;
        Some(CommentTarget {
            repo: self.discussion_repo.clone(),
            number: self.discussion_number,
            discussion_id: (!detail.id.is_empty()).then(|| detail.id.clone()),
            reply_to_id: self.reply_to.as_ref().map(|r| r.thread_id.clone()),
        })
    }

    pub fn send_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            self.nudge_login(cx);
            return;
        }
        let body = self.draft_text.trim().to_string();
        if body.is_empty() || self.sending_comment {
            return;
        }
        let Some(target) = self.comment_target() else {
            return;
        };
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let reply_to_id = target.reply_to_id.clone();
        let seq = self.req_seq;
        self.sending_comment = true;
        self.sync_write_lifetime(cx);
        cx.notify();

        let wh = window.window_handle();
        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .add_launchpad_comment(
                        &target.repo,
                        target.number,
                        target.discussion_id.as_deref(),
                        &body,
                        target.reply_to_id.as_deref(),
                    )
                    .await
            },
            move |this, res, cx| this.finish_comment(seq, reply_to_id, wh, res, cx),
        )
        .detach();
    }

    fn finish_comment(
        &mut self,
        seq: u64,
        reply_to_id: Option<String>,
        window: gpui::AnyWindowHandle,
        result: yezi_core::AppResult<LaunchpadDiscussionComment>,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts_receipt(seq, cx) {
            return;
        }
        self.sending_comment = false;
        match result {
            Ok(created) => {
                self.update_content(DiscussionUpdate::Created(reply_to_id, created), cx);
                if let Some(d) = self.detail.as_ref() {
                    self.publish_summary(None, Some(d.comments_total), cx);
                }
                self.draft_text.clear();
                self.composer_preview_doc = None;
                self.reply_to = None;
                let input = self.composer_input.clone();
                let _ = window.update(cx, |_, window, cx| {
                    input.update(cx, |st, cx| st.set_value(String::new(), window, cx));
                });
            }
            Err(err) => self.toast_error(err.to_string(), cx),
        }
        self.sync_write_lifetime(cx);
        cx.notify();
    }

    fn toast_error(&self, msg: String, cx: &mut Context<Self>) {
        self.app_store
            .update(cx, |s, cx| s.emit_toast(msg, NoticeTone::Error, cx));
    }

    pub fn nudge_login(&mut self, cx: &mut Context<Self>) {
        if self.app_store.read(cx).library.active_login().is_some()
            && !self
                .detail
                .as_ref()
                .is_some_and(|d| d.auth_required_for_write)
        {
            return;
        }
        self.login_nudged = true;
        cx.notify();
    }

    pub fn open_account_settings(&mut self, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| {
            s.close_top_modal(cx);
            s.navigate_with_focus(ViewType::Settings, Some(ViewFocus::SettingsAccount), cx);
        });
    }

    pub fn open_app_detail(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.app_id.clone() else {
            return;
        };
        self.app_store.update(cx, |s, cx| {
            s.open_modal(
                OpenModal::AppDetail {
                    app_id: id,
                    force_refresh: false,
                },
                cx,
            );
        });
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| {
            s.close_top_modal(cx);
        });
    }
}
