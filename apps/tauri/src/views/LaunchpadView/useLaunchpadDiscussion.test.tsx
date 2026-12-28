/** `useLaunchpadDiscussion`：THUMBS_UP 降级、匿名 REST 顶帖数保留与评论树合并。 */
import { act, renderHook, waitFor } from '@testing-library/react';
import { applyDiscussionPatch } from './useLaunchpadFeed';
import { useDiscussionWrites } from './useDiscussionWrites';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type {
  LaunchpadDiscussionComment,
  LaunchpadDiscussionDetail,
  LaunchpadEntry,
} from '../../types';

const api = vi.hoisted(() => ({
  getLaunchpadDiscussion: vi.fn(),
  repositoryStar: vi.fn(),
  addLaunchpadComment: vi.fn(),
  toggleLaunchpadReaction: vi.fn(),
}));

vi.mock('../../services/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../services/api')>();
  return {
    ...actual,
    tauriApi: new Proxy(actual.tauriApi, {
      get: (target, prop) =>
        prop in api ? api[prop as keyof typeof api] : (target as Record<string | symbol, unknown>)[prop],
    }),
  };
});

import {
  appendComment,
  applyThumbsUpFallback,
  mergeComments,
  resolveDiscussionVotes,
  useLaunchpadDiscussion,
} from './useLaunchpadDiscussion';

function comment(id: string, replies: LaunchpadDiscussionComment[] = []): LaunchpadDiscussionComment {
  return {
    id,
    body: id,
    created_at: '',
    author_association: 'NONE',
    author: null,
    upvote_count: 0,
    viewer_has_upvoted: false,
    replies,
  };
}

function detail(overrides: Partial<LaunchpadDiscussionDetail> = {}): LaunchpadDiscussionDetail {
  return {
    id: 'D_7',
    number: 7,
    title: '',
    body: '',
    url: '',
    created_at: '',
    locked: false,
    closed: false,
    author: null,
    category_name: '',
    upvote_count: 3,
    viewer_has_upvoted: false,
    viewer_can_upvote: true,
    viewer_can_comment: true,
    auth_required_for_write: false,
    comments_total: 1,
    has_next_page: false,
    end_cursor: null,
    comments: [comment('DC_1')],
    is_stale: false,
    ...overrides,
  };
}

const entry = {
  summary: { id: 'acme/hyper' },
  discussion_repo: 'owner/launchpad',
  discussion_number: 7,
  discussion_node_id: 'D_7',
  discussion_upvotes: 5,
  discussion_comments_count: 1,
  viewer_has_upvoted: true,
} as unknown as LaunchpadEntry;

beforeEach(() => {
  vi.clearAllMocks();
});

