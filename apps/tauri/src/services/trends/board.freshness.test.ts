import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TrendBoardId, TrendsResult } from '../../types';
import { LOADING_SETTLE_MS } from '../../lib/platformFilter';
import { makeEnrichedApp, makeFreshTrendCard, makeTrendRepo } from '../../views/test-utils/trendFixture';
import { tauriApi } from '../api';
import { __resetIconStoreForTests, getBufferedIcon } from '../iconStore';
import { createTrendBoardSession, type TrendBoardSession } from './boardSession';
import { clearTrendEnrichCache, peekFreshRepoCard } from './enrich';

const NOW = 1_700_000_000;

function board(...ids: string[]): TrendsResult {
  return { status: 'ok', stale: false, repos: ids.map((id) => makeTrendRepo({ id })) };
}

function rows(result: TrendsResult) {
  return result.repos.map((repo) => ({ type: 'uncataloged' as const, repo }));
}

function show(session: TrendBoardSession, result: TrendsResult, activeBoard: TrendBoardId, force = false) {
  session.resetLoadingBoard(activeBoard, result);
  session.syncBoard({ trendResult: result, activeBoard });
  enrich(session, result, activeBoard, force);
}

function enrich(session: TrendBoardSession, result: TrendsResult, activeBoard: TrendBoardId, force = false) {
  session.syncEnrichment({
    trendResult: result, activeBoard, displayItems: rows(result), boardReady: true, consumeForceEnrich: () => force,
  });
}

function deferred<T>() {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { resolve, promise };
}

describe('趋势榜镜像新鲜度与切榜世代', () => {
  afterEach(() => {
    clearTrendEnrichCache();
    __resetIconStoreForTests();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('超时生成的展示卡不入富卡池；当前循环不重试，下次榜单请求仍可充实', async () => {
    vi.useFakeTimers({ now: NOW * 1000 });
    vi.spyOn(tauriApi, 'getRepoCardsBatch').mockResolvedValue([null]);
    vi.spyOn(tauriApi, 'getConfirmedIconsBatch').mockResolvedValue([]);
    const lookup = vi.spyOn(tauriApi, 'enrichTrendRepos').mockResolvedValue([null]);
    const trendResult = board('acme/timeout');
    const session = createTrendBoardSession();
    try {
      show(session, trendResult, 'weekly');
      const cancel = session.scheduleSettle({ trendResult, rawItems: rows(trendResult), globalConfirmed: new Set() });
      await vi.advanceTimersByTimeAsync(LOADING_SETTLE_MS);
      cancel();
      expect(lookup).toHaveBeenCalledTimes(1);
      expect(session.getSnapshot().enrichedApps['acme/timeout']?.description).toBe('acme/timeout desc');
      expect(session.getSnapshot().confirmedOtherIds.has('acme/timeout')).toBe(true);
      expect(peekFreshRepoCard('acme/timeout')).toBeUndefined();

      enrich(session, trendResult, 'weekly');
      await vi.advanceTimersByTimeAsync(0);
      expect(lookup).toHaveBeenCalledTimes(1);
      show(session, board('acme/timeout'), 'weekly');
      await vi.advanceTimersByTimeAsync(0);
      expect(lookup).toHaveBeenCalledTimes(2);
    } finally {
      session.dispose();
    }
  });

  it('0、已到期、刚到期镜像保持展示；下一轮只请求过期项，手动强刷也验证新鲜项', async () => {
    vi.useFakeTimers({ now: NOW * 1000 });
    const ids = ['acme/zero', 'acme/old', 'acme/boundary', 'acme/fresh'];
    const cards = ids.map((id, i) => ({
      summary: makeEnrichedApp({ id, icon: 'https://safe.example/icon.png' }),
      confirmed_other: false,
      updated_at: [0, NOW - 43_200, NOW - 43_199, NOW][i],
    }));
    const hydrate = vi.spyOn(tauriApi, 'getRepoCardsBatch').mockResolvedValue(cards);
    vi.spyOn(tauriApi, 'getConfirmedIconsBatch').mockResolvedValue([]);
    const lookup = vi.spyOn(tauriApi, 'enrichTrendRepos').mockResolvedValue([null, null, null, null]);
    const session = createTrendBoardSession();
    try {
      show(session, board(...ids), 'weekly');
      await vi.advanceTimersByTimeAsync(0);
      expect(hydrate).toHaveBeenCalledTimes(1);
      expect(lookup.mock.calls.map(([repos]) => repos.map(({ repo }) => repo))).toEqual([['zero', 'old']]);
      expect(Object.keys(session.getSnapshot().enrichedApps)).toEqual(ids);

      await vi.advanceTimersByTimeAsync(1000);
      expect(lookup).toHaveBeenCalledTimes(1); // No new timers/background requests.
      show(session, board(...ids), 'weekly');
      await vi.advanceTimersByTimeAsync(0);
      expect(lookup.mock.calls.map(([repos]) => repos.map(({ repo }) => repo))).toEqual([
        ['zero', 'old'], ['zero', 'old', 'boundary'],
      ]);
      expect(Object.keys(session.getSnapshot().enrichedApps)).toEqual(ids);

      show(session, board(...ids), 'weekly', true);
      await vi.advanceTimersByTimeAsync(0);
      expect(lookup).toHaveBeenLastCalledWith(
        ids.map((id) => ({ owner: 'acme', repo: id.split('/')[1] })),
        true,
        'weekly',
      );
      expect(hydrate).toHaveBeenCalledTimes(1); // Existing visible mirror needn't repeat L2 reads.
      expect(lookup).toHaveBeenCalledTimes(3);
    } finally {
      session.dispose();
    }
  });

  it('B 仍在加载时 A 的晚到富卡和图标不能写入缓存或镜像', async () => {
    vi.useFakeTimers({ now: NOW * 1000 });
    vi.spyOn(tauriApi, 'getRepoCardsBatch').mockResolvedValue([null]);
    vi.spyOn(tauriApi, 'getConfirmedIconsBatch').mockResolvedValue([]);
    const late = deferred<Awaited<ReturnType<typeof tauriApi.enrichTrendRepos>>>();
    const lookup = vi.spyOn(tauriApi, 'enrichTrendRepos')
      .mockReturnValueOnce(late.promise)
      .mockResolvedValueOnce([makeFreshTrendCard({ id: 'acme/second' })]);
    const session = createTrendBoardSession();
    try {
      show(session, board('acme/first'), 'weekly');
      await vi.advanceTimersByTimeAsync(0);
      expect(lookup).toHaveBeenCalledExactlyOnceWith([{ owner: 'acme', repo: 'first' }], false, 'weekly');
      session.resetLoadingBoard('monthly', null);
      late.resolve([makeFreshTrendCard({ id: 'acme/first', icon: 'https://safe.example/late.png' })]);
      await vi.advanceTimersByTimeAsync(0);
      expect(lookup).toHaveBeenCalledTimes(1);
      expect(session.getSnapshot().enrichedApps).toEqual({});
      expect(peekFreshRepoCard('acme/first')).toBeUndefined();
      expect(getBufferedIcon('acme/first')).toBeUndefined();

      show(session, board('acme/second'), 'monthly');
      await vi.advanceTimersByTimeAsync(0);
      expect(lookup).toHaveBeenLastCalledWith([{ owner: 'acme', repo: 'second' }], false, 'monthly');
      expect(Object.keys(session.getSnapshot().enrichedApps)).toEqual(['acme/second']);
    } finally {
      session.dispose();
    }
  });
});
