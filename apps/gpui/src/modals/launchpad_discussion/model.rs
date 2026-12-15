//! `LaunchpadDiscussionModal` 的纯数据类型与无副作用辅助函数。

use super::*;
use std::ops::Range;

pub(super) const REACTIONS: &[(ReactionContent, &str, &str)] = &[
    (ReactionContent::ThumbsUp, "THUMBS_UP", "👍"),
    (ReactionContent::ThumbsDown, "THUMBS_DOWN", "👎"),
    (ReactionContent::Laugh, "LAUGH", "😄"),
    (ReactionContent::Hooray, "HOORAY", "🎉"),
    (ReactionContent::Confused, "CONFUSED", "😕"),
    (ReactionContent::Heart, "HEART", "❤️"),
    (ReactionContent::Rocket, "ROCKET", "🚀"),
    (ReactionContent::Eyes, "EYES", "👀"),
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

pub(super) fn apply_reaction_result(
    detail: &mut LaunchpadDiscussionDetail,
    subject_id: &str,
    receipt: LaunchpadReactionResult,
) -> Option<(bool, u64)> {
    apply_reaction_groups(detail, subject_id, receipt.reaction_groups);
    let vote = receipt.topic_vote.filter(|v| v.subject_id == detail.id)?;
    detail.viewer_can_upvote = false;
    detail.upvote_count = vote.upvote_count;
    detail.viewer_has_upvoted = vote.viewer_has_upvoted;
    Some((vote.viewer_has_upvoted, vote.upvote_count))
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
    detail.comments_total = created
        .comments_total
        .or_else(|| detail.comments_total.map(|n| n.saturating_add(1)));
    let parent = parent_id.and_then(|pid| detail.comments.iter_mut().find(|c| c.id == pid));
    let list = match parent {
        Some(p) => &mut p.replies,
        None => &mut detail.comments,
    };
    if !list.iter().any(|c| c.id == created.id) {
        list.push(created);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ReplyTarget {
    pub(super) thread_id: String,
    pub(super) target_login: String,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum ComposerEdit<'a> {
    Bold,
    Italic,
    Code,
    Link,
    Quote,
    List,
    Emoji(&'a str),
    Image(&'a str),
}

/// GPUI 选区和替换后的光标位置都使用 UTF-8 字节偏移。
pub(super) struct ComposerChange {
    pub range: Range<usize>,
    pub text: String,
    pub selection: Range<usize>,
}

impl ComposerEdit<'_> {
    pub fn change(self, value: &str, range: Range<usize>, locale: Locale) -> ComposerChange {
        let selected = &value[range.clone()];
        let head = &value[..range.start];
        let needs_break = !head.is_empty() && !head.ends_with('\n');
        let placeholder = match self {
            Self::Code => "code",
            Self::Link => t(locale, "launchpad.md_link_text"),
            _ => t(locale, "launchpad.md_placeholder"),
        };
        let inner = if selected.is_empty() {
            placeholder
        } else {
            selected
        };
        let wrap = |before: &str, after: &str| {
            let start = range.start + before.len();
            ComposerChange {
                range: range.clone(),
                text: format!("{before}{inner}{after}"),
                selection: start..start + inner.len(),
            }
        };
        match self {
            Self::Bold => wrap("**", "**"),
            Self::Italic => wrap("_", "_"),
            Self::Code if inner.contains('\n') => wrap("```\n", "\n```"),
            Self::Code => wrap("`", "`"),
            Self::Link => wrap("[", "](https://)"),
            Self::Quote | Self::List => {
                let prefix = if matches!(self, Self::Quote) {
                    "> "
                } else {
                    "- "
                };
                if range.is_empty() {
                    let lead = if needs_break { "\n" } else { "" };
                    return wrap(&format!("{lead}{prefix}"), "");
                }
                let start = head.rfind('\n').map_or(0, |i| i + 1);
                let text = format!(
                    "{prefix}{}",
                    value[start..range.end].replace('\n', &format!("\n{prefix}"))
                );
                ComposerChange {
                    range: start..range.end,
                    selection: start..start + text.len(),
                    text,
                }
            }
            Self::Emoji(text) | Self::Image(text) => {
                let text = if matches!(self, Self::Image(_)) && needs_break {
                    format!("\n{text}")
                } else {
                    text.to_owned()
                };
                let end = range.start + text.len();
                ComposerChange {
                    range,
                    text,
                    selection: end..end,
                }
            }
        }
    }
}
