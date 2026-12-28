/** `useLaunchpadFeed`：后台脉冲版本栅栏不覆盖本地乐观写入，讨论状态写回口。 */
import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { LaunchpadEntry, LaunchpadFeedResponse, LaunchpadPulseItem } from '../../types';

const api = vi.hoisted(() => ({
  getLaunchpadFeed: vi.fn(),
  syncLaunchpadDiscussions: vi.fn(),
  toggleLaunchpadUpvote: vi.fn(),
  repositoryStar: vi.fn(),
  starApp: vi.fn(async () => ({})),
  unstarApp: vi.fn(async () => undefined),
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

import { useDetailStarVerify } from '../../components/AppDetailModal/useDetailStarVerify';
import { repositoryStarStatus } from '../../services/repositoryStar';
import { applyDiscussionPatch, useLaunchpadFeed, hasDiscussion, discussionLink } from './useLaunchpadFeed';

function entry(id: string, overrides: Partial<LaunchpadEntry> = {}): LaunchpadEntry {
  const [owner, repo] = id.split('/');
  return {
    summary: {
      id,
      name: repo,
      owner,
      repo,
      icon: '',
      icon_bg: '',
      description: '',
      stars: 1,
      forks: 0,
      license: 'MIT',
      latest_version: 'v1',
      category: 'dev',
      category_name: 'Dev',
      is_verified: false,
      forge: 'github',
      forge_host: 'github.com',
      homepage: null,
      platforms: ['windows'],
    },
    maker_note: '',
    maker: { login: owner, avatar_url: '', html_url: '' },
    launched_at: '2027-01-10T00:00:00Z',
    stars_7d_delta: 0,
    discussion_repo: 'owner/launchpad',
    discussion_number: 7,
    discussion_node_id: 'D_7',
    discussion_url: '',
    discussion_comments_count: 2,
    discussion_upvotes: 3,
    is_pinned: false,
    viewer_has_starred: false,
    viewer_has_upvoted: false,
    ...overrides,
  };
}

function feedOf(items: LaunchpadEntry[]): LaunchpadFeedResponse {
  return {
    spotlight: [],
    items,
    discussions_repo: 'owner/launchpad',
    submit_issue_url: '',
    submit_web_url: '',
    is_stale: false,
  } as LaunchpadFeedResponse;
}

function pulse(id: string, overrides: Partial<LaunchpadPulseItem> = {}): LaunchpadPulseItem {
  return {
    id,
    discussion_repo: 'owner/launchpad',
    discussion_number: 7,
    discussion_upvotes: 3,
    discussion_comments_count: 9,
    viewer_has_upvoted: false,
    viewer_has_starred: false,
    stars: 1,
    ...overrides,
  } as LaunchpadPulseItem;
}

function find(feed: LaunchpadFeedResponse | null, id: string): LaunchpadEntry | undefined {
  return feed?.items.find((e) => e.summary.id === id);
}

beforeEach(() => {
  vi.clearAllMocks();
});

describe('useLaunchpadFeed', () => {
  it('同项目旧讨论的脉冲只能更新仓库信息，不能替换当前讨论节点和计数', async () => {
    const id = 'acme/changed';
    api.getLaunchpadFeed.mockResolvedValue(feedOf([entry(id)]));
    api.syncLaunchpadDiscussions.mockResolvedValueOnce([pulse(id, {
      discussion_repo: 'old/forum', discussion_node_id: 'D_old', discussion_upvotes: 19, stars: 42,
    })]);
    const { result } = renderHook(() => useLaunchpadFeed({ loggedIn: true, authKey: '1:changed', onRequireLogin: vi.fn() }));
    await waitFor(() => expect(result.current.allEntries[0]?.summary.stars).toBe(42));
    expect(result.current.allEntries[0]).toMatchObject({
      discussion_node_id: 'D_7', discussion_upvotes: 3, discussion_comments_count: 2,
    });
  });

  it('网络恢复后广场强刷重启未知 Star；后续详情失败不回写旧值', async () => {
    const id = 'acme/recover';
    const authKey = '1:recovered';
    api.getLaunchpadFeed.mockResolvedValue(feedOf([entry(id)]));
    api.syncLaunchpadDiscussions.mockResolvedValue([]);
    api.repositoryStar.mockRejectedValueOnce('offline');
    const { result } = renderHook(() => useLaunchpadFeed({ loggedIn: true, authKey, onRequireLogin: vi.fn() }));
    await waitFor(() => expect(result.current.allEntries).toHaveLength(1));
    await act(async () => { await result.current.toggleStar(result.current.allEntries[0]); });
    expect(result.current.isStarring(id)).toBe(true);

    const refresh = async (starred: boolean | null, stars: number) => {
      api.syncLaunchpadDiscussions.mockResolvedValueOnce([
        pulse('ACME/Recover', { viewer_has_starred: starred, stars }),
      ]);
      await act(async () => result.current.load(true));
      expect(result.current.allEntries[0].summary.stars).toBe(stars);
    };
    await refresh(null, 9);
    expect(result.current.isStarring(id)).toBe(true);
    await refresh(false, 10);
    expect(result.current.isStarring(id)).toBe(false);
    api.repositoryStar.mockResolvedValueOnce({ starred: false, stars: 10 });
    const detail = renderHook(({ isRefreshing }) => useDetailStarVerify({
      appId: id, owner: 'acme', repo: 'recover', oauthLogin: 'recovered', isRefreshing,
    }), { initialProps: { isRefreshing: false } });
    await waitFor(() => expect(detail.result.current.starDisabled).toBe(false));
    await refresh(true, 11);
    expect(detail.result.current).toMatchObject({ isStarred: true, stars: 11, starDisabled: false });
    api.repositoryStar.mockRejectedValueOnce('offline');
    await act(async () => detail.rerender({ isRefreshing: true }));
    expect(result.current.allEntries[0]).toMatchObject({ viewer_has_starred: true, summary: { stars: 11 } });
    expect(detail.result.current).toMatchObject({ isStarred: true, stars: 11, starDisabled: false });
    api.repositoryStar.mockResolvedValueOnce({ starred: false, stars: 10 });
    await act(async () => detail.result.current.handleToggleStar());
    expect(api.repositoryStar).toHaveBeenLastCalledWith(id, false);
  });

  it.each(['success', 'failure'])('强刷脉冲取代已关闭详情的旧 Star 读取（%s）', async (outcome) => {
    const id = 'acme/pending';
    const authKey = '1:pending-' + outcome;
    api.getLaunchpadFeed.mockResolvedValue(feedOf([entry(id)]));
    api.syncLaunchpadDiscussions.mockResolvedValue([]);
    const { result } = renderHook(() => useLaunchpadFeed({ loggedIn: true, authKey, onRequireLogin: vi.fn() }));
    await waitFor(() => expect(result.current.allEntries).toHaveLength(1));
    let finish!: () => void;
    api.repositoryStar.mockImplementationOnce(() => new Promise((resolve, reject) => {
      finish = () => outcome === 'success' ? resolve({ starred: false, stars: 10 }) : reject('offline');
    }));
    const detail = renderHook(() => useDetailStarVerify({
      appId: id, owner: 'acme', repo: 'pending', oauthLogin: 'pending-' + outcome,
    }));
    expect(result.current.isStarring(id)).toBe(true);
    detail.unmount();
    api.syncLaunchpadDiscussions.mockResolvedValueOnce([
      pulse(id, { viewer_has_starred: true, stars: 11 }),
    ]);
    await act(async () => result.current.load(true));
    const assertFresh = () => {
      expect(result.current.isStarring(id)).toBe(false);
      expect(result.current.allEntries[0]).toMatchObject({ viewer_has_starred: true, summary: { stars: 11 } });
      expect(repositoryStarStatus(id, authKey)).toMatchObject({
        pending: false, unavailable: false, snapshot: { starred: true, stars: 11 },
      });
    };
    assertFresh();
    await act(async () => finish());
    assertFresh();
  });

  it('旧广场脉冲不覆盖新详情读取的 Star 回执', async () => {
    const id = 'acme/reverse';
    const authKey = '1:reverse';
    api.getLaunchpadFeed.mockResolvedValue(feedOf([entry(id)]));
    let finish!: (rows: LaunchpadPulseItem[]) => void;
    api.syncLaunchpadDiscussions.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    const { result } = renderHook(() => useLaunchpadFeed({ loggedIn: true, authKey, onRequireLogin: vi.fn() }));
    await waitFor(() => expect(result.current.allEntries).toHaveLength(1));
    api.repositoryStar.mockResolvedValueOnce({ starred: false, stars: 10 });
    const detail = renderHook(() => useDetailStarVerify({
      appId: id, owner: 'acme', repo: 'reverse', oauthLogin: 'reverse',
    }));
    await waitFor(() => expect(detail.result.current.stars).toBe(10));
    await act(async () => finish([pulse(id, { viewer_has_starred: true, stars: 11 })]));
    expect(detail.result.current).toMatchObject({ isStarred: false, stars: 10, starDisabled: false });
    expect(result.current.allEntries[0]).toMatchObject({ viewer_has_starred: false, summary: { stars: 10 } });
  });

  it('新账号及在途 Star 写入不会接受旧脉冲', async () => {
    const id = 'acme/late';
    const authKey = '1:incoming';
    api.getLaunchpadFeed.mockResolvedValue(feedOf([entry(id)]));
    let old!: (v: LaunchpadPulseItem[]) => void;
    let pending!: (v: LaunchpadPulseItem[]) => void;
    api.syncLaunchpadDiscussions
      .mockImplementationOnce(() => new Promise((resolve) => { old = resolve; }))
      .mockImplementationOnce(() => new Promise((resolve) => { pending = resolve; }));
    const { result, rerender } = renderHook(({ viewer }) =>
      useLaunchpadFeed({ loggedIn: true, authKey: viewer, onRequireLogin: vi.fn() }),
    { initialProps: { viewer: '1:outgoing' } });
    await waitFor(() => expect(result.current.loading).toBe(false));
    rerender({ viewer: authKey });
    await waitFor(() => expect(result.current.loading).toBe(false));
    await act(async () => old([pulse(id, { viewer_has_starred: true, stars: 77 })]));
    expect(repositoryStarStatus(id, authKey)).toBeUndefined();
    let finish!: (v: unknown) => void;
    api.repositoryStar.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    act(() => { void result.current.toggleStar(result.current.allEntries[0]); });
    await act(async () => pending([pulse(id, { viewer_has_starred: true, stars: 78 })]));
    expect(result.current.isStarring(id)).toBe(true);
    expect(result.current.allEntries[0].summary.stars).toBe(1);
    expect(repositoryStarStatus(id, authKey)?.snapshot).toBeUndefined();
    await act(async () => finish({ starred: true, stars: 79 }));
    expect(result.current.allEntries[0].summary.stars).toBe(79);
  });

  it('迟到的详情只读请求不覆盖较新的写入回执', async () => {
    const { repositoryStar } = await import('../../services/repositoryStar');
    api.getLaunchpadFeed.mockResolvedValue(feedOf([entry('acme/a')]));
    api.syncLaunchpadDiscussions.mockResolvedValue([]);
    const { result } = renderHook(() => useLaunchpadFeed({ loggedIn: true, authKey: '1:me', onRequireLogin: vi.fn() }));
    await waitFor(() => expect(result.current.allEntries).toHaveLength(1));
    let read!: (s: unknown) => void;
    api.repositoryStar.mockImplementationOnce(() => new Promise((resolve) => { read = resolve; }));
    const old = repositoryStar('acme/a', '1:me');
    api.repositoryStar.mockResolvedValueOnce({ starred: true, stars: 81 });
    await act(async () => {
      await result.current.toggleStar(result.current.allEntries[0]);
      read({ starred: false, stars: 5 });
      await old;
    });
    expect(result.current.allEntries[0]).toMatchObject({ viewer_has_starred: true, summary: { stars: 81 } });
  });

  it('换号后丢弃旧 Star/顶帖回包，不能重新点亮新用户按钮', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feedOf([entry('acme/a')]));
    api.syncLaunchpadDiscussions.mockResolvedValue([]);
    let star!: (s: unknown) => void;
    let vote!: (s: unknown) => void;
    api.repositoryStar.mockImplementationOnce(() => new Promise((resolve) => { star = resolve; }));
    api.toggleLaunchpadUpvote.mockImplementationOnce(() => new Promise((resolve) => { vote = resolve; }));
    const { result, rerender } = renderHook(({ authKey }) =>
      useLaunchpadFeed({ loggedIn: true, authKey, onRequireLogin: vi.fn() }), { initialProps: { authKey: '1:first' } });
    await waitFor(() => expect(result.current.allEntries).toHaveLength(1));
    act(() => {
      void result.current.toggleStar(result.current.allEntries[0]);
      void result.current.upvote(result.current.allEntries[0]);
    });
    rerender({ authKey: '1:second' });
    await waitFor(() => expect(result.current.loading).toBe(false));
    await act(async () => {
      star({ starred: true, stars: 41 });
      vote({ viewer_has_upvoted: true, upvote_count: 77, mode: 'upvote' });
    });
    expect(result.current.allEntries[0]).toMatchObject({
      viewer_has_starred: false, viewer_has_upvoted: false, discussion_upvotes: 3, summary: { stars: 1 },
    });
  });

  it('详情写入不被迟到的整页清单覆盖，计数缺失时保持上次确认数', async () => {
    const { repositoryStar } = await import('../../services/repositoryStar');
    const original = feedOf([entry('acme/a')]);
    api.getLaunchpadFeed.mockResolvedValueOnce(original);
    api.syncLaunchpadDiscussions.mockResolvedValue([]);
    const { result } = renderHook(() => useLaunchpadFeed({ loggedIn: true, authKey: '1:me', onRequireLogin: vi.fn() }));
    await waitFor(() => expect(result.current.allEntries).toHaveLength(1));
    let load!: (r: LaunchpadFeedResponse) => void;
    api.getLaunchpadFeed.mockImplementationOnce(() => new Promise((resolve) => { load = resolve; }));
    act(() => result.current.load(true));
    api.repositoryStar.mockResolvedValueOnce({ starred: true, stars: 195 }).mockResolvedValueOnce({ starred: false, stars: null });
    await act(async () => {
      await repositoryStar('ACME/a', '1:me', true);
      await repositoryStar('acme/a', '1:me', false);
      load(original);
    });
    expect(result.current.allEntries[0]).toMatchObject({ viewer_has_starred: false, summary: { stars: 195 } });
  });

  it('后台脉冲不覆盖其发起后本地写入的 Star 与顶帖，未改写条目照常合并', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feedOf([entry('acme/a'), entry('acme/b')]));
    let resolvePulse!: (v: LaunchpadPulseItem[]) => void;
    api.syncLaunchpadDiscussions.mockImplementation(
      () => new Promise<LaunchpadPulseItem[]>((r) => {
        resolvePulse = r;
      }),
    );
    api.repositoryStar.mockResolvedValue({ starred: true, stars: 78 });
    api.toggleLaunchpadUpvote.mockResolvedValue({
      subject_id: 'D_7',
      upvote_count: 10,
      viewer_has_upvoted: true,
      mode: 'upvote',
    });

    const { result } = renderHook(() =>
      useLaunchpadFeed({ loggedIn: true, authKey: '1:me', onRequireLogin: vi.fn() }),
    );
    await waitFor(() => expect(result.current.feed).not.toBeNull());
    await waitFor(() => expect(api.syncLaunchpadDiscussions).toHaveBeenCalled());

    const a = find(result.current.feed, 'acme/a')!;
    await act(async () => {
      await result.current.upvote(a);
      await result.current.toggleStar(a);
    });
    await act(async () => {
      resolvePulse([
        pulse('acme/a', { discussion_upvotes: 3, viewer_has_upvoted: false, viewer_has_starred: false }),
        pulse('acme/b', { discussion_upvotes: 42, discussion_comments_count: 5, stars: 99 }),
      ]);
    });

    const nextA = find(result.current.feed, 'acme/a')!;
    expect(nextA.discussion_upvotes).toBe(10);
    expect(nextA.viewer_has_upvoted).toBe(true);
    expect(nextA.viewer_has_starred).toBe(true);
    expect(nextA.summary.stars).toBe(78);
    expect(repositoryStarStatus('acme/a', '1:me')?.snapshot?.stars).toBe(78);
    const nextB = find(result.current.feed, 'acme/b')!;
    expect(nextB.discussion_upvotes).toBe(42);
    expect(nextB.discussion_comments_count).toBe(5);
    expect(nextB.summary.stars).toBe(99);
  });

  it('未登录 Star 引导登录且不发写请求', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feedOf([entry('acme/a')]));
    api.syncLaunchpadDiscussions.mockResolvedValue([]);
    const onRequireLogin = vi.fn();
    const { result } = renderHook(() => useLaunchpadFeed({ loggedIn: false, authKey: '0', onRequireLogin }));
    await waitFor(() => expect(result.current.feed).not.toBeNull());
    await act(async () => {
      await result.current.toggleStar(find(result.current.feed, 'acme/a')!);
    });
    expect(onRequireLogin).toHaveBeenCalled();
    expect(api.repositoryStar).not.toHaveBeenCalled();
  });

  it('patchDiscussionState 应用评论总数、未登录恒不标记已顶', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feedOf([entry('acme/a')]));
    api.syncLaunchpadDiscussions.mockResolvedValue([]);
    const { result } = renderHook(() =>
      useLaunchpadFeed({ loggedIn: true, authKey: '1:me', onRequireLogin: vi.fn() }),
    );
    await waitFor(() => expect(result.current.feed).not.toBeNull());
    act(() => {
      result.current.patchDiscussionState('ACME/A', { commentsCount: 3, upvotes: 8, viewerHasUpvoted: true }, entry('acme/a'));
    });
    const a = find(result.current.feed, 'acme/a')!;
    expect(a.discussion_comments_count).toBe(3);
    expect(a.discussion_upvotes).toBe(8);
    expect(a.viewer_has_upvoted).toBe(true);

    expect(applyDiscussionPatch(a, { viewerHasUpvoted: true }, false).viewer_has_upvoted).toBe(false);
  });
});