describe('讨论树纯函数', () => {
  it('顶帖降级为 👍 Reaction 时改写主帖 THUMBS_UP 组，计数归零则移除', () => {
    const base = detail({ reaction_groups: [{ content: 'HEART', count: 1, viewer_has_reacted: false }] });
    const up = applyThumbsUpFallback(base, { subject_id: 'D_7', upvote_count: 4, viewer_has_upvoted: true, mode: 'reaction' });
    expect(up.reaction_groups).toEqual([
      { content: 'THUMBS_UP', count: 4, viewer_has_reacted: true },
      { content: 'HEART', count: 1, viewer_has_reacted: false },
    ]);
    const down = applyThumbsUpFallback(up, { subject_id: 'D_7', upvote_count: 0, viewer_has_upvoted: false, mode: 'reaction' });
    expect(down.reaction_groups).toEqual([{ content: 'HEART', count: 1, viewer_has_reacted: false }]);
    const native = { subject_id: 'D_7', upvote_count: 9, viewer_has_upvoted: true, mode: 'upvote' as const };
    expect(applyThumbsUpFallback(base, native)).toBe(base);
  });

  it('匿名 REST 顶帖数只作下界，本人顶帖态沿用卡片值（未登录恒 false）', () => {
    const anon = detail({ auth_required_for_write: true, upvote_count: 0, viewer_has_upvoted: false });
    expect(resolveDiscussionVotes(anon, { upvotes: 5, upvoted: true }, true)).toEqual({ upvotes: 5, upvoted: true });
    expect(resolveDiscussionVotes(anon, { upvotes: 5, upvoted: true }, false)).toEqual({ upvotes: 5, upvoted: false });
    const authed = detail({ upvote_count: 2, viewer_has_upvoted: true });
    expect(resolveDiscussionVotes(authed, { upvotes: 5, upvoted: false }, true)).toEqual({ upvotes: 2, upvoted: true });
  });

  it('30 行加新帖仍无总数时，详情和卡片都不从历史 0 猜 1；已证实的 0 照常显示', () => {
    const page = detail({
      comments_total: null,
      comments: Array.from({ length: 30 }, (_, i) => comment('DC_' + i)),
    });
    const updated = appendComment(page, comment('DC_new'));
    expect(updated.comments).toHaveLength(31);
    expect(updated.comments_total).toBeNull();
    const previous = { ...entry, discussion_comments_count: 0 };
    const card = applyDiscussionPatch(previous, { commentsCount: updated.comments_total }, true);
    expect(card.discussion_comments_count).toBeNull();
    expect(applyDiscussionPatch(card, { commentsCount: 0 }, true).discussion_comments_count).toBe(0);
    expect(applyDiscussionPatch(entry, { upvotes: 8 }, true).discussion_comments_count).toBe(1);
  });

  it('二级回复挂到所属线程，一级评论追加，续页按 id 去重', () => {
    const base = detail();
    const withReply = appendComment(base, { ...comment('DC_2'), comments_total: 2 }, 'DC_1');
    expect(withReply.comments[0].replies.map((c) => c.id)).toEqual(['DC_2']);
    expect(withReply.comments_total).toBe(2);
    const withTop = appendComment(withReply, comment('DC_3'));
    expect(withTop.comments.map((c) => c.id)).toEqual(['DC_1', 'DC_3']);
    expect(mergeComments(withTop.comments, [comment('DC_3'), comment('DC_4')]).map((c) => c.id)).toEqual([
      'DC_1',
      'DC_3',
      'DC_4',
    ]);
  });
});

function useTestDiscussion(authKey: string, patchDiscussionState: ReturnType<typeof vi.fn>) {
  const writes = useDiscussionWrites(authKey, (e, patch) => patchDiscussionState(e.summary.id, patch));
  const actions = { ...writes, upvote: vi.fn(), isUpvoting: () => false, patchDiscussionState };
  return useLaunchpadDiscussion({ entry, loggedIn: authKey !== '0', authKey, actions });
}

