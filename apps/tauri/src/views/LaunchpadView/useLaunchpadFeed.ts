/**
 * 广场清单状态：清单加载与后台脉冲合并、`mutationVer` 版本栅栏、一键 Star、
 * 卡片与讨论弹窗共用的顶帖动作，以及讨论状态的唯一写回口 `patchDiscussionState`。
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { discussionKey, useDiscussionWrites } from './useDiscussionWrites';
import { beginRepositoryStarPulse, repositoryStar, subscribeRepositoryStar } from '../../services/repositoryStar';
import { tauriApi } from '../../services/api';
import { notifyToast } from '../../useToasts';
import { zlogWarn } from '../../lib/z-log';
import type {
  LaunchpadEntry,
  LaunchpadFeedResponse,
  LaunchpadPulseItem,
  LaunchpadUpvoteResult,
} from '../../types';

/** 评论数未附带时保留原值；null 表示现有计数已不可信。 */
export interface DiscussionStatePatch {
  nodeId?: string;
  upvotes?: number;
  commentsCount?: number | null;
  viewerHasUpvoted?: boolean;
}

/** 顶帖参数：缺省取条目上的节点 id 与本人顶帖态。 */
export interface UpvoteOptions {
  subjectId?: string | null;
  currentlyUpvoted?: boolean;
}

/** 卡片与讨论弹窗共用的广场写动作。 */
export interface LaunchpadFeedActions extends Pick<ReturnType<typeof useDiscussionWrites>, 'beginDiscussionWrite' | 'pendingDiscussion'> {
  isStarring(id: string): boolean;
  isUpvoting(id: string): boolean;
  toggleStar(entry: LaunchpadEntry): Promise<void>;
  /** 顶帖 / 取消：成功写回清单并返回结果；失败提示并返回 `null`。 */
  upvote(entry: LaunchpadEntry, opts?: UpvoteOptions): Promise<LaunchpadUpvoteResult | null>;
  patchDiscussionState(id: string, patch: DiscussionStatePatch, origin: LaunchpadEntry): void;
}

interface LaunchpadFeedState extends LaunchpadFeedActions {
  feed: LaunchpadFeedResponse | null;
  allEntries: LaunchpadEntry[];
  loading: boolean;
  error: string | null;
  load(forceRefresh: boolean): void;
}

interface UseLaunchpadFeedParams {
  loggedIn: boolean;
  /** 登录身份键：变化即重拉清单。 */
  authKey: string;
  /** 未登录 Star 时引导账号设置。 */
  onRequireLogin: () => void;
}

type EntryPatch = (e: LaunchpadEntry) => LaunchpadEntry;

function patchFeedEntry(
  feed: LaunchpadFeedResponse | null,
  id: string,
  patch: EntryPatch,
): LaunchpadFeedResponse | null {
  if (!feed) return feed;
  const key = id.toLowerCase();
  const apply = (list: LaunchpadEntry[]) => list.map((e) => (e.summary.id.toLowerCase() === key ? patch(e) : e));
  return { ...feed, spotlight: apply(feed.spotlight), items: apply(feed.items) };
}

/** 讨论补丁应用到条目（未登录时本人顶帖态恒为 false）。 */
export function applyDiscussionPatch(e: LaunchpadEntry, patch: DiscussionStatePatch, loggedIn: boolean): LaunchpadEntry {
  const comments = patch.commentsCount === undefined ? e.discussion_comments_count : patch.commentsCount;
  return {
    ...e,
    discussion_node_id: patch.nodeId || e.discussion_node_id,
    discussion_upvotes: patch.upvotes ?? e.discussion_upvotes,
    discussion_comments_count: comments,
    viewer_has_upvoted: loggedIn ? (patch.viewerHasUpvoted ?? e.viewer_has_upvoted) : false,
  };
}

/** 后台脉冲并入条目：局部缺失的计数保留原值。 */
function mergePulse(e: LaunchpadEntry, p: LaunchpadPulseItem, loggedIn: boolean): LaunchpadEntry {
  const sameThread = e.discussion_number === p.discussion_number
    && e.discussion_repo.toLowerCase() === p.discussion_repo.toLowerCase();
  return {
    ...e,
    ...(sameThread && {
      discussion_node_id: p.discussion_node_id ?? e.discussion_node_id,
      discussion_upvotes: p.discussion_upvotes ?? e.discussion_upvotes,
      discussion_comments_count: p.comments_unavailable ? null : (p.discussion_comments_count ?? e.discussion_comments_count),
      viewer_has_upvoted: loggedIn ? (p.viewer_has_upvoted ?? e.viewer_has_upvoted) : false,
    }),
    viewer_has_starred: loggedIn && (p.viewer_has_starred ?? e.viewer_has_starred),
    summary: {
      ...e.summary,
      stars: p.stars ?? e.summary.stars,
      forks: p.forks ?? e.summary.forks,
      latest_version: p.latest_version || e.summary.latest_version,
    },
  };
}