it('同应用改绑讨论后旧回执、重复完成都不能污染新主题；失败也解除等待', async () => {
  const first = entry('acme/a');
  const next = entry('acme/a', { discussion_number: 9, discussion_node_id: 'D_9' });
  api.getLaunchpadFeed.mockResolvedValueOnce(feedOf([first])).mockResolvedValueOnce(feedOf([next]));
  api.syncLaunchpadDiscussions.mockResolvedValue([]);
  const { result } = renderHook(() => useLaunchpadFeed({ loggedIn: true, authKey: '1:me', onRequireLogin: vi.fn() }));
  await waitFor(() => expect(result.current.allEntries).toHaveLength(1));
  const old = result.current.beginDiscussionWrite(first, 'post')!;
  const wait = result.current.pendingDiscussion(first);
  expect(wait).toBeDefined();
  expect(result.current.pendingDiscussion(next)).toBeUndefined();
  act(() => result.current.load(true));
  await waitFor(() => expect(result.current.allEntries[0].discussion_number).toBe(9));
  await act(async () => {
    old({ commentsCount: 93 });
    expect(old({ commentsCount: 94 })).toBe(false);
    await wait;
  });
  expect(result.current.allEntries[0].discussion_comments_count).toBe(2);
  api.toggleLaunchpadUpvote.mockRejectedValueOnce(new Error('offline'));
  await act(async () => { await result.current.upvote(next); });
  expect(result.current.pendingDiscussion(next)).toBeUndefined();
  expect(result.current.isUpvoting(next.summary.id)).toBe(false);
});

