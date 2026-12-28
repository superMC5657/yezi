/**
 * 广场讨论状态：主帖加载 / 强刷序列防竞态、评论游标续拉、匿名 REST 顶帖数夹紧，
 * 评论 / 回复 / 表情 / 顶帖写入的树形纯函数 reducer；加载与写入结果经
 * `LaunchpadFeedActions` 写回广场清单。
 */
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { repositoryStar } from '../../services/repositoryStar';
import { tauriApi } from '../../services/api';
import { notifyToast } from '../../useToasts';
import type {
  LaunchpadDiscussionComment,
  LaunchpadDiscussionDetail,
  LaunchpadEntry,
  LaunchpadReactionContent,
  LaunchpadReactionGroup,
  LaunchpadReactionResult,
  LaunchpadUpvoteResult,
} from '../../types';
import { hasDiscussion, type DiscussionStatePatch, type LaunchpadFeedActions } from './useLaunchpadFeed';

/* 纯函数 reducer */

/** 续页评论按 id 去重追加。 */
export function mergeComments(
  prev: LaunchpadDiscussionComment[],
  next: LaunchpadDiscussionComment[],
): LaunchpadDiscussionComment[] {
  const seen = new Set(prev.map((c) => c.id));
  return [...prev, ...next.filter((c) => {
    if (seen.has(c.id)) return false;
    seen.add(c.id);
    return true;
  })];
}

/** 在评论树（含二级回复）中按 id 改写单条评论。 */
function patchComment(
  list: LaunchpadDiscussionComment[],
  id: string,
  patch: (c: LaunchpadDiscussionComment) => LaunchpadDiscussionComment,
): LaunchpadDiscussionComment[] {
  return list.map((c) => (c.id === id ? patch(c) : { ...c, replies: patchComment(c.replies, id, patch) }));
}

/** 新评论上屏：`threadId` 为一级评论 id 时挂为二级回复，否则追加为一级评论。 */
export function appendComment(
  detail: LaunchpadDiscussionDetail,
  created: LaunchpadDiscussionComment,
  threadId?: string,
): LaunchpadDiscussionDetail {
  const comments = threadId
    ? detail.comments.map((c) => (c.id === threadId ? { ...c, replies: mergeComments(c.replies, [created]) } : c))
    : mergeComments(detail.comments, [created]);
  return { ...detail, comments, comments_total: created.comments_total ?? null };
}

/** 顶帖降级为 👍 Reaction 时，以返回计数改写主帖的 `THUMBS_UP` 表情组。 */
export function applyThumbsUpFallback(
  detail: LaunchpadDiscussionDetail,
  res: LaunchpadUpvoteResult,
): LaunchpadDiscussionDetail {
  if (res.mode !== 'reaction') return detail;
  const rest = (detail.reaction_groups ?? []).filter((g) => g.content !== 'THUMBS_UP');
  const thumbs: LaunchpadReactionGroup = {
    content: 'THUMBS_UP',
    count: res.upvote_count,
    viewer_has_reacted: res.viewer_has_upvoted,
  };
  return { ...detail, viewer_can_upvote: false, reaction_groups: res.upvote_count > 0 ? [thumbs, ...rest] : rest };
}

/** 表情回应结果写回主帖或评论树。 */
function applyReactionResult(
  detail: LaunchpadDiscussionDetail,
  subjectId: string,
  { reaction_groups: groups, topic_vote: vote }: LaunchpadReactionResult,
): LaunchpadDiscussionDetail {
  if (detail.id === subjectId) {
    return {
      ...detail,
      reaction_groups: groups,
      ...(vote ? {
        viewer_can_upvote: false,
        upvote_count: vote.upvote_count,
        viewer_has_upvoted: vote.viewer_has_upvoted,
      } : {}),
    };
  }
  return {
    ...detail,
    comments: patchComment(detail.comments, subjectId, (c) => ({ ...c, reaction_groups: groups })),
  };
}

/**
 * 主帖顶帖展示值：匿名 REST（`auth_required_for_write`）缺原生顶帖数，只作下界，
 * 不把卡片已知的顶帖数降回 0，本人顶帖态沿用卡片值（未登录恒为 false）。
 */
