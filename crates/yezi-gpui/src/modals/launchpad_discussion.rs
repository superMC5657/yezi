//! 广场社区讨论弹窗（`LaunchpadDiscussionModal`，对标 `main:src/views/LaunchpadView/LaunchpadDiscussionModal.tsx`）。
//!
//! - 调用 `get_launchpad_discussion(repo, number)`（已登录走 GraphQL，未登录自动降级匿名 REST 只读）；
//! - 主贴与全部评论复用 `MarkdownView`（ADR-0025 全图走 `AssetImageCache`）；
//! - 支持主贴/评论顶帖、8 种 GitHub Reaction、底部分层评论框以及未登录跳转 `#settings-account`。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    skeleton_box, CachedAvatar, CountBadge, EmptyState, MarkdownRepoContext, MarkdownView,
    StatusBanner, StatusTag,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::ModalShell;
use crate::stores::{AppStore, AssetImageCache, OpenModal, ViewFocus, ViewType};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, AppContext as _, Context, Entity,
    FocusHandle, Focusable, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::HashSet;
use std::sync::Arc;
use yezi_core::launchpad::{
    LaunchpadDiscussionComment, LaunchpadDiscussionDetail, LaunchpadReactionGroup,
};
use yezi_core::services::ReactionContent;

const REACTIONS: &[(ReactionContent, &str, &str)] = &[
    (ReactionContent::ThumbsUp, "THUMBS_UP", "👍"),
    (ReactionContent::Heart, "HEART", "❤️"),
    (ReactionContent::Rocket, "ROCKET", "🚀"),
    (ReactionContent::Hooray, "HOORAY", "🎉"),
    (ReactionContent::Laugh, "LAUGH", "😄"),
    (ReactionContent::Eyes, "EYES", "👀"),
    (ReactionContent::Confused, "CONFUSED", "😕"),
    (ReactionContent::ThumbsDown, "THUMBS_DOWN", "👎"),
];

/// 广场讨论托管于 GitHub Discussions，相对链接/图片按 github.com 解析。
const LAUNCHPAD_FORGE_HOST: &str = "github.com";

fn reaction_emoji(content: &str) -> &'static str {
    REACTIONS
        .iter()
        .find(|(_, name, _)| *name == content)
        .map(|(_, _, emoji)| *emoji)
        .unwrap_or("👍")
}

fn reaction_from_name(name: &str) -> Option<ReactionContent> {
    REACTIONS
        .iter()
        .find(|(_, n, _)| *n == name)
        .map(|(rc, _, _)| *rc)
}

fn for_each_comment_mut(
    detail: &mut LaunchpadDiscussionDetail,
    mut f: impl FnMut(&mut LaunchpadDiscussionComment),
) {
    for c in &mut detail.comments {
        f(c);
        for r in &mut c.replies {
            f(r);
        }
    }
}

fn apply_comment_upvote(
    detail: &mut LaunchpadDiscussionDetail,
    subject_id: &str,
    viewer_has_upvoted: bool,
    upvote_count: u64,
) {
    for_each_comment_mut(detail, |c| {
        if c.id == subject_id {
            c.viewer_has_upvoted = viewer_has_upvoted;
            c.upvote_count = upvote_count;
        }
    });
}

fn apply_reaction_groups(
    detail: &mut LaunchpadDiscussionDetail,
    subject_id: &str,
    groups: Vec<LaunchpadReactionGroup>,
) {
    if detail.id == subject_id {
        detail.reaction_groups = groups;
        return;
    }
    for_each_comment_mut(detail, |c| {
        if c.id == subject_id {
            c.reaction_groups = groups.clone();
        }
    });
}