function withId(set: ReadonlySet<string>, id: string, on: boolean): ReadonlySet<string> {
  if (set.has(id) === on) return set;
  const next = new Set(set);
  if (on) next.add(id);
  else next.delete(id);
  return next;
}

export function hasDiscussion(entry: LaunchpadEntry): boolean {
  const { discussion_number: n, discussion_repo: repo, discussion_url: url } = entry;
  if (!Number.isInteger(n) || n < 1 || n > 2147483647 || repo.includes('..') || repo.split('/').includes('.')
    || !/^[a-z0-9_.-]+\/[a-z0-9_.-]+$/i.test(repo)) return false;
  return !url || url.replace(/\/$/, '').toLowerCase() === ('https://github.com/' + repo + '/discussions/' + n).toLowerCase();
}

/** 卡片只展示系统浏览器可打开的讨论链接。 */
export function discussionLink(entry: LaunchpadEntry): string | null {
  if ((entry.discussion_repo || entry.discussion_number) && !hasDiscussion(entry)) return null;
  const link = entry.discussion_url.trim();
  if (/^https?:\/\/[^\s\x00-\x1f\x7f]+$/i.test(link)) {
    try {
      const url = new URL(link);
      if (url.hostname && !url.username && !url.password) return link;
    } catch { /* 无有效外链时回落到绑定的讨论。 */ }
  }
  return hasDiscussion(entry)
    ? `https://github.com/${entry.discussion_repo}/discussions/${entry.discussion_number}`
    : null;
}

