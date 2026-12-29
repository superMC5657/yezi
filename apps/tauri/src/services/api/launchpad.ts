import { getLaunchpadSubmitIssueUrl } from '../../config/projectConfig';
import type { LaunchpadSubmitFormInput, LaunchpadTarget } from '../../utils/launchpadSubmit';
import type {
  LaunchpadDiscussionComment,
  LaunchpadDiscussionDetail,
  LaunchpadFeedResponse,
  LaunchpadPreflightResult,
  LaunchpadPulseItem,
  LaunchpadReactionContent,
  LaunchpadReactionResult,
  LaunchpadUpvoteResult,
} from '../../types';
import { CMD } from '../api';
import { tauriInvoke } from './client';

/** 广场清单（后端按需拉取，失败降级本地快照并置 `is_stale`）。 */
export async function getLaunchpadFeed(forceRefresh = false): Promise<LaunchpadFeedResponse> {
  const res = await tauriInvoke<LaunchpadFeedResponse>(CMD.getLaunchpadFeed, { forceRefresh });
  return {
    ...res,
    spotlight: Array.isArray(res?.spotlight) ? res.spotlight : [],
    items: Array.isArray(res?.items) ? res.items : [],
    is_stale: res?.is_stale === true,
  };
}

/** 广场卡片讨论脉冲：从 GitHub Discussions 拉取最新顶帖数、评论数、已顶态与源仓统计并落库。 */
export async function syncLaunchpadDiscussions(
  forceRefresh = false,
): Promise<LaunchpadPulseItem[]> {
  const res = await tauriInvoke<LaunchpadPulseItem[]>(CMD.syncLaunchpadDiscussions, {
    forceRefresh,
  });
  return Array.isArray(res) ? res : [];
}

/** 讨论详情：已登录走 GraphQL，未登录为匿名只读降级（`auth_required_for_write`）。 */
export async function getLaunchpadDiscussion(
  discussionRepo: string,
  discussionNumber: number,
  cursor?: string | null,
  forceRefresh = false,
): Promise<LaunchpadDiscussionDetail> {
  return tauriInvoke<LaunchpadDiscussionDetail>(CMD.getLaunchpadDiscussion, {
    discussionRepo,
    discussionNumber,
    ...(cursor ? { cursor } : {}),
    forceRefresh,
  });
}

interface AddLaunchpadCommentArgs {
  discussionRepo: string;
  discussionNumber: number;
  discussionId?: string | null;
  body: string;
  replyToId?: string | null;
}

export async function addLaunchpadComment(
  args: AddLaunchpadCommentArgs,
): Promise<LaunchpadDiscussionComment> {
  return tauriInvoke<LaunchpadDiscussionComment>(CMD.addLaunchpadComment, {
    discussionRepo: args.discussionRepo,
    discussionNumber: args.discussionNumber,
    discussionId: args.discussionId ?? undefined,
    body: args.body,
    replyToId: args.replyToId ?? undefined,
  });
}

interface ToggleLaunchpadUpvoteArgs {
  discussionRepo: string;
  discussionNumber: number;
  subjectId?: string | null;
  currentlyUpvoted: boolean;
}

export async function toggleLaunchpadUpvote(
  args: ToggleLaunchpadUpvoteArgs,
): Promise<LaunchpadUpvoteResult> {
  return tauriInvoke<LaunchpadUpvoteResult>(CMD.toggleLaunchpadUpvote, {
    discussionRepo: args.discussionRepo,
    discussionNumber: args.discussionNumber,
    subjectId: args.subjectId ?? undefined,
    currentlyUpvoted: args.currentlyUpvoted,
  });
}

interface ToggleLaunchpadCommentUpvoteArgs {
  discussionRepo: string;
  discussionNumber: number;
  commentId: string;
  currentlyUpvoted: boolean;
}

/** 一级评论原生顶帖 / 取消顶帖（不影响讨论主帖计数）。 */
export async function toggleLaunchpadCommentUpvote(
  args: ToggleLaunchpadCommentUpvoteArgs,
): Promise<LaunchpadUpvoteResult> {
  return tauriInvoke<LaunchpadUpvoteResult>(CMD.toggleLaunchpadCommentUpvote, {
    discussionRepo: args.discussionRepo,
    discussionNumber: args.discussionNumber,
    commentId: args.commentId,
    currentlyUpvoted: args.currentlyUpvoted,
  });
}

interface ToggleLaunchpadReactionArgs {
  discussionRepo: string;
  discussionNumber: number;
  subjectId: string;
  content: LaunchpadReactionContent;
  currentlyReacted: boolean;
}

/** 讨论主帖 / 评论（含二级回复）Emoji Reaction 切换。 */
export async function toggleLaunchpadReaction(
  args: ToggleLaunchpadReactionArgs,
): Promise<LaunchpadReactionResult> {
  return tauriInvoke<LaunchpadReactionResult>(CMD.toggleLaunchpadReaction, {
    discussionRepo: args.discussionRepo,
    discussionNumber: args.discussionNumber,
    subjectId: args.subjectId,
    content: args.content,
    currentlyReacted: args.currentlyReacted,
  });
}

/** 广场应用内投稿预检（只读核验坐标、投稿许可、Release 安装包与图标）。 */
export async function preflightLaunchpadSubmission(
  repoUrl: string,
  customIconUrl?: string,
): Promise<LaunchpadPreflightResult> {
  const cleanIcon = customIconUrl?.trim();
  return tauriInvoke<LaunchpadPreflightResult>(CMD.preflightLaunchpadSubmission, {
    repoUrl,
    ...(cleanIcon ? { customIconUrl: cleanIcon } : {}),
  });
}

export interface LaunchpadInviteValidation {
  discord_valid: boolean;
  qq_valid: boolean;
}

export function validateLaunchpadInvites(discordInviteUrl: string, qqGroupUrl: string) {
  return tauriInvoke<LaunchpadInviteValidation>(CMD.validateLaunchpadInvites, {
    discordInviteUrl,
    qqGroupUrl,
  });
}

/** 只在确认时调用；原始表单与匹配的预检快照交由核心校验并生成链接。 */
export async function buildLaunchpadIssueUrl(
  baseIssueUrl: string | undefined,
  form: LaunchpadSubmitFormInput,
  preflight: LaunchpadTarget,
): Promise<string> {
  return tauriInvoke<string>(CMD.buildLaunchpadIssueUrl, {
    baseIssueUrl: baseIssueUrl?.trim() || getLaunchpadSubmitIssueUrl(),
    form: { ...form, makerNoteEn: form.makerNoteEn ?? '', customIconUrl: form.customIconUrl ?? '' },
    target: {
      ok: preflight.ok,
      canonicalId: preflight.canonical_id,
      forge: preflight.forge,
      expiresAt: preflight.expires_at,
      forgeHost: preflight.forge_host,
      owner: preflight.owner,
      repo: preflight.repo,
      resolvedIconUrl: preflight.resolved_icon_url,
    },
  });
}