/// 新评论：回复挂到父楼（找不到父楼时退化为顶层评论），并递增总数。
fn insert_created_comment(
    detail: &mut LaunchpadDiscussionDetail,
    parent_id: Option<&str>,
    created: LaunchpadDiscussionComment,
) {
    let parent = parent_id.and_then(|pid| detail.comments.iter_mut().find(|c| c.id == pid));
    match parent {
        Some(p) => p.replies.push(created),
        None => detail.comments.push(created),
    }
    detail.comments_total += 1;
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReplyTarget {
    thread_id: String,
    target_login: String,
}

pub struct LaunchpadDiscussionModal {
    app_store: Entity<AppStore>,
    discussion_repo: String,
    discussion_number: u64,
    app_id: Option<String>,
    req_seq: u64,
    loading: bool,
    refreshing: bool,
    loading_more: bool,
    error: Option<String>,
    detail: Option<LaunchpadDiscussionDetail>,
    open_reaction_for: Option<String>,
    voting_comments: HashSet<String>,
    reacting_subjects: HashSet<String>,
    upvoting_topic: bool,
    sending_comment: bool,
    reply_to: Option<ReplyTarget>,
    composer_input: Entity<InputState>,
    draft_text: String,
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
        discussion_repo: String,
        discussion_number: u64,
        app_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = Locale::current(cx);
        let composer_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "launchpad.comment_placeholder"))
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
        let sub_store = cx.observe(&app_store, |_, _, cx| cx.notify());
        let mut subs = vec![sub_input, sub_store];
        if let Some(cache) = AssetImageCache::try_global(cx) {
            subs.push(cx.observe(&cache, |_, _, cx| cx.notify()));
        }

        let mut modal = Self {
            app_store,
            discussion_repo,
            discussion_number,
            app_id,
            req_seq: 0,
            loading: false,
            refreshing: false,
            loading_more: false,
            error: None,
            detail: None,
            open_reaction_for: None,
            voting_comments: HashSet::new(),
            reacting_subjects: HashSet::new(),
            upvoting_topic: false,
            sending_comment: false,
            reply_to: None,
            composer_input,
            draft_text: String::new(),
            focus_handle: cx.focus_handle(),
            _subscriptions: subs,
        };
        modal.load_discussion(false, cx);
        modal
    }

    pub fn can_write(&self, cx: &App) -> bool {
        let oauth = self.app_store.read(cx).library.oauth_user.as_ref();
        let logged_in = oauth.is_some_and(|u| !u.is_expired);
        logged_in
            && self
                .detail
                .as_ref()
                .is_some_and(|d| !d.auth_required_for_write && !d.locked)
    }

    pub fn load_discussion(&mut self, force_refresh: bool, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.req_seq += 1;
        let seq = self.req_seq;
        let repo = self.discussion_repo.clone();
        let num = self.discussion_number;
        if force_refresh {
            self.refreshing = true;
        } else {
            self.loading = true;
        }
        self.error = None;
        cx.notify();

        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .get_launchpad_discussion(&repo, num, None, force_refresh)
                    .await
            },
            move |this, res, cx| {
                if this.req_seq != seq {
                    return;
                }
                this.loading = false;
                this.refreshing = false;
                match res {
                    Ok(detail) => {
                        this.apply_detail(detail, cx);
                    }
                    Err(err) => {
                        this.error = Some(err.to_string());
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    /// 注入讨论详情并预拉取文中/评论图片（供异步响应与单测复用）。
    pub fn apply_detail(&mut self, detail: LaunchpadDiscussionDetail, cx: &mut Context<Self>) {
        if let Some(cache) = AssetImageCache::try_global(cx) {
            let ctx = self.markdown_repo_context();
            let mut urls = Vec::new();
            urls.extend(crate::components::extract_markdown_image_urls(
                &detail.body,
                Some(&ctx),
            ));
            for c in &detail.comments {
                urls.extend(crate::components::extract_markdown_image_urls(
                    &c.body,
                    Some(&ctx),
                ));
                for r in &c.replies {
                    urls.extend(crate::components::extract_markdown_image_urls(
                        &r.body,
                        Some(&ctx),
                    ));
                }
            }
            if !urls.is_empty() {
                let app_id_opt = self.app_id.clone();
                cache.update(cx, |c, cx| {
                    for u in urls {
                        let _ = c.ensure_cached(&u, app_id_opt.as_deref(), cx);
                    }
                });
            }
        }
        self.detail = Some(detail);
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
        self.loading_more = true;
        cx.notify();

        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .get_launchpad_discussion(&repo, num, Some(&cursor), false)
                    .await
            },
            move |this, res, cx| {
                if this.req_seq != seq {
                    return;
                }
                this.loading_more = false;
                match res {
                    Ok(next_page) => {
                        if let Some(cur) = this.detail.as_mut() {
                            cur.comments.extend(next_page.comments);
                            cur.has_next_page = next_page.has_next_page;
                            cur.end_cursor = next_page.end_cursor;
                        }
                    }
                    Err(err) => this.toast_error(err.to_string(), cx),
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn toggle_topic_upvote(&mut self, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            self.nudge_login(cx);
            return;
        }
        if self.upvoting_topic {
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
        cx.notify();

        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .toggle_launchpad_upvote(&repo, num, subject_id.as_deref(), prev_upvoted)
                    .await
            },
            move |this, res, cx| {
                if this.req_seq != seq {
                    return;
                }
                this.upvoting_topic = false;
                match res {
                    Ok(up) => {
                        if let Some(d) = this.detail.as_mut() {
                            d.viewer_has_upvoted = up.viewer_has_upvoted;
                            d.upvote_count = up.upvote_count;
                        }
                    }
                    Err(err) => this.toast_error(err.to_string(), cx),
                }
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
        cx.notify();

        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .toggle_launchpad_comment_upvote(&repo, num, &cid, cur_upvoted)
                    .await
            },
            move |this, res, cx| {
                this.voting_comments.remove(&comment_id);
                if this.req_seq != seq {
                    return;
                }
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
        if self.reacting_subjects.contains(&subject_id) {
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
        cx.notify();

        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .toggle_launchpad_reaction(&repo, num, &sid, content, currently_reacted)
                    .await
            },
            move |this, res, cx| {
                this.reacting_subjects.remove(&subject_id);
                if this.req_seq != seq {
                    return;
                }
                match res {
                    Ok(groups) => {
                        if let Some(d) = this.detail.as_mut() {
                            apply_reaction_groups(d, &subject_id, groups);
                        }
                    }
                    Err(err) => this.toast_error(err.to_string(), cx),
                }
                cx.notify();
            },
        )
        .detach();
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
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let repo = self.discussion_repo.clone();
        let num = self.discussion_number;
        let disc_id = self
            .detail
            .as_ref()
            .filter(|d| !d.id.is_empty())
            .map(|d| d.id.clone());
        let reply_to_id = self.reply_to.as_ref().map(|r| r.thread_id.clone());
        let reply_target_clone = reply_to_id.clone();
        let seq = self.req_seq;
        self.sending_comment = true;
        cx.notify();

        let wh = window.window_handle();
        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .add_launchpad_comment(
                        &repo,
                        num,
                        disc_id.as_deref(),
                        &body,
                        reply_to_id.as_deref(),
                    )
                    .await
            },
            move |this, res, cx| {
                this.sending_comment = false;
                if this.req_seq != seq {
                    cx.notify();
                    return;
                }
                match res {
                    Ok(created) => {
                        if let Some(d) = this.detail.as_mut() {
                            insert_created_comment(d, reply_target_clone.as_deref(), created);
                        }
                        this.draft_text.clear();
                        this.reply_to = None;
                        let input = this.composer_input.clone();
                        let _ = wh.update(cx, |_, window, cx| {
                            input.update(cx, |st, cx| st.set_value(String::new(), window, cx));
                        });
                    }
                    Err(err) => this.toast_error(err.to_string(), cx),
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn toast_error(&self, msg: String, cx: &mut Context<Self>) {
        self.app_store
            .update(cx, |s, cx| s.emit_toast(msg, NoticeTone::Error, cx));
    }

    /// 未登录（或匿名只读）时页面已常驻登录 `StatusBanner`，此时不再叠加全局 Toast。
    fn shows_login_banner(&self, cx: &App) -> bool {
        let logged_in = self
            .app_store
            .read(cx)
            .library
            .oauth_user
            .as_ref()
            .is_some_and(|u| !u.is_expired);
        self.detail.is_some()
            && (!logged_in
                || self
                    .detail
                    .as_ref()
                    .is_some_and(|d| d.auth_required_for_write))
    }

    pub fn nudge_login(&mut self, cx: &mut Context<Self>) {
        if self.shows_login_banner(cx) {
            return;
        }
        let locale = Locale::current(cx);
        let msg = t(locale, "launchpad.login_required").to_string();
        self.app_store
            .update(cx, |s, cx| s.emit_toast(msg, NoticeTone::Info, cx));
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

    pub fn open_developer(&mut self, login: String, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| {
            s.open_modal(OpenModal::DeveloperProfile { login }, cx);
        });
    }

    pub fn open_external_url(&self, url: &str, cx: &App) {
        if let Some(global) = YeziGlobal::try_global(cx) {
            let _ = global.core.system().open_url(url);
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| {
            s.close_top_modal(cx);
        });
    }

    fn render_reaction_strip(
        &self,
        subject_id: &str,
        groups: &[LaunchpadReactionGroup],
        can_write: bool,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = &YeziTheme::global(cx).palette;
        let picker_open = self.open_reaction_for.as_deref() == Some(subject_id);
        let busy = self.reacting_subjects.contains(subject_id);
        let sid_trigger = subject_id.to_string();

        h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .when(!locked, |row| {
                row.child(
                    Button::new(SharedString::from(format!("lp-react-trig-{subject_id}")))
                        .secondary()
                        .xsmall()
                        .compact()
                        .icon(Icon::new(YeziIcon::SmilePlus).size(px(13.0)))
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !can_write {
                                this.nudge_login(cx);
                                return;
                            }
                            this.open_reaction_for =
                                if this.open_reaction_for.as_deref() == Some(&sid_trigger) {
                                    None
                                } else {
                                    Some(sid_trigger.clone())
                                };
                            cx.notify();
                        })),
                )
            })
            .when(picker_open && !locked, |row| {
                let opts: Vec<AnyElement> = REACTIONS
                    .iter()
                    .enumerate()
                    .map(|(rix, (_, name, emoji))| {
                        let reacted = groups
                            .iter()
                            .find(|g| g.content == *name)
                            .is_some_and(|g| g.viewer_has_reacted);
                        let sid_opt = subject_id.to_string();
                        let name_s = *name;
                        Button::new(SharedString::from(format!("lp-ropt-{subject_id}-{rix}")))
                            .when(reacted, |b| b.primary())
                            .when(!reacted, |b| b.ghost())
                            .xsmall()
                            .compact()
                            .label(*emoji)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_reaction(sid_opt.clone(), name_s, reacted, cx);
                            }))
                            .into_any_element()
                    })
                    .collect();
                row.child(
                    h_flex()
                        .p(px(4.0))
                        .gap(px(2.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.border_default)
                        .bg(palette.bg_card)
                        .children(opts),
                )
            })
            .children(groups.iter().filter(|g| g.count > 0).map(|g| {
                let sid_pill = subject_id.to_string();
                let content_s = g.content.clone();
                let reacted = g.viewer_has_reacted;
                Button::new(SharedString::from(format!(
                    "lp-rpill-{subject_id}-{}",
                    g.content
                )))
                .when(reacted, |b| b.primary())
                .when(!reacted, |b| b.secondary())
                .xsmall()
                .compact()
                .disabled(locked || busy)
                .label(SharedString::from(format!(
                    "{} {}",
                    reaction_emoji(&g.content),
                    g.count
                )))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_reaction(sid_pill.clone(), &content_s, reacted, cx);
                }))
            }))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_comment_card(
        &self,
        comment: &LaunchpadDiscussionComment,
        thread_id: &str,
        is_reply: bool,
        can_write: bool,
        locked: bool,
        repo_ctx: &MarkdownRepoContext,
        asset_cache: Option<&Entity<AssetImageCache>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let palette = &theme.palette;

        let login = comment
            .author
            .as_ref()
            .map(|a| a.login.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "ghost".to_string());
        let avatar_url = comment
            .author
            .as_ref()
            .map(|a| a.avatar_url.clone())
            .unwrap_or_default();
        let login_open = login.clone();
        let cid_vote = comment.id.clone();
        let voting = self.voting_comments.contains(&comment.id);
        let upvoted = comment.viewer_has_upvoted;
        let thread_owned = thread_id.to_string();
        let reply_login = login.clone();

        let md = MarkdownView::new(
            SharedString::from(format!("lp-cmt-md-{}", comment.id)),
            comment.body.clone(),
        )
        .repo_context(repo_ctx.clone())
        .when_some(asset_cache.cloned(), |v, cache| v.asset_cache(cache))
        .scrollable(false);

        let reactions_strip = self.render_reaction_strip(
            &comment.id,
            &comment.reaction_groups,
            can_write,
            locked,
            cx,
        );
        let nested_ui: Vec<AnyElement> = comment
            .replies
            .iter()
            .map(|rep| {
                self.render_comment_card(
                    rep,
                    thread_id,
                    true,
                    can_write,
                    locked,
                    repo_ctx,
                    asset_cache,
                    cx,
                )
            })
            .collect();

        v_flex()
            .w_full()
            .p(px(12.0))
            .gap(px(8.0))
            .rounded(theme.radii.md)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(if is_reply {
                palette.bg_canvas
            } else {
                palette.bg_card
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(CachedAvatar::new(login.clone(), px(22.0)).maybe_src_url(
                                (!avatar_url.is_empty()).then_some(avatar_url.as_str()),
                            ))
                            .child(
                                Button::new(SharedString::from(format!(
                                    "lp-cmt-author-{}",
                                    comment.id
                                )))
                                .ghost()
                                .xsmall()
                                .compact()
                                .label(SharedString::from(format!("@{login}")))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.open_developer(login_open.clone(), cx);
                                    },
                                )),
                            )
                            .when(!comment.author_association.is_empty(), |r| {
                                r.child(StatusTag::new(comment.author_association.clone()))
                            }),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_tertiary)
                            .child(comment.created_at.chars().take(10).collect::<String>()),
                    ),
            )
            .child(md)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new(SharedString::from(format!("lp-cmt-up-{}", comment.id)))
                            .when(upvoted, |b| b.primary())
                            .when(!upvoted, |b| b.secondary())
                            .xsmall()
                            .compact()
                            .disabled(voting)
                            .icon(Icon::new(YeziIcon::ArrowBigUp).size(px(13.0)))
                            .label(SharedString::from(comment.upvote_count.to_string()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_comment_upvote(cid_vote.clone(), cx);
                            })),
                    )
                    .when(can_write && !locked, |row| {
                        row.child(
                            Button::new(SharedString::from(format!("lp-cmt-reply-{}", comment.id)))
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(Icon::new(YeziIcon::Reply).size(px(12.0)))
                                .label(SharedString::from(t(locale, "launchpad.reply")))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.reply_to = Some(ReplyTarget {
                                        thread_id: thread_owned.clone(),
                                        target_login: reply_login.clone(),
                                    });
                                    if is_reply && !reply_login.is_empty() {
                                        let prefix = format!("@{reply_login} ");
                                        if this.draft_text.trim().is_empty() {
                                            this.draft_text = prefix.clone();
                                            this.composer_input.update(cx, |st, cx| {
                                                st.set_value(prefix, window, cx);
                                            });
                                        }
                                    }
                                    cx.notify();
                                })),
                        )
                    })
                    .child(reactions_strip),
            )
            .when(!nested_ui.is_empty(), |col| {
                col.child(
                    v_flex()
                        .w_full()
                        .pl(px(16.0))
                        .border_l_2()
                        .border_color(palette.border_subtle)
                        .gap(px(8.0))
                        .children(nested_ui),
                )
            })
            .into_any_element()
    }
}