export function useLaunchpadFeed({ loggedIn, authKey, onRequireLogin }: UseLaunchpadFeedParams): LaunchpadFeedState {
  const { t } = useTranslation();
  const [feed, setFeed] = useState<LaunchpadFeedResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [starring, setStarring] = useState<ReadonlySet<string>>(() => new Set());
  const reqRef = useRef(0);
  const account = useRef(0);
  /** 每条目本地写入版本：后台脉冲只覆盖其发起后未被本地改写的条目。 */
  const mutationVerRef = useRef<Map<string, number>>(new Map());
  const loggedInRef = useRef(loggedIn);
  loggedInRef.current = loggedIn;
  const starringRef = useRef(starring);
  const onRequireLoginRef = useRef(onRequireLogin);
  onRequireLoginRef.current = onRequireLogin;

  const writeEntry = useCallback((id: string, patch: EntryPatch) => {
    const key = id.toLowerCase();
    mutationVerRef.current.set(key, (mutationVerRef.current.get(key) ?? 0) + 1);
    setFeed((f) => patchFeedEntry(f, id, patch));
  }, []);

  const patchDiscussionState = useCallback(
    (id: string, patch: DiscussionStatePatch, origin: LaunchpadEntry) => {
      const viewer = account.current;
      writeEntry(id, (e) => viewer !== account.current || discussionKey(origin) !== discussionKey(e)
        ? e : applyDiscussionPatch(e, patch, loggedInRef.current));
    },
    [writeEntry],
  );

  const publishDiscussionWrite = useCallback((entry: LaunchpadEntry, patch: DiscussionStatePatch) => {
    writeEntry(entry.summary.id, (current) => discussionKey(current) === discussionKey(entry)
      ? applyDiscussionPatch(current, patch, loggedInRef.current)
      : current);
  }, [writeEntry]);
  const { beginDiscussionWrite, pendingDiscussion, busyTopics } = useDiscussionWrites(authKey, publishDiscussionWrite);

  const load = useCallback((forceRefresh: boolean) => {
    const req = ++reqRef.current;
    const snapVer = new Map(mutationVerRef.current);
    setLoading(true);
    setError(null);
    tauriApi
      .getLaunchpadFeed(forceRefresh)
      .then((res) => {
        if (reqRef.current !== req) return;
        setFeed((prev) => {
          if (!prev) return res;
          const existing = new Map([...prev.spotlight, ...prev.items].map((e) => [e.summary.id.toLowerCase(), e]));
          const preserve = (e: LaunchpadEntry) => {
            const key = e.summary.id.toLowerCase();
            const old = existing.get(key);
            if (!old || snapVer.get(key) === mutationVerRef.current.get(key)) return e;
            const sameThread = discussionKey(e) === discussionKey(old);
            return {
              ...e,
              summary: { ...e.summary, stars: old.summary.stars },
              viewer_has_starred: old.viewer_has_starred,
              ...(sameThread && {
                viewer_has_upvoted: old.viewer_has_upvoted,
                discussion_upvotes: old.discussion_upvotes,
                discussion_comments_count: old.discussion_comments_count,
              }),
            };
          };
          return { ...res, spotlight: res.spotlight.map(preserve), items: res.items.map(preserve) };
        });
        if (res.spotlight.length + res.items.length === 0) return;
        const acceptStar = beginRepositoryStarPulse(authKey);
        void tauriApi
          .syncLaunchpadDiscussions(forceRefresh)
          .then((pulses) => {
            if (reqRef.current !== req || pulses.length === 0) return;
            // Resolve eligibility once, outside React's replayable state updater. The same
            // pulse updates both the card and the detail's session-scoped Star display.
            const ids = new Set([...res.spotlight, ...res.items].map((e) => e.summary.id.toLowerCase()));
            const byId = new Map<string, LaunchpadPulseItem>();
            for (const p of pulses) {
              const key = p.id.toLowerCase();
              if (!ids.has(key) || mutationVerRef.current.get(key) !== snapVer.get(key)) continue;
              byId.set(key, acceptStar(p)
                ? p : { ...p, stars: null, viewer_has_starred: null });
            }
            const merge = (list: LaunchpadEntry[]) =>
              list.map((e) => {
                const p = byId.get(e.summary.id.toLowerCase());
                return p ? mergePulse(e, p, loggedInRef.current) : e;
              });
            setFeed((prev) => (prev ? { ...prev, spotlight: merge(prev.spotlight), items: merge(prev.items) } : prev));
          })
          .catch((err) => {
            zlogWarn(`[launchpad] syncLaunchpadDiscussions failed: ${String(err)}`);
          });
      })
      .catch((e) => {
        if (reqRef.current !== req) return;
        setFeed(null);
        setError(String(e));
      })
      .finally(() => {
        if (reqRef.current === req) setLoading(false);
      });
  }, [authKey]);

  useEffect(() => {
    account.current += 1;
    setFeed((previous) => {
      if (!previous) return null;
      const reset = (e: LaunchpadEntry) => ({ ...e, viewer_has_starred: false, viewer_has_upvoted: false });
      return { ...previous, spotlight: previous.spotlight.map(reset), items: previous.items.map(reset) };
    });
    starringRef.current = new Set();
    setStarring(new Set());
    mutationVerRef.current.clear();
    const unsubscribe = subscribeRepositoryStar(authKey, ({ id, authKey: viewer, receipt, pending, unavailable }) => {
      if (viewer !== authKey) return;
      setStarring((ids) => withId(ids, id.toLowerCase(), loggedInRef.current && (pending || unavailable)));
      if (!receipt) return;
      writeEntry(id, (e) => ({
        ...e,
        viewer_has_starred: loggedInRef.current && receipt.starred,
        summary: { ...e.summary, stars: receipt.stars ?? e.summary.stars },
      }));
    });
    load(false);
    return () => {
      reqRef.current += 1;
      account.current += 1;
      unsubscribe();
    };
  }, [load, authKey, writeEntry]);

  const toggleStar = useCallback(
    async (entry: LaunchpadEntry) => {
      const id = entry.summary.id;
      if (!loggedInRef.current) {
        notifyToast(t('launchpad.login_required'), 'info');
        onRequireLoginRef.current();
        return;
      }
      if (starringRef.current.has(id)) return;
      const viewer = account.current;
      starringRef.current = withId(starringRef.current, id, true);
      try {
        const res = await repositoryStar(id, authKey, !entry.viewer_has_starred);
        if (viewer === account.current && res?.warning) notifyToast(res.warning, 'warning');
      } catch (e) {
        if (viewer === account.current) notifyToast(t('launchpad.star_failed', { error: String(e) }), 'error');
      } finally {
        if (viewer === account.current) {
          starringRef.current = withId(starringRef.current, id, false);
        }
      }
    },
    [t, authKey],
  );

  const upvote = useCallback(
    async (entry: LaunchpadEntry, opts?: UpvoteOptions): Promise<LaunchpadUpvoteResult | null> => {
      if (!hasDiscussion(entry)) return null;
      const finish = beginDiscussionWrite(entry, 'topic');
      if (!finish) return null;
      try {
        const res = await tauriApi.toggleLaunchpadUpvote({
          discussionRepo: entry.discussion_repo,
          discussionNumber: entry.discussion_number,
          subjectId: opts?.subjectId || entry.discussion_node_id,
          currentlyUpvoted: opts?.currentlyUpvoted ?? Boolean(entry.viewer_has_upvoted),
        });
        return finish({ upvotes: res.upvote_count, viewerHasUpvoted: res.viewer_has_upvoted }) ? res : null;
      } catch (e) {
        if (finish()) notifyToast(t('launchpad.upvote_failed', { error: String(e) }), 'error');
        return null;
      }
    },
    [beginDiscussionWrite, t],
  );

  const allEntries = useMemo(() => (feed ? [...feed.spotlight, ...feed.items] : []), [feed]);
  const isStarring = useCallback((id: string) => starring.has(id.toLowerCase()), [starring]);
  const upvoting = useMemo(() => new Set(allEntries
    .filter((e) => busyTopics.has(discussionKey(e)))
    .map((e) => e.summary.id)), [allEntries, busyTopics]);
  const isUpvoting = useCallback((id: string) => upvoting.has(id), [upvoting]);

  return {
    feed,
    allEntries,
    loading,
    error,
    load,
    isStarring,
    isUpvoting,
    toggleStar,
    upvote,
    beginDiscussionWrite,
    pendingDiscussion,
    patchDiscussionState,
  };
}
