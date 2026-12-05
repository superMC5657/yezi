import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import * as clientModule from '../api/client';
import { buildTrendsCacheKey, clearTrendsCache } from './cache';
import {
  clearTrendEnrichCache,
  putTrendEnrichMemory,
  markTrendConfirmedOther,
  snapshotTrendEnrichCache,
} from './enrich';
import { createTrendBoardSession, fetchTrendsResult } from '../trends';
import { CMD, tauriApi } from '../api';
import type { AppSummary, HydratedRepoCard, TrendsResult } from '../../types';
import {
  makeTrendRepo,
  makeEnrichedApp,
  trendBoardResponseFixture,
} from '../../views/test-utils/trendFixture';

function hydrated(summary: AppSummary, patch: Partial<HydratedRepoCard> = {}): HydratedRepoCard {
  return { summary, confirmed_other: false, updated_at: Math.floor(Date.now() / 1000), ...patch };
}

/** 模拟 `repo_card_cache` 批量水合。 */
function mockRepoCards(cards: Record<string, HydratedRepoCard>) {
  const batchCalls: string[][] = [];
  vi.spyOn(clientModule, 'tauriInvoke').mockImplementation(async (cmd, args) => {
    if (cmd === CMD.getRepoCardsBatch) {
      const ids = (args as { ids: string[] }).ids;
      batchCalls.push(ids);
      return ids.map((id) => cards[id] ?? null);
    }
    return undefined;
  });
  return batchCalls;
}

async function hydrateSession(result: TrendsResult) {
  const session = createTrendBoardSession();
  session.start();
  session.syncBoard({ trendResult: result, activeBoard: 'weekly' });
  session.syncEnrichment({
    trendResult: result,
    activeBoard: 'weekly',
    displayItems: result.repos.map((repo) => ({ type: 'uncataloged' as const, repo })),
    boardReady: true,
    consumeForceEnrich: () => false,
  });
  return session;
}