describe('useLaunchpadDiscussion', () => {
  it('不把分页小计写回卡片；仅按主帖回执决定表情是否同步顶帖', async () => {
    api.getLaunchpadDiscussion.mockResolvedValue(detail({ comments_total: null }));
    const actions = { patchDiscussionState: vi.fn() };
    const { result } = renderHook(() =>
      useTestDiscussion('1:alice', actions.patchDiscussionState),
    );
    await waitFor(() => expect(result.current.loading).toBe(false));
    expect(actions.patchDiscussionState.mock.calls[0][1]).toHaveProperty('commentsCount', null);
    api.addLaunchpadComment.mockResolvedValueOnce(comment('DC_32'));
    await act(async () => { await result.current.sendComment('hi'); });
    expect(actions.patchDiscussionState).toHaveBeenLastCalledWith('acme/hyper', { commentsCount: null });

    api.toggleLaunchpadReaction.mockResolvedValueOnce({
      reaction_groups: [{ content: 'THUMBS_UP', count: 19, viewer_has_reacted: true }],
      topic_vote: { subject_id: 'D_7', upvote_count: 19, viewer_has_upvoted: true, mode: 'reaction' },
    });
    await act(async () => { await result.current.toggleReaction('D_7', 'THUMBS_UP', false); });
    expect(result.current.upvoteCount).toBe(19);
    expect(result.current.detail?.upvote_count).toBe(19);
    expect(result.current.upvoted).toBe(true);
    expect(actions.patchDiscussionState).toHaveBeenLastCalledWith('acme/hyper', { upvotes: 19, viewerHasUpvoted: true });

    actions.patchDiscussionState.mockClear();
    api.toggleLaunchpadReaction.mockResolvedValueOnce({ reaction_groups: [], topic_vote: null });
    await act(async () => { await result.current.toggleReaction('D_7', 'THUMBS_UP', true); });
    expect(actions.patchDiscussionState).not.toHaveBeenCalled();
    expect(result.current.upvoteCount).toBe(19);
    expect(result.current.detail?.reaction_groups).toEqual([]);
  });

  it('账号切换后旧评论和点赞不得写入新会话', async () => {
    api.getLaunchpadDiscussion.mockResolvedValue(detail({ viewer_can_upvote: false }));
    let commentDone!: (result: unknown) => void;
    let reactionDone!: (result: unknown) => void;
    api.addLaunchpadComment.mockImplementationOnce(() => new Promise((resolve) => { commentDone = resolve; }));
    api.toggleLaunchpadReaction.mockImplementationOnce(() => new Promise((resolve) => { reactionDone = resolve; }));
    const actions = { patchDiscussionState: vi.fn() };
    const { result, rerender } = renderHook(({ authKey }) => useTestDiscussion(authKey, actions.patchDiscussionState),
      { initialProps: { authKey: '1:first' } });
    await waitFor(() => expect(result.current.loading).toBe(false));
    act(() => {
      void result.current.sendComment('first');
      void result.current.toggleReaction('D_7', 'THUMBS_UP', false);
    });
    rerender({ authKey: '1:second' });
    await waitFor(() => expect(result.current.loading).toBe(false));
    actions.patchDiscussionState.mockClear();
    await act(async () => {
      commentDone({ ...comment('DC_late'), comments_total: 54 });
      reactionDone({
        reaction_groups: [{ content: 'THUMBS_UP', count: 51, viewer_has_reacted: true }],
        topic_vote: { subject_id: 'D_7', upvote_count: 51, viewer_has_upvoted: true, mode: 'reaction' },
      });
    });
    expect(actions.patchDiscussionState).not.toHaveBeenCalled();
    expect(result.current.detail?.comments_total).toBe(1);
    expect(result.current.sending).toBe(false);
    expect(result.current.reactingSubjects.size).toBe(0);
    api.addLaunchpadComment.mockResolvedValueOnce({ ...comment('DC_new'), comments_total: 39 });
    await act(async () => { await result.current.sendComment('second'); });
    expect(result.current.detail?.comments_total).toBe(39);
    expect(actions.patchDiscussionState).toHaveBeenLastCalledWith('acme/hyper', { commentsCount: 39 });
  });

  it('匿名讨论载入保留卡片顶帖数并写回广场', async () => {
    api.getLaunchpadDiscussion.mockResolvedValue(
      detail({ auth_required_for_write: true, upvote_count: 0, comments_total: 4 }),
    );
    const actions = { patchDiscussionState: vi.fn() };
    const { result } = renderHook(() =>
      useTestDiscussion('0', actions.patchDiscussionState),
    );
    await waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.upvoteCount).toBe(5);
    expect(result.current.upvoted).toBe(false);
    expect(actions.patchDiscussionState).toHaveBeenCalledWith('acme/hyper', {
      upvotes: 5,
      commentsCount: 4,
      viewerHasUpvoted: false,
      nodeId: 'D_7',
    }, expect.objectContaining({ discussion_number: 7 }));
  });
});