it('讨论坐标与跨仓发布样例一致', async () => {
  const rows = (await import('../../../../../tests/fixtures/launchpad-discussions.json')).default;
  for (const row of rows) {
    const item = entry('acme/a',{ discussion_repo: row.repo, discussion_number: row.number, discussion_url: row.url });
    expect(hasDiscussion(item)).toBe(row.bound);
    expect(Boolean(discussionLink(item))).toBe(row.link);
  }
});

it('同批次刷新改绑隔离旧节点，核心拒绝后移除失效快照', async () => {
  const old = entry('acme/a');
  const next = entry('acme/a',{ discussion_number: 9, discussion_node_id: null, viewer_has_upvoted: false });
  api.getLaunchpadFeed.mockResolvedValueOnce(feedOf([old])).mockResolvedValueOnce(feedOf([next])).mockRejectedValueOnce(Error('expired'));
  api.syncLaunchpadDiscussions.mockResolvedValue([]);
  const { result } = renderHook(() => useLaunchpadFeed({ loggedIn: true, authKey: 'test', onRequireLogin: vi.fn() }));
  await waitFor(() => expect(result.current.allEntries).toHaveLength(1));
  await act(async () => {
    result.current.load(true);
    await Promise.resolve();
    result.current.patchDiscussionState('acme/a',{nodeId:'D_1',upvotes:44,viewerHasUpvoted:true},old);
  });
  expect(result.current.allEntries[0]).toMatchObject({discussion_number:9,discussion_node_id:null,viewer_has_upvoted:false});
  await act(async () => result.current.load(true));
  expect(result.current.allEntries).toEqual([]);
  expect(result.current.error).toContain('expired');
});

