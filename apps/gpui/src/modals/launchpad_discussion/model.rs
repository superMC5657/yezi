//! `LaunchpadDiscussionModal` 的纯数据类型与无副作用辅助函数。

use super::*;

pub(super) const REACTIONS: &[(ReactionContent, &str, &str)] = &[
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
pub(super) const LAUNCHPAD_FORGE_HOST: &str = "github.com";

pub(super) fn reaction_emoji(content: &str) -> &'static str {
    REACTIONS
        .iter()
        .find(|(_, name, _)| *name == content)
        .map(|(_, _, emoji)| *emoji)
        .unwrap_or("👍")
}

pub(super) fn reaction_from_name(name: &str) -> Option<ReactionContent> {
    REACTIONS
        .iter()
        .find(|(_, n, _)| *n == name)
        .map(|(rc, _, _)| *rc)
}

pub(super) fn for_each_comment_mut(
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

pub(super) fn apply_comment_upvote(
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

pub(super) fn apply_reaction_groups(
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
pub(super) fn insert_created_comment(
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
pub(super) struct ReplyTarget {
    pub(super) thread_id: String,
    pub(super) target_login: String,
}