describe('SWR 旧富卡直展：已确认 Other 落盘后重挂直展富卡', () => {
  beforeEach(() => {
    clearTrendsCache();
    clearTrendEnrichCache();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    clearTrendsCache();
    clearTrendEnrichCache();
    vi.restoreAllMocks();
  });

  it('冷启动：后端返回榜单 + repo_card_cache 批量水合直展已确认 Other 富卡（零 enrich）', async () => {
    vi.spyOn(clientModule, 'isTauri', 'get').mockReturnValue(true);
    const batchCalls = mockRepoCards({
      'acme/atlas': hydrated(makeEnrichedApp({ id: 'acme/atlas', platforms: [], icon: 'https://x/atlas.png' }), {
        confirmed_other: true,
      }),
      'acme/noicon': hydrated(makeEnrichedApp({ id: 'acme/noicon', platforms: [], icon: '' }), {
        confirmed_other: true,
      }),
    });
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValueOnce(
      trendBoardResponseFixture({
        repos: [
          { id: 'acme/atlas', name: 'acme/atlas', owner: 'acme', repo: 'atlas', stars: 1000 },
          { id: 'acme/noicon', name: 'acme/noicon', owner: 'acme', repo: 'noicon', stars: 999 },
        ],
      }),
    );
    const enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos');
    const res = await fetchTrendsResult('weekly');
    expect(res.status).toBe('ok');
    expect(res.repos.map((r) => r.id)).toEqual(['acme/atlas', 'acme/noicon']);
    expect(snapshotTrendEnrichCache(res.repos)).toEqual({});

    const session = await hydrateSession(res);
    try {
      await vi.waitFor(() => {
        const snap = session.getSnapshot();
        expect(snap.enrichedApps['acme/atlas']?.icon).toBe('https://x/atlas.png');
        expect(snap.enrichedApps['acme/noicon']).toBeDefined();
        expect(snap.confirmedOtherIds.has('acme/atlas')).toBe(true);
        expect(snap.confirmedOtherIds.has('acme/noicon')).toBe(true);
      });
      await new Promise((r) => setTimeout(r, 20));
      expect(batchCalls).toEqual([['acme/atlas', 'acme/noicon']]);
      expect(enrichSpy).not.toHaveBeenCalled();
      expect(snapshotTrendEnrichCache(res.repos)['acme/atlas']?.platforms).toEqual([]);
    } finally {
      session.dispose();
    }
  });

  it('重挂增量补缺：部分有缓存则仅缺失仓触发 enrich，不清空已有富卡', async () => {
    vi.spyOn(clientModule, 'isTauri', 'get').mockReturnValue(true);
    mockRepoCards({
      'acme/fresh': hydrated(makeEnrichedApp({ id: 'acme/fresh', platforms: ['windows'], icon: 'https://x/fresh.png' })),
    });
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValueOnce(
      trendBoardResponseFixture({
        repos: [
          { id: 'acme/fresh', name: 'acme/fresh', owner: 'acme', repo: 'fresh', stars: 1000 },
          { id: 'acme/missing', name: 'acme/missing', owner: 'acme', repo: 'missing', stars: 999 },
        ],
      }),
    );
    const enrichSpy = vi
      .spyOn(tauriApi, 'enrichTrendRepos')
      .mockImplementation(async (repos) =>
        repos.map((r) => makeEnrichedApp({ id: `${r.owner}/${r.repo}`, platforms: ['macos'] })),
      );
    const res = await fetchTrendsResult('weekly');
    const session = await hydrateSession(res);
    try {
      await vi.waitFor(() => {
        expect(enrichSpy).toHaveBeenCalledTimes(1);
      });
      expect(enrichSpy).toHaveBeenCalledWith(
        [{ owner: 'acme', repo: 'missing' }],
        false,
        'weekly',
      );
      await vi.waitFor(() => {
        expect(session.getSnapshot().enrichedApps['acme/missing']?.platforms).toEqual(['macos']);
      });
      expect(session.getSnapshot().enrichedApps['acme/fresh']?.platforms).toEqual(['windows']);
    } finally {
      session.dispose();
    }
  });

  it('hydrate 永不用旧 loading 覆盖内存已具平台值', () => {
    const healed = makeEnrichedApp({ id: 'acme/atlas', platforms: ['windows'] });
    putTrendEnrichMemory({ 'acme/atlas': healed });
    const staleLoading = makeEnrichedApp({ id: 'acme/atlas', platforms: [] });
    putTrendEnrichMemory({ 'acme/atlas': staleLoading });
    const snap = snapshotTrendEnrichCache([makeTrendRepo({ id: 'acme/atlas' })]);
    expect(snap['acme/atlas']?.platforms).toEqual(['windows']);
  });

  it('L1 归一 key 直命中：大小写/空格归一后二次命中零 IPC', async () => {
    const newKey = buildTrendsCacheKey('weekly', { language: ' Python ' });
    expect(newKey).toBe('weekly|python|');
    const spy = vi
      .spyOn(tauriApi, 'getTrendBoard')
      .mockResolvedValueOnce(
        trendBoardResponseFixture({
          repos: [{ id: 'acme/atlas', name: 'acme/atlas', owner: 'acme', repo: 'atlas', stars: 12000 }],
        }),
      );
    const res1 = await fetchTrendsResult('weekly', { language: ' Python ' });
    expect(res1.status).toBe('ok');
    expect(res1.repos).toHaveLength(1);
    const res2 = await fetchTrendsResult('weekly', { language: 'python' });
    expect(res2.repos).toHaveLength(1);
    expect(spy).toHaveBeenCalledTimes(1);
  });
});

