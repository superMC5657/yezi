import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TrendBoardId, TrendsResult } from '../../types';
import { LOADING_SETTLE_MS } from '../../lib/platformFilter';
import { makeEnrichedApp, makeFreshTrendCard, makeTrendRepo } from '../../views/test-utils/trendFixture';
import { tauriApi } from '../api';
import { __resetIconStoreForTests, admitIconHit, getBufferedIcon } from '../iconStore';
import { createTrendBoardSession, type TrendBoardSession } from './boardSession';
import { clearTrendEnrichCache, peekFreshRepoCard } from './enrich';
import { clearPrivateSharedRepoCards, putRepoCard, recordSharedPrivateRepos } from '../repoEnrichCache';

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
    clearPrivateSharedRepoCards();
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

  it('热私有卡图标为空时不读 M1 内联图；只显示同会话水合携带的内联图', async () => {
    vi.useFakeTimers({ now: NOW * 1000 });
    const iconFromOtherScope = 'data:image/png;base64,AQID';
    const ownIcon = 'data:image/png;base64,BAUG';
    const warm = makeEnrichedApp({ id: 'acme/warm', icon: '' });
    putRepoCard(warm.id, warm);
    recordSharedPrivateRepos([warm.id]);
    admitIconHit({ id: warm.id, icon: iconFromOtherScope, via: 'm2' });
    expect(peekFreshRepoCard(warm.id)?.icon).toBe('');
    expect(getBufferedIcon(warm.id)).toBe(iconFromOtherScope);
    vi.spyOn(tauriApi, 'getRepoCardsBatch').mockResolvedValue([{
      summary: makeEnrichedApp({ id: 'acme/scoped', icon: ownIcon }),
      confirmed_other: false,
      is_private: true,
      updated_at: NOW,
    }]);
    const icons = vi.spyOn(tauriApi, 'getConfirmedIconsBatch').mockResolvedValue([]);
    const online = vi.spyOn(tauriApi, 'enrichTrendRepos').mockResolvedValue([]);
    const session = createTrendBoardSession();
    try {
      show(session, board(warm.id, 'acme/scoped'), 'weekly');
      await vi.advanceTimersByTimeAsync(0);
      expect(session.getSnapshot().enrichedApps[warm.id]?.icon).toBe('');
      expect(session.getSnapshot().enrichedApps['acme/scoped']?.icon).toBe(ownIcon);
      expect(getBufferedIcon(warm.id)).toBe(iconFromOtherScope);
      expect(getBufferedIcon('acme/scoped')).toBeUndefined();
      expect(icons).not.toHaveBeenCalled();
      expect(online).not.toHaveBeenCalled();
    } finally {
      session.dispose();
    }
  });

  it('DB 补图返回前分类变私有：镜像键和别名均拒绝写入，但公开同批仍落定', async () => {
    vi.useFakeTimers({ now: NOW * 1000 });
    const privateKey = 'acme/flipped-direct';
    const aliasKey = 'acme/flipped-alias';
    const canonical = 'acme/canonical';
    const coordinate = 'acme/coordinate';
    const coordKey = 'acme/flipped-coordinate';
    const publicKey = 'acme/public';
    const pending = deferred<(string | null)[]>();
    const icons = vi.spyOn(tauriApi, 'getConfirmedIconsBatch').mockReturnValue(pending.promise);
    vi.spyOn(tauriApi, 'getRepoCardsBatch').mockResolvedValue([]);
    vi.spyOn(tauriApi, 'enrichTrendRepos').mockResolvedValue([]);
    putRepoCard(privateKey, makeEnrichedApp({ id: privateKey, icon: '' }));
    putRepoCard(aliasKey, makeEnrichedApp({ id: canonical, icon: '' }));
    putRepoCard(coordKey, makeEnrichedApp({ id: 'local:coordinate', owner: 'acme', repo: 'coordinate', icon: '' }));
    putRepoCard(publicKey, makeEnrichedApp({ id: publicKey, icon: '' }));
    const session = createTrendBoardSession();
    try {
      show(session, board(privateKey, aliasKey, coordKey, publicKey), 'weekly');
      await vi.advanceTimersByTimeAsync(0);
      expect(icons).toHaveBeenCalledExactlyOnceWith([privateKey, aliasKey, coordKey, publicKey]);
      recordSharedPrivateRepos([privateKey, canonical, coordinate]);
      pending.resolve(['https://safe.example/direct.png', 'https://safe.example/alias.png',
        'https://safe.example/coord.png', 'https://safe.example/public.png']);
      await vi.advanceTimersByTimeAsync(0);
      for (const key of [privateKey, aliasKey, canonical, coordKey, coordinate]) {
        expect(getBufferedIcon(key)).toBeUndefined();
      }
      for (const key of [privateKey, aliasKey, coordKey]) {
        expect(peekFreshRepoCard(key)?.icon).toBe('');
        expect(session.getSnapshot().enrichedApps[key]?.icon).toBe('');
      }
      expect(getBufferedIcon(publicKey)).toBe('https://safe.example/public.png');
      expect(peekFreshRepoCard(publicKey)?.icon).toBe('https://safe.example/public.png');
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