export function resolveDiscussionVotes(
  d: LaunchpadDiscussionDetail,
  known: { upvotes: number; upvoted: boolean },
  loggedIn: boolean,
): { upvotes: number; upvoted: boolean } {
  if (!d.auth_required_for_write) return { upvotes: d.upvote_count, upvoted: d.viewer_has_upvoted };
  return { upvotes: Math.max(known.upvotes, d.upvote_count), upvoted: loggedIn ? known.upvoted : false };
}

/* Hook */

interface UseLaunchpadDiscussionParams {
  entry: LaunchpadEntry;
  loggedIn: boolean;
  /** 登录身份键：变化即重拉讨论。 */
  authKey: string;
  actions: Pick<LaunchpadFeedActions, 'upvote' | 'isUpvoting' | 'patchDiscussionState' | 'beginDiscussionWrite' | 'pendingDiscussion'>;
}

export function useLaunchpadDiscussion({ entry, loggedIn, authKey, actions }: UseLaunchpadDiscussionParams) {
  const { t } = useTranslation();
  const [detail, setDetail] = useState<LaunchpadDiscussionDetail | null>(null);
  // 没有绑定讨论时不发请求，弹窗只显示清单里的内容。
  const bound = hasDiscussion(entry);
  const [loading, setLoading] = useState(bound);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [loadingMore, setLoadingMore] = useState(false);
  const [upvoteCount, setUpvoteCount] = useState(entry.discussion_upvotes);
  const [upvoted, setUpvoted] = useState(Boolean(entry.viewer_has_upvoted));
  const [votingComments, setVotingComments] = useState<ReadonlySet<string>>(() => new Set());
  const [reactingSubjects, setReactingSubjects] = useState<ReadonlySet<string>>(() => new Set());
  const [sending, setSending] = useState(false);

  const appId = entry.summary.id;
  const { discussion_repo: repo, discussion_number: number } = entry;
  const ctxRef = useRef({ entry, loggedIn, actions });
  ctxRef.current = { entry, loggedIn, actions };
  const fetchSeqRef = useRef(0);
  const detailRef = useRef<LaunchpadDiscussionDetail | null>(null);
  detailRef.current = detail;

  const writeBack = useCallback((patch: DiscussionStatePatch) => {
    const { entry: e, actions: a } = ctxRef.current;
    a.patchDiscussionState(e.summary.id, patch, e);
  }, []);

  const applyDetail = useCallback(
    (d: LaunchpadDiscussionDetail) => {
      setDetail(d);
      // 匿名空壳无计数口径：保留卡片展示值。
      if (!d.id || d.is_stale) return;
      const { entry: e, loggedIn: li } = ctxRef.current;
      const votes = resolveDiscussionVotes(
        d,
        { upvotes: e.discussion_upvotes, upvoted: Boolean(e.viewer_has_upvoted) },
        li,
      );
      setUpvoteCount(votes.upvotes);
      setUpvoted(votes.upvoted);
      writeBack({
        upvotes: votes.upvotes,
        commentsCount: d.comments_total,
        viewerHasUpvoted: votes.upvoted,
        nodeId: d.id,
      });
    },
    [writeBack],
  );

  useLayoutEffect(() => {
    const seq = ++fetchSeqRef.current;
    detailRef.current = null;
    setDetail(null);
    setSending(false);
    setLoadingMore(false);
    setVotingComments(new Set());
    setReactingSubjects(new Set());
    setUpvoteCount(ctxRef.current.entry.discussion_upvotes);
    setUpvoted(Boolean(ctxRef.current.loggedIn && ctxRef.current.entry.viewer_has_upvoted));
    if (bound && loggedIn && (ctxRef.current.entry.summary.forge ?? 'github') === 'github') {
      void repositoryStar(appId, authKey).catch(() => {});
    }
    setLoading(bound);
    setRefreshing(false);
    setError(null);
    if (!bound) return;
    const open = async () => {
      const { entry: current, actions: feed } = ctxRef.current;
      let pending = feed.pendingDiscussion(current);
      const revalidate = Boolean(pending);
      while (pending) {
        await pending;
        if (fetchSeqRef.current !== seq) return;
        pending = feed.pendingDiscussion(current);
      }
      try {
        const d = revalidate
          ? await tauriApi.getLaunchpadDiscussion(repo, number, undefined, true)
          : await tauriApi.getLaunchpadDiscussion(repo, number);
        if (fetchSeqRef.current === seq) applyDetail(d);
      } catch (e) {
        if (fetchSeqRef.current === seq) setError(String(e));
      } finally {
        if (fetchSeqRef.current === seq) setLoading(false);
      }
    };
    void open();
    return () => {
      fetchSeqRef.current += 1;
    };
  }, [bound, repo, number, authKey, appId, loggedIn, applyDetail]);

  useEffect(() => {
    setUpvoteCount(entry.discussion_upvotes);
    setUpvoted(loggedIn && Boolean(entry.viewer_has_upvoted));
  }, [entry.discussion_upvotes, entry.viewer_has_upvoted, loggedIn]);

  const refresh = useCallback(async () => {
    if (!bound || loading || refreshing || sending || votingComments.size || reactingSubjects.size || actions.isUpvoting(appId)) return;
    const seq = ++fetchSeqRef.current;
    const hadDetail = detailRef.current !== null;
    setLoadingMore(false);
    setRefreshing(true);
    if (loggedIn && (ctxRef.current.entry.summary.forge ?? 'github') === 'github') {
      void repositoryStar(appId, authKey).catch(() => {});
    }
    if (!hadDetail) setError(null);
    try {
      const d = await tauriApi.getLaunchpadDiscussion(repo, number, undefined, true);
      if (fetchSeqRef.current !== seq) return;
      setError(null);
      applyDetail(d);
    } catch (e) {
      if (fetchSeqRef.current !== seq) return;
      if (hadDetail) notifyToast(t('launchpad.load_failed', { error: String(e) }), 'error');
      else setError(String(e));
    } finally {
      if (fetchSeqRef.current === seq) setRefreshing(false);
    }
  }, [bound, loading, refreshing, sending, votingComments, reactingSubjects, actions, appId, authKey, loggedIn, repo, number, applyDetail, t]);

  const loadMore = useCallback(async () => {
    const cur = detailRef.current;
    if (!cur?.has_next_page || !cur.end_cursor || loadingMore || refreshing) return;
    const seq = fetchSeqRef.current;
    setLoadingMore(true);
    try {
      const page = await tauriApi.getLaunchpadDiscussion(repo, number, cur.end_cursor);
      if (fetchSeqRef.current !== seq) return;
      setDetail((prev) =>
        prev
          ? {
              ...prev,
              comments: mergeComments(prev.comments, page.comments),
              has_next_page: page.has_next_page,
              end_cursor: page.end_cursor,
            }
          : prev,
      );
    } catch (e) {
      if (fetchSeqRef.current === seq) notifyToast(t('launchpad.load_failed', { error: String(e) }), 'error');
    } finally {
      if (fetchSeqRef.current === seq) setLoadingMore(false);
    }
  }, [loadingMore, refreshing, repo, number, t]);

  const toggleUpvote = useCallback(async () => {
    const { entry: e, actions: a } = ctxRef.current;
    if (loading || refreshing || reactingSubjects.has(detailRef.current?.id ?? '')) return;
    const seq = fetchSeqRef.current;
    const res = await a.upvote(e, {
      subjectId: detailRef.current?.id || e.discussion_node_id,
      currentlyUpvoted: upvoted,
    });
    if (!res || fetchSeqRef.current !== seq) return;
    setUpvoteCount(res.upvote_count);
    setUpvoted(res.viewer_has_upvoted);
    setDetail((prev) => (prev ? applyThumbsUpFallback({ ...prev, viewer_has_upvoted: res.viewer_has_upvoted, upvote_count: res.upvote_count }, res) : prev));
  }, [upvoted, loading, refreshing, reactingSubjects]);

  const toggleReaction = useCallback(
    async (subjectId: string, content: LaunchpadReactionContent, currentlyReacted: boolean) => {
      if (refreshing || reactingSubjects.has(subjectId) || (detailRef.current?.id === subjectId && actions.isUpvoting(appId))) return;
      const seq = fetchSeqRef.current;
      const finish = actions.beginDiscussionWrite(ctxRef.current.entry,
        detailRef.current?.id === subjectId ? 'topic' : `reaction:${subjectId}`);
      if (!finish) return;
      setReactingSubjects((s) => new Set(s).add(subjectId));
      try {
        const receipt = await tauriApi.toggleLaunchpadReaction({
          discussionRepo: repo,
          discussionNumber: number,
          subjectId,
          content,
          currentlyReacted,
        });
        const vote = receipt.topic_vote;
        const accepted = finish(vote ? { upvotes: vote.upvote_count, viewerHasUpvoted: vote.viewer_has_upvoted } : undefined);
        if (!accepted || fetchSeqRef.current !== seq) return;
        if (vote) {
          setUpvoteCount(vote.upvote_count);
          setUpvoted(vote.viewer_has_upvoted);
        }
        setDetail((prev) => (prev ? applyReactionResult(prev, subjectId, receipt) : prev));
      } catch (e) {
        if (finish() && fetchSeqRef.current === seq) notifyToast(t('launchpad.reaction_failed', { error: String(e) }), 'error');
      } finally {
        if (fetchSeqRef.current === seq) setReactingSubjects((s) => {
          const next = new Set(s);
          next.delete(subjectId);
          return next;
        });
      }
    },
    [reactingSubjects, refreshing, actions, appId, repo, number, t],
  );

  const toggleCommentUpvote = useCallback(
    async (c: LaunchpadDiscussionComment) => {
      if (refreshing || votingComments.has(c.id)) return;
      const seq = fetchSeqRef.current;
      const finish = actions.beginDiscussionWrite(ctxRef.current.entry, `vote:${c.id}`);
      if (!finish) return;
      setVotingComments((s) => new Set(s).add(c.id));
      try {
        const res = await tauriApi.toggleLaunchpadCommentUpvote({
          discussionRepo: repo,
          discussionNumber: number,
          commentId: c.id,
          currentlyUpvoted: c.viewer_has_upvoted,
        });
        if (!finish() || fetchSeqRef.current !== seq) return;
        setDetail((prev) =>
          prev
            ? {
                ...prev,
                comments: patchComment(prev.comments, c.id, (x) => ({
                  ...x,
                  upvote_count: res.upvote_count,
                  viewer_has_upvoted: res.viewer_has_upvoted,
                })),
              }
            : prev,
        );
      } catch (e) {
        if (finish() && fetchSeqRef.current === seq) notifyToast(t('launchpad.upvote_failed', { error: String(e) }), 'error');
      } finally {
        if (fetchSeqRef.current === seq) setVotingComments((s) => {
          const next = new Set(s);
          next.delete(c.id);
          return next;
        });
      }
    },
    [votingComments, refreshing, repo, number, actions, t],
  );

  /** 发表评论或回复；成功上屏、写回评论数并返回新评论，失败提示并返回 `null`。 */
  const sendComment = useCallback(
    async (body: string, threadId?: string): Promise<LaunchpadDiscussionComment | null> => {
      const cur = detailRef.current;
      if (!body || sending || !cur || refreshing) return null;
      const seq = fetchSeqRef.current;
      const finish = actions.beginDiscussionWrite(ctxRef.current.entry, 'post');
      if (!finish) return null;
      setSending(true);
      try {
        const created = await tauriApi.addLaunchpadComment({
          discussionRepo: repo,
          discussionNumber: number,
          discussionId: cur.id || ctxRef.current.entry.discussion_node_id,
          body,
          replyToId: threadId,
        });
        const accepted = finish({ commentsCount: created.comments_total ?? null });
        if (!accepted || fetchSeqRef.current !== seq) return null;
        setDetail((prev) => (prev ? appendComment(prev, created, threadId) : prev));
        return created;
      } catch (e) {
        if (finish() && fetchSeqRef.current === seq) notifyToast(t('launchpad.comment_failed', { error: String(e) }), 'error');
        return null;
      } finally {
        if (fetchSeqRef.current === seq) setSending(false);
      }
    },
    [sending, refreshing, repo, number, actions, t],
  );

  return {
    appId,
    detail,
    loading,
    refreshing,
    error,
    loadingMore,
    upvoteCount,
    upvoted,
    upvoting: actions.isUpvoting(appId),
    votingComments,
    reactingSubjects,
    sending,
    refresh,
    loadMore,
    toggleUpvote,
    toggleReaction,
    toggleCommentUpvote,
    sendComment,
  };
}