impl Render for LaunchpadDiscussionModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let palette = &theme.palette;

        let oauth = self.app_store.read(cx).library.oauth_user.clone();
        let logged_in = oauth.as_ref().is_some_and(|u| !u.is_expired);
        let can_write = self.can_write(cx);
        let readonly_anon = !logged_in
            || self
                .detail
                .as_ref()
                .is_some_and(|d| d.auth_required_for_write);
        let asset_cache = AssetImageCache::try_global(cx);
        let repo_ctx = self.markdown_repo_context();

        let title_str = self
            .detail
            .as_ref()
            .map(|d| d.title.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{} #{}", self.discussion_repo, self.discussion_number));
        let web_url = self
            .detail
            .as_ref()
            .map(|d| d.url.clone())
            .filter(|s| !s.is_empty());

        let header = h_flex()
            .w_full()
            .px(px(24.0))
            .pt(px(16.0))
            .pb(px(12.0))
            .border_b_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_panel)
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Icon::new(YeziIcon::MessageSquare)
                            .size(px(18.0))
                            .text_color(palette.brand_primary),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.lg)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .truncate()
                            .child(title_str),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .when(self.app_id.is_some(), |r| {
                        r.child(
                            Button::new("lp-disc-open-detail")
                                .secondary()
                                .xsmall()
                                .icon(Icon::new(YeziIcon::AppWindow).size(px(12.0)))
                                .label(SharedString::from(t(locale, "app.view_details")))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_app_detail(cx);
                                })),
                        )
                    })
                    .when_some(web_url.clone(), |r, url| {
                        r.child(
                            Button::new("lp-disc-open-web")
                                .secondary()
                                .xsmall()
                                .icon(Icon::new(YeziIcon::ExternalLink).size(px(12.0)))
                                .label(SharedString::from(t(locale, "launchpad.open_on_github")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_external_url(&url, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("lp-disc-refresh")
                            .ghost()
                            .xsmall()
                            .compact()
                            .disabled(self.loading || self.refreshing)
                            .icon(Icon::new(YeziIcon::RefreshCw).size(px(13.0)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.load_discussion(true, cx);
                            })),
                    )
                    .child(
                        Button::new("lp-disc-close")
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::X).size(px(14.0)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close(cx);
                            })),
                    ),
            )
            .into_any_element();

        let body = if self.loading && self.detail.is_none() {
            v_flex()
                .w_full()
                .p(px(20.0))
                .gap(px(12.0))
                .child(skeleton_box(px(320.0).into(), px(22.0).into(), cx))
                .child(skeleton_box(px(520.0).into(), px(100.0).into(), cx))
                .child(skeleton_box(px(520.0).into(), px(80.0).into(), cx))
                .into_any_element()
        } else if let Some(err) = self.error.clone() {
            div()
                .w_full()
                .p(px(20.0))
                .child(StatusBanner::new(NoticeTone::Error, err))
                .into_any_element()
        } else if let Some(detail) = self.detail.clone() {
            let topic_upvoted = detail.viewer_has_upvoted;
            let locked = detail.locked;
            let topic_md = MarkdownView::new("lp-topic-body", detail.body.clone())
                .repo_context(repo_ctx.clone())
                .when_some(asset_cache.clone(), |v, c| v.asset_cache(c))
                .scrollable(false);

            let comments_ui: Vec<AnyElement> = detail
                .comments
                .iter()
                .map(|c| {
                    self.render_comment_card(
                        c,
                        &c.id,
                        false,
                        can_write,
                        locked,
                        &repo_ctx,
                        asset_cache.as_ref(),
                        cx,
                    )
                })
                .collect();

            v_flex()
                .w_full()
                .p(px(20.0))
                .gap(px(16.0))
                .when(readonly_anon, |col| {
                    col.child(
                        StatusBanner::new(NoticeTone::Info, t(locale, "launchpad.login_bar"))
                            .action(
                                Button::new("lp-disc-login-cta")
                                    .primary()
                                    .xsmall()
                                    .icon(Icon::new(YeziIcon::LogIn).size(px(12.0)))
                                    .label(SharedString::from(t(locale, "launchpad.go_login")))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_account_settings(cx);
                                    })),
                            ),
                    )
                })
                .child(
                    v_flex()
                        .w_full()
                        .p(px(14.0))
                        .gap(px(10.0))
                        .rounded(theme.radii.md)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_card)
                        .child(topic_md)
                        .child(
                            h_flex()
                                .w_full()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    Button::new("lp-topic-upvote-btn")
                                        .when(topic_upvoted, |b| b.primary())
                                        .when(!topic_upvoted, |b| b.secondary())
                                        .small()
                                        .compact()
                                        .disabled(self.upvoting_topic)
                                        .icon(Icon::new(YeziIcon::ArrowBigUp).size(px(14.0)))
                                        .label(SharedString::from(detail.upvote_count.to_string()))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_topic_upvote(cx);
                                        })),
                                )
                                .child(self.render_reaction_strip(
                                    &detail.id,
                                    &detail.reaction_groups,
                                    can_write,
                                    locked,
                                    cx,
                                )),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(theme.typography.sm)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(t(locale, "launchpad.comments_title")),
                        )
                        .child(CountBadge::new(detail.comments_total as usize)),
                )
                .child(if comments_ui.is_empty() {
                    EmptyState::new()
                        .icon(YeziIcon::MessageSquare)
                        .title(t(locale, "launchpad.no_comments"))
                        .into_any_element()
                } else {
                    v_flex()
                        .w_full()
                        .gap(px(10.0))
                        .children(comments_ui)
                        .into_any_element()
                })
                .when(detail.has_next_page, |col| {
                    col.child(
                        Button::new("lp-disc-load-more")
                            .secondary()
                            .small()
                            .disabled(self.loading_more)
                            .label(SharedString::from(t(
                                locale,
                                "launchpad.load_more_comments",
                            )))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.load_more_comments(cx);
                            })),
                    )
                })
                .into_any_element()
        } else {
            div().into_any_element()
        };

        // 匿名只读或锁定态隐藏可编辑发布框，仅展示只读提示或锁帖标签
        let footer = if can_write {
            let reply_label = self.reply_to.as_ref().map(|r| {
                t_args(
                    locale,
                    "launchpad.replying_to",
                    &[("login", r.target_login.as_str())],
                )
            });
            v_flex()
                .w_full()
                .px(px(20.0))
                .py(px(12.0))
                .gap(px(8.0))
                .border_t_1()
                .border_color(palette.border_subtle)
                .bg(palette.card_bg_subtle)
                .when_some(reply_label, |col, lbl| {
                    col.child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.brand_primary)
                                    .child(lbl),
                            )
                            .child(
                                Button::new("lp-disc-cancel-reply")
                                    .ghost()
                                    .xsmall()
                                    .label(SharedString::from(t(locale, "launchpad.cancel_reply")))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reply_to = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                })
                .child(
                    h_flex()
                        .w_full()
                        .items_end()
                        .gap(px(8.0))
                        .child(div().flex_1().child(Input::new(&self.composer_input)))
                        .child(
                            Button::new("lp-disc-send-btn")
                                .primary()
                                .icon(Icon::new(YeziIcon::Send).size(px(13.0)))
                                .label(SharedString::from(t(locale, "launchpad.send_comment")))
                                .disabled(self.sending_comment || self.draft_text.trim().is_empty())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.send_comment(window, cx);
                                })),
                        ),
                )
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .px(px(20.0))
                .py(px(10.0))
                .border_t_1()
                .border_color(palette.border_subtle)
                .bg(palette.card_bg_subtle)
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(theme.typography.xs)
                        .text_color(palette.text_tertiary)
                        .child(if self.detail.as_ref().is_some_and(|d| d.locked) {
                            t(locale, "launchpad.locked_notice")
                        } else {
                            t(locale, "launchpad.login_bar")
                        }),
                )
                .child(
                    Button::new("lp-disc-footer-close")
                        .secondary()
                        .xsmall()
                        .label(SharedString::from(t(locale, "launchpad.close")))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close(cx);
                        })),
                )
                .into_any_element()
        };

        ModalShell::new("yezi-launchpad-discussion-modal")
            .focus_handle(self.focus_handle.clone())
            .max_width(px(760.0))
            .max_height(Some(px(740.0)))
            .padding(px(0.0))
            .custom_header(header)
            .body(body)
            .footer(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modals::init_keybindings;
    use crate::theme;
    use gpui::{TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use yezi_core::launchpad::LaunchpadDiscussionAuthor;
    use yezi_core::oauth::OAuthUser;

    fn sample_discussion(auth_required: bool) -> LaunchpadDiscussionDetail {
        LaunchpadDiscussionDetail {
            id: "D_1".into(),
            number: 12,
            title: "Show Demo".into(),
            body: "Hello **world**".into(),
            url: "https://github.com/org/lp/discussions/12".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            locked: false,
            closed: false,
            author: Some(LaunchpadDiscussionAuthor {
                login: "maker".into(),
                avatar_url: String::new(),
                html_url: "https://github.com/maker".into(),
            }),
            category_name: "Show".into(),
            upvote_count: 7,
            viewer_has_upvoted: false,
            viewer_can_upvote: !auth_required,
            viewer_can_comment: !auth_required,
            auth_required_for_write: auth_required,
            comments_total: 1,
            has_next_page: false,
            end_cursor: None,
            reaction_groups: vec![LaunchpadReactionGroup {
                content: "ROCKET".into(),
                count: 3,
                viewer_has_reacted: false,
            }],
            comments: vec![LaunchpadDiscussionComment {
                id: "C_1".into(),
                body: "Nice release!".into(),
                created_at: "2026-01-02T00:00:00Z".into(),
                author_association: "OWNER".into(),
                author: None,
                upvote_count: 2,
                viewer_has_upvoted: false,
                reaction_groups: vec![],
                replies: vec![],
            }],
            is_stale: false,
        }
    }

    #[gpui::test]
    fn discussion_modal_enforces_anonymous_readonly_and_logged_in_write_gate(
        cx: &mut TestAppContext,
    ) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });

        let mut modal_entity = None;
        let st = store.clone();
        let handle = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let m = cx.new(|cx| {
                    LaunchpadDiscussionModal::new(
                        st,
                        "superMC5657/yezi-launchpad".into(),
                        12,
                        Some("acme/demo".into()),
                        window,
                        cx,
                    )
                });
                modal_entity = Some(m.clone());
                cx.new(|cx| Root::new(m, window, cx))
            })
            .unwrap()
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        // 1. 匿名态禁止写操作
        vcx.update(|_window, cx| {
            modal.update(cx, |m, cx| {
                m.apply_detail(sample_discussion(true), cx);
                assert!(!m.can_write(cx));
            });
        });

        // 2. 登录且解锁后允许提交评论/顶帖
        vcx.update(|_window, cx| {
            store.update(cx, |s, _| {
                s.library.oauth_user = Some(OAuthUser {
                    login: "alice".into(),
                    avatar_url: String::new(),
                    has_list_scope: false,
                    has_org_scope: true,
                    is_expired: false,
                });
            });
            modal.update(cx, |m, cx| {
                m.apply_detail(sample_discussion(false), cx);
                assert!(m.can_write(cx));
            });
        });
    }

    #[test]
    fn comment_helpers_apply_upvotes_reactions_and_replies_in_place() {
        let mut d = sample_discussion(false);
        let template = d.comments[0].clone();
        insert_created_comment(
            &mut d,
            Some("C_1"),
            LaunchpadDiscussionComment {
                id: "R_1".into(),
                ..template.clone()
            },
        );
        assert_eq!(d.comments.len(), 1);
        assert_eq!(d.comments[0].replies.len(), 1);
        assert_eq!(d.comments_total, 2);

        insert_created_comment(
            &mut d,
            Some("missing"),
            LaunchpadDiscussionComment {
                id: "C_2".into(),
                ..template.clone()
            },
        );
        assert_eq!(d.comments.len(), 2);

        apply_comment_upvote(&mut d, "R_1", true, 9);
        assert!(d.comments[0].replies[0].viewer_has_upvoted);
        assert_eq!(d.comments[0].replies[0].upvote_count, 9);
        assert!(!d.comments[0].viewer_has_upvoted);

        let groups = vec![LaunchpadReactionGroup {
            content: "HEART".into(),
            count: 1,
            viewer_has_reacted: true,
        }];
        apply_reaction_groups(&mut d, "D_1", groups.clone());
        assert_eq!(d.reaction_groups, groups);
        apply_reaction_groups(&mut d, "C_1", groups.clone());
        assert_eq!(d.comments[0].reaction_groups, groups);
    }

    #[test]
    fn markdown_context_resolves_against_github_host() {
        assert_eq!(LAUNCHPAD_FORGE_HOST, "github.com");
    }
}
