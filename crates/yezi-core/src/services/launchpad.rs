//! 广场（Launchpad）服务门面：参数透传至 `crate::launchpad` 领域接口。

/// 离页后重新使用内存快照时与数据库采用同一个截止点。
pub fn current_snapshot(cached_at: i64, now: i64) -> bool {
    cached_at > now.saturating_sub(crate::db::launchpad::LAUNCHPAD_SNAPSHOT_RETENTION_SECS)
}

#[test]
fn snapshot_boundary_is_exclusive() {
    let now = 100 + crate::db::launchpad::LAUNCHPAD_SNAPSHOT_RETENTION_SECS;
    assert!(current_snapshot(101, now));
    assert!(!current_snapshot(100, now));
    assert!(!current_snapshot(99, now));
}

use crate::launchpad::discussion::LaunchpadDiscussions;
pub use crate::launchpad::submission::{validate_launchpad_invites, LaunchpadInviteValidation};
use crate::launchpad::{
    LaunchpadDiscussionComment, LaunchpadDiscussionDetail, LaunchpadFeedResponse,
    LaunchpadPreflightResult, LaunchpadPulseItem, LaunchpadReactionResult, LaunchpadUpvoteResult,
};
use crate::AppState;

pub(super) fn discussions(state: &AppState) -> LaunchpadDiscussions<'_> {
    LaunchpadDiscussions {
        db: &state.db,
        client: crate::shared_http_client(),
        api_base: crate::github::GITHUB_API_BASE,
        request: state.social_request(false),
    }
}

/// 广场讨论 Emoji Reaction 类型枚举（对应 GitHub GraphQL `ReactionContent`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReactionContent {
    ThumbsUp,
    ThumbsDown,
    Laugh,
    Hooray,
    Confused,
    Heart,
    Rocket,
    Eyes,
}

impl ReactionContent {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ThumbsUp => "THUMBS_UP",
            Self::ThumbsDown => "THUMBS_DOWN",
            Self::Laugh => "LAUGH",
            Self::Hooray => "HOORAY",
            Self::Confused => "CONFUSED",
            Self::Heart => "HEART",
            Self::Rocket => "ROCKET",
            Self::Eyes => "EYES",
        }
    }
}

/// 广场清单：按需拉取（启动阶段不预取），失败降级本地快照。
pub async fn get_launchpad_feed(
    state: &AppState,
    force_refresh: bool,
) -> crate::AppResult<LaunchpadFeedResponse> {
    Ok(state
        .scope(crate::launchpad::feed::load_feed(state, force_refresh))
        .await?)
}

/// 广场实时讨论脉冲：批量拉取顶帖数、评论数、本人顶帖态与源仓星数并落盘。
pub async fn sync_launchpad_discussions(
    state: &AppState,
    force_refresh: bool,
) -> crate::AppResult<Vec<LaunchpadPulseItem>> {
    let cfg = &crate::config::get_project_config().launchpad;
    let request = state.social_request(true);
    let items = state
        .scope(crate::launchpad::pulse::sync_discussions(
            &state.db,
            &state.catalog,
            &crate::shared_http_client(),
            crate::github::GITHUB_API_BASE,
            cfg.default_source_url.trim(),
            request,
            force_refresh,
        ))
        .await
        .inspect_err(|e| {
            let reason = crate::log_support::short_reason(e);
            log::warn!(target: "launchpad", "discussion pulse sync failed: {}", reason);
        })?;
    Ok(items)
}

/// 讨论详情：已登录走 GraphQL；未登录走匿名 REST 只读降级。
pub async fn get_launchpad_discussion(
    state: &AppState,
    discussion_repo: String,
    discussion_number: u64,
    cursor: Option<String>,
    force_refresh: bool,
) -> crate::AppResult<LaunchpadDiscussionDetail> {
    let force = force_refresh;
    state
        .scope(discussions(state).get(
            &discussion_repo,
            discussion_number,
            cursor.as_deref(),
            force,
        ))
        .await
        .map_err(Into::into)
}

/// 发表评论或回复（需登录）。
pub async fn add_launchpad_comment(
    state: &AppState,
    discussion_repo: String,
    discussion_number: u64,
    discussion_id: Option<String>,
    body: String,
    reply_to_id: Option<String>,
) -> crate::AppResult<LaunchpadDiscussionComment> {
    let (id, reply) = (discussion_id.as_deref(), reply_to_id.as_deref());
    state
        .scope(discussions(state).add_comment(
            &discussion_repo,
            discussion_number,
            id,
            &body,
            reply,
        ))
        .await
        .map_err(Into::into)
}

/// 主帖 `+1` 顶帖 / 取消顶帖（需登录）。
pub async fn toggle_launchpad_upvote(
    state: &AppState,
    discussion_repo: String,
    discussion_number: u64,
    subject_id: Option<String>,
    currently_upvoted: bool,
) -> crate::AppResult<LaunchpadUpvoteResult> {
    let subject = subject_id.as_deref();
    state
        .scope(discussions(state).toggle_upvote(
            &discussion_repo,
            discussion_number,
            subject,
            currently_upvoted,
        ))
        .await
        .map_err(Into::into)
}

/// 一级评论 `+1` 顶帖 / 取消顶帖（需登录）。
pub async fn toggle_launchpad_comment_upvote(
    state: &AppState,
    discussion_repo: String,
    discussion_number: u64,
    comment_id: String,
    currently_upvoted: bool,
) -> crate::AppResult<LaunchpadUpvoteResult> {
    let (id, upvoted) = (comment_id.as_str(), currently_upvoted);
    state
        .scope(discussions(state).toggle_comment_upvote(
            &discussion_repo,
            discussion_number,
            id,
            upvoted,
        ))
        .await
        .map_err(Into::into)
}

/// 讨论主帖 / 评论（含二级回复）Emoji Reaction 切换（需登录）。
pub async fn toggle_launchpad_reaction(
    state: &AppState,
    discussion_repo: String,
    discussion_number: u64,
    subject_id: String,
    content: ReactionContent,
    currently_reacted: bool,
) -> crate::AppResult<LaunchpadReactionResult> {
    let (subject, reacted) = (subject_id.as_str(), currently_reacted);
    state
        .scope(discussions(state).toggle_reaction(
            &discussion_repo,
            discussion_number,
            subject,
            content.as_str(),
            reacted,
        ))
        .await
        .map_err(Into::into)
}

/// 广场应用内投稿预检（只读）。
pub async fn preflight_launchpad_submission(
    state: &AppState,
    repo_url: String,
    custom_icon_url: Option<String>,
) -> crate::AppResult<LaunchpadPreflightResult> {
    let icon = custom_icon_url.as_deref();
    state
        .scope(crate::launchpad::preflight::preflight_submission(
            state, &repo_url, icon,
        ))
        .await
        .map_err(Into::into)
}

/// 仅构造预填链接；打开外部浏览器由各端单独发起。
pub fn build_launchpad_issue_url(
    base_issue_url: Option<&str>,
    form: &crate::launchpad::submission::LaunchpadSubmitForm,
    target: &crate::launchpad::submission::LaunchpadIssueTarget,
) -> crate::AppResult<String> {
    let base = base_issue_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            &crate::config::get_project_config()
                .launchpad
                .submit_issue_url
        });
    crate::launchpad::submission::build_issue_url(base, form, target)
        .map_err(crate::AppError::invalid_input)
}