describe('富卡落盘图标一视同仁：有/无图标重挂都直展富卡', () => {
  beforeEach(() => {
    clearTrendsCache();
    clearTrendEnrichCache();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    clearTrendsCache();
    clearTrendEnrichCache();
    vi.restoreAllMocks();
  });

  it('有真实图标与无图标空 icon 的卡片冷启动水合后都直展富卡', async () => {
    vi.spyOn(clientModule, 'isTauri', 'get').mockReturnValue(true);
    mockRepoCards({
      'acme/real': hydrated(
        makeEnrichedApp({ id: 'acme/real', platforms: ['windows'], icon: 'https://simpleicons.org/icons/rust.svg' }),
      ),
      'acme/bare': hydrated(makeEnrichedApp({ id: 'acme/bare', platforms: [], icon: '' }), { confirmed_other: true }),
    });
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValueOnce(
      trendBoardResponseFixture({
        repos: [
          { id: 'acme/real', name: 'acme/real', owner: 'acme', repo: 'real', stars: 1000 },
          { id: 'acme/bare', name: 'acme/bare', owner: 'acme', repo: 'bare', stars: 999 },
        ],
      }),
    );
    const res = await fetchTrendsResult('weekly');
    const session = await hydrateSession(res);
    try {
      await vi.waitFor(() => {
        const snap = session.getSnapshot().enrichedApps;
        expect(snap['acme/real']?.icon).toBe('https://simpleicons.org/icons/rust.svg');
        expect(snap['acme/bare']?.platforms).toEqual([]);
      });
    } finally {
      session.dispose();
    }
  });

  it('图标回填只做升级：空图标不覆盖已有真实图标，平台照常治愈', async () => {
    markTrendConfirmedOther('acme/atlas');
    putTrendEnrichMemory({
      'acme/atlas': makeEnrichedApp({
        id: 'acme/atlas',
        platforms: [],
        icon: 'https://simpleicons.org/icons/rust.svg',
      }),
    });
    putTrendEnrichMemory({
      'acme/atlas': makeEnrichedApp({ id: 'acme/atlas', platforms: [], icon: '' }),
    });
    const kept = snapshotTrendEnrichCache([makeTrendRepo({ id: 'acme/atlas' })])['acme/atlas'];
    expect(kept?.platforms).toEqual([]);
    expect(kept?.icon).toBe('https://simpleicons.org/icons/rust.svg');

    clearTrendEnrichCache();
    markTrendConfirmedOther('acme/atlas');
    putTrendEnrichMemory({
      'acme/atlas': makeEnrichedApp({ id: 'acme/atlas', platforms: [], icon: '' }),
    });
    putTrendEnrichMemory({
      'acme/atlas': makeEnrichedApp({
        id: 'acme/atlas',
        platforms: ['windows'],
        icon: 'https://simpleicons.org/icons/rust.svg',
      }),
    });
    const healed = snapshotTrendEnrichCache([makeTrendRepo({ id: 'acme/atlas' })])['acme/atlas'];
    expect(healed?.platforms).toEqual(['windows']);
    expect(healed?.icon).toBe('https://simpleicons.org/icons/rust.svg');
  });

  it('详情治愈 data: 图标不进内存，已有真实图标不受降级', async () => {
    const { upsertRepoCardFromDetail } = await import('./enrich');
    markTrendConfirmedOther('acme/atlas');
    putTrendEnrichMemory({
      'acme/atlas': makeEnrichedApp({
        id: 'acme/atlas',
        platforms: [],
        icon: 'https://simpleicons.org/icons/rust.svg',
      }),
    });
    upsertRepoCardFromDetail({
      id: 'acme/atlas',
      name: 'atlas',
      description_en: '',
      owner: 'acme',
      repo: 'atlas',
      icon: 'data:image/png;base64,AAA',
      icon_bg: '',
      description: '',
      stars: 10,
      forks: 1,
      license: 'MIT',
      latest_version: 'latest',
      changelog: '',
      readme_markdown: '',
      releases: [],
      category: 'dev',
      category_name: 'dev',
      is_verified: false,
      forge: 'github',
      forge_host: 'github.com',
      homepage: null,
      platforms: ['windows'],
    });
    const snap = snapshotTrendEnrichCache([makeTrendRepo({ id: 'acme/atlas' })]);
    expect(snap['acme/atlas']?.platforms).toEqual(['windows']);
    expect(snap['acme/atlas']?.icon).toBe('https://simpleicons.org/icons/rust.svg');
  });
});
