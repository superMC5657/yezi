import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TrendBoardId, TrendsResult } from '../../types';
import { isEnrichedRowLoading, LOADING_SETTLE_MS, matchPlatformSet } from '../../lib/platformFilter';
import { clearSearchListCache, readSearchListCacheEntry, writeSearchListCache } from '../search/searchListCache';
import { makeEnrichedApp, makeFreshTrendCard, makeTrendRepo } from '../../views/test-utils/trendFixture';
import { tauriApi } from '../api';
import { __resetIconStoreForTests, admitIconHit, getBufferedIcon } from '../iconStore';
import { createTrendBoardSession, type TrendBoardSession } from './boardSession';
import { forgetPrivateStarredQueries } from '../starred/starredMemory';
import { clearTrendEnrichCache, enrichTrendRepos, peekFreshRepoCard } from './enrich';
import { recordSharedConfirmedOthers, isSharedRepoConfirmedOther, clearPrivateSharedRepoCards, putRepoCard, recordSharedPrivateRepos } from '../repoEnrichCache';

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
    clearSearchListCache();
    __resetIconStoreForTests();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it.each([true, false])('换号后清理已转私仓的旧搜索索引，趋势监听先注册 %s', (boardFirst) => {
    const session = createTrendBoardSession();
    const key = { query: 'public', page: 1, perPage: 10 };
    const secret = makeEnrichedApp({ id: 'acme/private' });
    writeSearchListCache(key, [secret]);
    recordSharedPrivateRepos([secret.id]);
    if (boardFirst) session.start();
    window.addEventListener('yezi:oauth-changed', forgetPrivateStarredQueries);
    if (!boardFirst) session.start();
    try {
      window.dispatchEvent(new CustomEvent('yezi:oauth-changed'));
      expect(readSearchListCacheEntry(key)).toBeUndefined();
      expect(peekFreshRepoCard(secret.id)).toBeUndefined();
    } finally {
      window.removeEventListener('yezi:oauth-changed', forgetPrivateStarredQueries);
      session.dispose();
    }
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
      const { enrichedApps, confirmedOtherIds } = session.getSnapshot();
      const fallback = enrichedApps['acme/timeout'];
      expect(isEnrichedRowLoading('acme/timeout', fallback, confirmedOtherIds)).toBe(false);
      expect(matchPlatformSet(fallback, new Set(['other']))).toBe(true);
      expect(matchPlatformSet(fallback, new Set(['windows']))).toBe(false);
      expect(isSharedRepoConfirmedOther('acme/timeout')).toBe(false);
      expect(peekFreshRepoCard('acme/timeout')).toBeUndefined();
      const fetchBatch = vi.fn().mockResolvedValue([]);
      session.syncLiteVerify({
        trendResult, rawItems: rows(trendResult), activeBoard: 'weekly', globalConfirmed: new Set(), fetchBatch,
      });
      expect(fetchBatch).not.toHaveBeenCalled();

      enrich(session, trendResult, 'weekly');
      await vi.advanceTimersByTimeAsync(0);
      expect(lookup).toHaveBeenCalledTimes(1);
      lookup.mockResolvedValueOnce([makeFreshTrendCard({ id: 'acme/timeout', platforms: ['linux'] })]);
      show(session, board('acme/timeout'), 'weekly', true);
      await vi.advanceTimersByTimeAsync(0);
      expect(lookup).toHaveBeenCalledTimes(2);
      expect(session.getSnapshot().confirmedOtherIds.has('acme/timeout')).toBe(false);
      expect(session.getSnapshot().enrichedApps['acme/timeout'].platforms).toEqual(['linux']);
    } finally {
      session.dispose();
    }
  });

  it.each([true, false])('趋势撤版或资产截断同步搜索和 Star，保留分页时间 (截断 %s)', async (incomplete) => {
    vi.useFakeTimers({ now: NOW * 1000 });
    const id = 'acme/tool';
    const keys = ['search', 'starred'].map(namespace => ({ namespace, query: 'tool', page: 1, perPage: 20 }));
    const old = makeEnrichedApp({ id, latest_version: 'v1', platforms: ['windows'] });
    const cachedAt = Date.now() - 60_000;
    for (const key of keys) writeSearchListCache(key, [old], { cachedAt });
    const version = incomplete ? 'v2' : 'latest';
    vi.spyOn(tauriApi, 'enrichTrendRepos').mockResolvedValue([{
      ...makeFreshTrendCard({ id, latest_version: version, platforms: [] }),
      confirmed_other: !incomplete, assets_incomplete: incomplete,
    }]);
    vi.spyOn(tauriApi, 'getConfirmedIconsBatch').mockResolvedValue([]);
    const session = createTrendBoardSession();
    try {
      show(session, board(id), 'weekly', true);
      await vi.advanceTimersByTimeAsync(0);
      for (const key of keys) {
        expect(readSearchListCacheEntry(key)).toMatchObject({
          at: cachedAt, isFresh: true, rows: [{ latest_version: version, platforms: [] }],
        });
      }
      expect(isSharedRepoConfirmedOther(id)).toBe(!incomplete);
    } finally {
      session.dispose();
    }
  });

  it('同秒内的趋势强刷可更新搜索卡，迟到的旧秒回包不可撤销新平台', async () => {
    vi.useFakeTimers({ now: NOW * 1000 + 500 });
    const id = 'acme/same';
    putRepoCard(id, makeEnrichedApp({ id, latest_version: 'v1', platforms: ['linux'] }));
    vi.spyOn(tauriApi, 'enrichTrendRepos')
      .mockResolvedValueOnce([{ ...makeFreshTrendCard({ id, latest_version: 'v2', platforms: ['windows'] }), updated_at: NOW }])
      .mockResolvedValueOnce([{ ...makeFreshTrendCard({ id, latest_version: '', platforms: [] }), updated_at: NOW - 1, confirmed_other: true }]);
    for (let i = 0; i < 2; i++) {
      const result = await enrichTrendRepos(board(id).repos, { forceRefresh: true });
      const expected = { latest_version: 'v2', platforms: ['windows'] };
      expect(result.get(id)).toMatchObject(expected);
      expect(peekFreshRepoCard(id)).toMatchObject(expected);
    }
  });

  it('平台补查发现转私后，先清共享池再清榜单也不会留下 Other', async () => {
    const id = 'acme/hidden';
    const session = createTrendBoardSession({
      initialEnrichedApps: { [id]: makeEnrichedApp({ id, platforms: [] }) },
    });
    const trendResult = board(id);
    const fetchBatch = vi.fn().mockResolvedValue([{
      id, input_ids: [id], outcome: 'confirmed_other', result: { id, platforms: [], is_private: true },
    }]);
    window.addEventListener('yezi:oauth-changed', forgetPrivateStarredQueries);
    session.start();
    try {
      session.resetLoadingBoard('weekly', trendResult);
      session.syncLiteVerify({ activeBoard: 'weekly', trendResult, rawItems: rows(trendResult),
        globalConfirmed: new Set(), fetchBatch });
      await vi.waitFor(() => expect(session.getSnapshot().confirmedOtherIds.has(id)).toBe(true));
      window.dispatchEvent(new CustomEvent('yezi:oauth-changed'));
      expect(session.getSnapshot().confirmedOtherIds.has(id)).toBe(false);
      expect(session.getSnapshot().enrichedApps[id]).toBeUndefined();
      expect(isSharedRepoConfirmedOther(id)).toBe(false);
    } finally {
      window.removeEventListener('yezi:oauth-changed', forgetPrivateStarredQueries);
      session.dispose();
    }
  });

  it('在途补查不阻塞另一榜单的同一仓库，旧回复不得覆盖新结果', async () => {
    const id = 'acme/both';
    const session = createTrendBoardSession({
      initialEnrichedApps: { [id]: makeEnrichedApp({ id, platforms: [] }) },
    });
    const old = deferred<Awaited<ReturnType<typeof tauriApi.getPlatformsLiteBatch>>>();
    const hit = (platform: string) => [{ id, input_ids: [id], outcome: 'known' as const, result: { id, platforms: [platform] } }];
    const fetchBatch = vi.fn().mockReturnValueOnce(old.promise).mockResolvedValue(hit('linux'));
    try {
      for (const activeBoard of ['weekly', 'daily'] as const) {
        const trendResult = board(id);
        session.resetLoadingBoard(activeBoard, trendResult);
        session.syncLiteVerify({ activeBoard, trendResult, rawItems: rows(trendResult),
          globalConfirmed: new Set(), fetchBatch });
      }
      expect(fetchBatch).toHaveBeenCalledTimes(2);
      await vi.waitFor(() => expect(session.getSnapshot().enrichedApps[id].platforms).toEqual(['linux']));
      old.resolve(hit('windows'));
      await old.promise;
      await Promise.resolve();
      expect(session.getSnapshot().enrichedApps[id].platforms).toEqual(['linux']);
    } finally {
      session.dispose();
    }
  });

  it.each([true, false])('资产截断使旧平台或 Other 失效，强刷只补查一次 (%s)', async (other) => {
    vi.useFakeTimers({ now: NOW * 1000 });
    const id = 'acme/large';
    putRepoCard(id, makeEnrichedApp({ id, latest_version: 'v1', platforms: other ? [] : ['windows'] }), NOW * 1000);
    if (other) recordSharedConfirmedOthers([id]);
    vi.spyOn(tauriApi, 'getConfirmedIconsBatch').mockResolvedValue([]);
    vi.spyOn(tauriApi, 'enrichTrendRepos').mockResolvedValue([{
      ...makeFreshTrendCard({ id, latest_version: 'v7', platforms: [] }),
      confirmed_other: false, assets_incomplete: true,
    }]);
    const session = createTrendBoardSession();
    const trendResult = board(id);
    const batch = deferred<Awaited<ReturnType<typeof tauriApi.getPlatformsLiteBatch>>>();
    const fetchBatch = vi.fn().mockReturnValue(batch.promise);
    const params = { trendResult, rawItems: rows(trendResult), activeBoard: 'weekly' as const,
      globalConfirmed: new Set(other ? [id] : []), fetchBatch };
    try {
      show(session, trendResult, 'weekly', true);
      session.syncLiteVerify(params);
      await vi.advanceTimersByTimeAsync(0);
      expect(peekFreshRepoCard(id)).toMatchObject({ latest_version: 'v7', platforms: [] });
      expect(session.getSnapshot().enrichedApps[id]).toMatchObject({ latest_version: 'v7', platforms: [] });
      expect(isSharedRepoConfirmedOther(id)).toBe(false);
      expect(fetchBatch).toHaveBeenCalledExactlyOnceWith([id], true);
      batch.resolve([{ id, input_ids: [id], outcome: 'known', result: { id, platforms: ['linux'] } }]);
      await vi.advanceTimersByTimeAsync(0);
      session.syncLiteVerify(params);
      expect(session.getSnapshot().enrichedApps[id].platforms).toEqual(['linux']);
      expect(fetchBatch).toHaveBeenCalledTimes(1);
    } finally {
      session.dispose();
    }
  });

  it('等强刷充实落定后只补查未确认的平台，并清除已撤下的发布', async () => {
    vi.useFakeTimers({ now: NOW * 1000 });
    const ids = ['acme/concrete', 'acme/withdrawn', 'acme/unknown'];
    for (const id of ids) {
      putRepoCard(id, makeEnrichedApp({ id, platforms: id === ids[1] ? ['windows'] : [] }), NOW * 1000);
    }
    vi.spyOn(tauriApi, 'getConfirmedIconsBatch').mockResolvedValue([]);
    const lookup = deferred<Awaited<ReturnType<typeof tauriApi.enrichTrendRepos>>>();
    const remote = vi.spyOn(tauriApi, 'enrichTrendRepos').mockReturnValue(lookup.promise);
    const session = createTrendBoardSession();
    const trendResult = board(...ids);
    const fetchBatch = vi.fn().mockResolvedValue([]);
    const params = { trendResult, rawItems: rows(trendResult), activeBoard: 'weekly' as const,
      globalConfirmed: new Set<string>(), fetchBatch };
    try {
      show(session, trendResult, 'weekly', true);
      session.syncLiteVerify(params);
      session.syncLiteVerify(params);
      await vi.advanceTimersByTimeAsync(0);
      expect(remote).toHaveBeenCalledTimes(1);
      expect(fetchBatch).not.toHaveBeenCalled();
      lookup.resolve([
        makeFreshTrendCard({ id: ids[0], platforms: ['linux'] }),
        { ...makeFreshTrendCard({ id: ids[1], platforms: [], latest_version: '' }), confirmed_other: true },
        makeFreshTrendCard({ id: ids[2], platforms: [] }),
      ]);
      await vi.advanceTimersByTimeAsync(0);
      expect(fetchBatch).toHaveBeenCalledExactlyOnceWith([ids[2]], true);
      expect(session.getSnapshot().enrichedApps[ids[1]].platforms).toEqual([]);
      expect(session.getSnapshot().confirmedOtherIds.has(ids[1])).toBe(true);
      expect(peekFreshRepoCard(ids[1])?.platforms).toEqual([]);
      expect(isSharedRepoConfirmedOther(ids[2])).not.toBe(true);
    } finally {
      session.dispose();
    }
  });

  it('平台补查失败后仅在本次展示 Other，手动刷新可重查，切榜丢弃旧定时器', async () => {
    vi.useFakeTimers({ now: NOW * 1000 });
    const id = 'acme/limited';
    vi.spyOn(tauriApi, 'getRepoCardsBatch').mockResolvedValue([]);
    vi.spyOn(tauriApi, 'enrichTrendRepos').mockResolvedValue([]);
    const session = createTrendBoardSession({
      initialEnrichedApps: { [id]: makeEnrichedApp({ id, platforms: [] }) },
    });
    const trendResult = board(id, 'acme/missing');
    const params = { trendResult, rawItems: rows(trendResult), globalConfirmed: new Set<string>() };
    const fetchBatch = vi.fn().mockResolvedValue([{ id, input_ids: [id], outcome: 'temporary_other', error: '429' }]);
    try {
      session.resetLoadingBoard('weekly', trendResult);
      session.syncLiteVerify({ ...params, activeBoard: 'weekly', fetchBatch });
      session.scheduleSettle(params);
      await vi.advanceTimersByTimeAsync(LOADING_SETTLE_MS);
      expect(fetchBatch).toHaveBeenCalledTimes(1);
      expect(session.getSnapshot().confirmedOtherIds.has(id)).toBe(true);
      expect(isSharedRepoConfirmedOther(id)).not.toBe(true);
      session.syncLiteVerify({ ...params, activeBoard: 'weekly', fetchBatch });
      expect(fetchBatch).toHaveBeenCalledTimes(1);
      fetchBatch.mockResolvedValue([{ id, input_ids: [id], outcome: 'known' as const, result: { id, platforms: ['linux'] } }]);
      enrich(session, trendResult, 'weekly', true);
      session.syncLiteVerify({ ...params, activeBoard: 'weekly', fetchBatch });
      await vi.advanceTimersByTimeAsync(0);
      expect(fetchBatch).toHaveBeenCalledTimes(2);
      expect(fetchBatch).toHaveBeenLastCalledWith([id], true);
      expect(session.getSnapshot().enrichedApps[id].platforms).toEqual(['linux']);
      expect(session.getSnapshot().confirmedOtherIds.has(id)).toBe(false);
      session.resetLoadingBoard('weekly', trendResult);
      session.scheduleSettle(params);
      session.resetLoadingBoard('daily', board('acme/new'));
      await vi.advanceTimersByTimeAsync(LOADING_SETTLE_MS);
      expect(session.getSnapshot().enrichedApps['acme/missing']).toBeUndefined();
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