it('编译产物换仓、换号和重新配帖只使用当前节点', async () => {
  const { items } = (await import('../../../../../tests/fixtures/launchpad-projects-feed.json')).default;
  const rows = items.map((item) => entry(item.id, {
    discussion_repo: item.discussion_repo, discussion_number: item.discussion_number,
    discussion_url: item.discussion_url, discussion_node_id: item.discussion_node_id ?? null,
    discussion_upvotes: item.discussion_upvotes,
  }));
  const topics = [
    ['team/tool', 1, 'D_old_1'], ['gitlab:team/tool', 2, null],
    ['gitlab:team/sub/tool', 3, null], ['gitlab:team/sub/group/tool', 11, 'D_11'],
  ] as const;
  const repo = 'superMC5657/yezi-launchpad';
  let stale!: (items: LaunchpadPulseItem[]) => void;
  const updates = topics.map(([id, number, node]) => pulse(id, {
    discussion_repo: repo, discussion_number: number, discussion_node_id: node ?? 'D_' + number,
  }));
  api.getLaunchpadFeed.mockResolvedValue(feedOf(rows));
  api.syncLaunchpadDiscussions
    .mockImplementationOnce(() => new Promise((resolve) => { stale = resolve; }))
    .mockRejectedValueOnce(Error('offline'))
    .mockResolvedValueOnce(updates);
  api.toggleLaunchpadUpvote.mockResolvedValue({ upvote_count: 1, viewer_has_upvoted: true });
  const { result, rerender } = renderHook((authKey) =>
    useLaunchpadFeed({ loggedIn: true, authKey, onRequireLogin: vi.fn() }), { initialProps: '1:me' });
  await waitFor(() => expect(result.current.allEntries).toHaveLength(items.length));
  const voteAll = async (verified: boolean) => {
    api.toggleLaunchpadUpvote.mockClear();
    for (const [id, number, node] of topics) {
      const current = result.current.allEntries.find((e) => e.summary.id === id)!;
      await act(async () => { await result.current.upvote(current); });
      expect(api.toggleLaunchpadUpvote).toHaveBeenLastCalledWith({
        discussionRepo: repo, discussionNumber: number, subjectId: node ?? (verified ? 'D_' + number : null),
        currentlyUpvoted: false,
      });
    }
    expect(api.toggleLaunchpadUpvote).toHaveBeenCalledTimes(topics.length);
  };
  await voteAll(false);
  await act(async () => rerender('2:other'));
  await act(async () => stale(updates.map((item) => ({ ...item, discussion_node_id: 'D_stale', viewer_has_upvoted: true }))));
  await voteAll(false);
  await act(async () => result.current.load(true));
  await voteAll(true);
});
