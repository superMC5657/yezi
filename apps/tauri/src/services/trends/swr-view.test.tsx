import { controlledPlatformBatch } from '../../test/controlledPlatformBatch';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import i18n from '../../i18n';
import { TrendsView } from '../../views/TrendsView';
import {
  makeEnrichedApp,
  makeFreshTrendCard,
  trendBoardResponseFixture,
} from '../../views/test-utils/trendFixture';
import { makeApp } from '../../views/test-utils/filterFixture';
import { tauriApi } from '../api';
import * as clientModule from '../api/client';
import { clearTrendsCache } from './cache';
import { clearPrivateSharedRepoCards, recordSharedPrivateRepos } from '../repoEnrichCache';
import * as iconStore from '../iconStore';
import { __resetIconStoreForTests, admitIconHit, getBufferedIcon } from '../iconStore';
import {
  clearTrendEnrichCache,
  peekFreshRepoCard,
  putTrendEnrichMemory,
  markTrendConfirmedOthers,
  snapshotTrendConfirmedOthers,
  snapshotTrendEnrichCache,
} from './enrich';
import type { TrendBoardResponse } from '../../types';

type FakeCard = { summary: ReturnType<typeof makeEnrichedApp>; confirmed_other: boolean; updated_at: number };

/** 模拟后端 `repo_card_cache` 存储（榜单自身 L2 缓存由 Rust `get_trend_board` 负责）。 */
async function mockBackendStores() {
  vi.spyOn(clientModule, 'isTauri', 'get').mockReturnValue(true);
  const cardStore = new Map<string, FakeCard>();
  vi.spyOn(clientModule, 'tauriInvoke').mockImplementation(async (cmd, args) => {
    const a = (args ?? {}) as Record<string, unknown>;
    if (cmd === 'get_repo_cards_batch') {
      return (a.ids as string[]).map((id) => cardStore.get(id) ?? null);
    }
    return undefined;
  });
  const now = () => Math.floor(Date.now() / 1000);
  const recordEnriched = (summary: ReturnType<typeof makeEnrichedApp>) => {
    const prev = cardStore.get(summary.id);
    cardStore.set(summary.id, {
      summary: prev && prev.summary.platforms.length > 0 ? { ...summary, platforms: prev.summary.platforms } : summary,
      confirmed_other: prev?.confirmed_other ?? false,
      updated_at: now(),
    });
  };
  const recordLite = (id: string, platforms: string[]) => {
    const key = id.trim().toLowerCase();
    const prev = cardStore.get(key);
    if (!prev) return;
    cardStore.set(key, {
      ...prev,
      summary: { ...prev.summary, platforms: platforms.length > 0 ? platforms : prev.summary.platforms },
      confirmed_other: platforms.length === 0 && prev.summary.platforms.length === 0,
    });
  };
  return { cardStore, recordEnriched, recordLite };
}

function elevenRowsResponse(): TrendBoardResponse {
  return {
    repos: Array.from({ length: 11 }, (_, i) => ({
      id: `acme/r${i}`,
      name: `acme/r${i}`,
      owner: 'acme',
      repo: `r${i}`,
      stars: 1500 + i,
      stars_gained: 10 + i,
      description: `R${i} desc`,
      url: `https://github.com/acme/r${i}`,
    })),
    growth_period: 'week',
    status: 'ok',
    stale: false,
  };
}

describe('SWR 组件直展：重挂首屏即见已确认 Other 富卡，不闪裸行', () => {
  (globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

  beforeEach(async () => {
    // Restore first, then route per-row controls through the new batch mock.
    clearTrendsCache();
    clearTrendEnrichCache();
    __resetIconStoreForTests();
    vi.restoreAllMocks();
    vi.spyOn(tauriApi, 'getPlatformsLiteBatch').mockImplementation((ids, force = false) =>
      controlledPlatformBatch(ids, id => tauriApi.getPlatformsLite(id, force)),
    );
    await i18n.changeLanguage('zh-CN');
    vi.spyOn(tauriApi, 'getSettings').mockResolvedValue({});
    vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
  });

  afterEach(() => {
    cleanup();
    clearTrendsCache();
    clearTrendEnrichCache();
    __resetIconStoreForTests();
    vi.restoreAllMocks();
  });

  it('预 hydrate 已确认 Other 后挂载直展 AppCard，无裸行占位', async () => {
    markTrendConfirmedOthers(['acme/atlas', 'acme/beacon', 'acme/comet']);
    putTrendEnrichMemory({
      'acme/atlas': makeEnrichedApp({ id: 'acme/atlas', platforms: [] }),
      'acme/beacon': makeEnrichedApp({ id: 'acme/beacon', platforms: [] }),
      'acme/comet': makeEnrichedApp({ id: 'acme/comet', platforms: [] }),
    });
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(trendBoardResponseFixture());
    vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('offline'));
    const { container } = render(
      <TrendsView
        apps={[makeApp({ id: 'other/app', name: 'Other' })]}
        favoriteIds={new Set<string>()}
        installedIds={new Set<string>()}
        installingIds={new Set<string>()}
        onOpenDetail={() => {}}
        onQuickInstall={() => {}}
        onToggleFavorite={() => {}}
        onResetPlatformFilter={() => {}}
      />,
    );
    await screen.findByText('acme/atlas enriched desc');
    await waitFor(() => {
      expect(container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(0);
    });
    expect(container.querySelector('.app-card .app-desc')).toBeTruthy();
  });
});

describe('平台随富卡缓存：L2 新鲜免验，过期才补验', () => {
  (globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

  beforeEach(async () => {
    // Restore first, then route per-row controls through the new batch mock.
    clearTrendsCache();
    clearTrendEnrichCache();
    __resetIconStoreForTests();
    vi.restoreAllMocks();
    vi.spyOn(tauriApi, 'getPlatformsLiteBatch').mockImplementation((ids, force = false) =>
      controlledPlatformBatch(ids, id => tauriApi.getPlatformsLite(id, force)),
    );
    await i18n.changeLanguage('zh-CN');
    vi.spyOn(tauriApi, 'getSettings').mockResolvedValue({});
    vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
  });

  afterEach(() => {
    cleanup();
    clearTrendsCache();
    clearTrendEnrichCache();
    __resetIconStoreForTests();
    vi.restoreAllMocks();
  });

  function renderBoard() {
    return render(
      <TrendsView
        apps={[makeApp({ id: 'other/app', name: 'Other' })]}
        platformResolvedOtherIds={new Set<string>()}
        favoriteIds={new Set<string>()}
        installedIds={new Set<string>()}
        installingIds={new Set<string>()}
        onOpenDetail={() => {}}
        onQuickInstall={() => {}}
        onToggleFavorite={() => {}}
        onResetPlatformFilter={() => {}}
      />,
    );
  }

  it('L2 按原始时间直展：仅刷新恰好到期和无时间戳的行，未到期行不续期', async () => {
    const now = 1_700_000_000;
    vi.spyOn(Date, 'now').mockReturnValue(now * 1000);
    const response = trendBoardResponseFixture();
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(response);
    const times = [now - 43_199, now - 43_200, 0];
    const batch = vi.spyOn(tauriApi, 'getRepoCardsBatch').mockResolvedValue(
      response.repos.map(({ id }, i) => ({
        summary: makeEnrichedApp({ id, icon: 'https://x/r.png' }),
        confirmed_other: false,
        updated_at: times[i],
      })),
    );
    const enrich = vi.spyOn(tauriApi, 'enrichTrendRepos').mockResolvedValue([null, null]);
    const lite = vi.spyOn(tauriApi, 'getPlatformsLite');
    const icons = vi.spyOn(tauriApi, 'getConfirmedIconsBatch');
    renderBoard();

    for (const { id } of response.repos) await screen.findByText(`${id} enriched desc`);
    await waitFor(() => expect(enrich).toHaveBeenCalledTimes(1));
    expect(batch).toHaveBeenCalledTimes(1);
    expect(enrich.mock.calls[0]?.[0]).toEqual([
      { owner: 'acme', repo: 'beacon' },
      { owner: 'acme', repo: 'comet' },
    ]);
    expect(peekFreshRepoCard('acme/atlas', now * 1000 + 999)).toBeDefined();
    expect(peekFreshRepoCard('acme/atlas', now * 1000 + 1000)).toBeUndefined();
    expect(peekFreshRepoCard('acme/beacon')).toBeUndefined();
    expect(peekFreshRepoCard('acme/comet')).toBeUndefined();
    expect(lite).not.toHaveBeenCalled();
    expect(icons).not.toHaveBeenCalled();
  });

  it('登出不能落定晚到的私有富卡或图标', async () => {
    const board = trendBoardResponseFixture();
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(board);
    let resolveBatch!: (value: Awaited<ReturnType<typeof tauriApi.getRepoCardsBatch>>) => void;
    const batch = vi.spyOn(tauriApi, 'getRepoCardsBatch').mockImplementationOnce(
      () => new Promise((resolve) => { resolveBatch = resolve; }),
    ).mockResolvedValue([]);
    vi.spyOn(tauriApi, 'enrichTrendRepos').mockResolvedValue([]);
    renderBoard();
    await waitFor(() => expect(batch).toHaveBeenCalledTimes(1));
    await act(async () => {
      clearPrivateSharedRepoCards();
      window.dispatchEvent(new CustomEvent('yezi:oauth-changed'));
      resolveBatch([{
        summary: makeEnrichedApp({
          id: 'acme/atlas',
          description: 'Private fixture only',
          icon: 'https://x/private-fixture.png',
        }),
        is_private: true,
        confirmed_other: false,
        updated_at: Math.floor(Date.now() / 1000),
      }, null, null]);
    });
    await screen.findByText('acme/atlas');
    expect(screen.queryByText('Private fixture only')).toBeNull();
    expect(peekFreshRepoCard('acme/atlas')).toBeUndefined();
    expect(getBufferedIcon('acme/atlas')).not.toBe('https://x/private-fixture.png');
  });

  it('已缓存的私有行只用临时图标，不回读共享 URL 或启动后台补图', async () => {
    const id = 'acme/atlas';
    const remoteIcon = 'https://safe.example/private-fixture.png';
    recordSharedPrivateRepos([id]);
    putTrendEnrichMemory({ [id]: makeEnrichedApp({ id, icon: remoteIcon, description: 'Private warm card' }) });
    admitIconHit({ id, icon: remoteIcon, via: 'm2' });
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(trendBoardResponseFixture({
      repos: trendBoardResponseFixture().repos.filter((row) => row.id === id),
    }));
    const hydrate = vi.spyOn(tauriApi, 'getRepoCardsBatch').mockResolvedValue([]);
    const enrich = vi.spyOn(tauriApi, 'enrichTrendRepos').mockResolvedValue([]);
    const glimpse = vi.spyOn(iconStore, 'requestIconLocalCache').mockImplementation(() => {});
    const backfill = vi.spyOn(tauriApi, 'getConfirmedIconsBatch').mockResolvedValue([]);
    try {
      renderBoard();
      const row = (await screen.findByText('Private warm card')).closest('.app-card');
      expect(getBufferedIcon(id)).toBe(remoteIcon); // A different view could have populated this key.
      expect(row?.querySelector('.app-icon-image')).toBeNull();
      expect(glimpse).not.toHaveBeenCalled();
      expect(backfill).not.toHaveBeenCalled();
      expect(hydrate).not.toHaveBeenCalled();
      expect(enrich).not.toHaveBeenCalled();
    } finally {
      clearPrivateSharedRepoCards();
    }
  });

  it('未充实行移入收录：保留仓库名展示，IPC 仅传真实简介，缺失时留空', async () => {
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(trendBoardResponseFixture());
    vi.spyOn(tauriApi, 'getRepoCardsBatch').mockResolvedValue([]);
    vi.spyOn(tauriApi, 'enrichTrendRepos').mockResolvedValue([]);
    const invoke = vi.spyOn(clientModule, 'tauriInvoke').mockImplementation(async (cmd, args) => {
      if (cmd === 'move_in_to_draft') return args?.app;
      return undefined;
    });
    renderBoard();

    await screen.findByText('acme/comet');
    fireEvent.click(await screen.findByTestId('trend-move-in-acme/comet'));
    fireEvent.click(await screen.findByTestId('trend-move-in-acme/atlas'));
    await waitFor(() => expect(invoke.mock.calls.filter(([cmd]) => cmd === 'move_in_to_draft')).toEqual([
      ['move_in_to_draft', { app: expect.objectContaining({ id: 'acme/comet', name: 'acme/comet', description: '' }) }],
      ['move_in_to_draft', { app: expect.objectContaining({ id: 'acme/atlas', description: 'Atlas desc' }) }],
    ]));
    expect(tauriApi.openUrl).not.toHaveBeenCalled();
  });

  it('L2全具平台零lite零enrich：11仓新鲜具平台直展富卡，后台零补验', async () => {
    const bulk: Record<string, ReturnType<typeof makeEnrichedApp>> = {};
    for (let i = 0; i < 11; i += 1) {
      bulk[`acme/r${i}`] = makeEnrichedApp({
        id: `acme/r${i}`,
        platforms: ['windows'],
        icon: 'https://x/r.png',
      });
    }
    putTrendEnrichMemory(bulk);
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(elevenRowsResponse());
    const enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos');
    const liteSpy = vi.spyOn(tauriApi, 'getPlatformsLite');
    const { container } = renderBoard();

    await screen.findByText('acme/r0 enriched desc');
    await waitFor(() => {
      expect(container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(0);
    });
    expect(container.querySelectorAll('.app-card').length).toBeGreaterThanOrEqual(11);
    await new Promise((r) => setTimeout(r, 50));
    expect(enrichSpy).not.toHaveBeenCalled();
    expect(liteSpy).not.toHaveBeenCalled();
  });

  it('池内混合：具平台直展，平台未知卡免 enrich 只经 lite 落定', async () => {
    const bulk: Record<string, ReturnType<typeof makeEnrichedApp>> = {};
    for (let i = 0; i < 11; i += 1) {
      bulk[`acme/r${i}`] =
        i % 2 === 0
          ? makeEnrichedApp({ id: `acme/r${i}`, platforms: ['windows'], icon: 'https://x/r.png' })
          : makeEnrichedApp({ id: `acme/r${i}`, platforms: [], icon: '' });
    }
    putTrendEnrichMemory(bulk);
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(elevenRowsResponse());
    const enrichSpy = vi
      .spyOn(tauriApi, 'enrichTrendRepos')
      .mockImplementation(async (rs) =>
        rs.map((r) => makeFreshTrendCard({ id: `${r.owner}/${r.repo}`, platforms: [], icon: '' })),
      );
    const liteSpy = vi
      .spyOn(tauriApi, 'getPlatformsLite')
      .mockImplementation(async (id: string) => ({ id, platforms: [], is_stale: false }));
    const { container } = renderBoard();

    await screen.findByText('acme/r0 enriched desc');
    await waitFor(() => {
      expect(liteSpy).toHaveBeenCalledTimes(5);
    });
    const calledIds = liteSpy.mock.calls.map(([id]) => String(id).trim().toLowerCase()).sort();
    expect(calledIds).toEqual(['acme/r1', 'acme/r3', 'acme/r5', 'acme/r7', 'acme/r9']);
    expect(enrichSpy).not.toHaveBeenCalled();
    await waitFor(() => {
      expect(container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(0);
    });
    expect(container.querySelectorAll('.app-card').length).toBeGreaterThanOrEqual(11);
  });

  it('无池命中时：网络重拉 + enrich 落定后调 getPlatformsLite', async () => {
    vi.spyOn(clientModule, 'isTauri', 'get').mockReturnValue(true);
    vi.spyOn(clientModule, 'tauriInvoke').mockResolvedValue(undefined as never);
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(trendBoardResponseFixture());
    vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (rs) =>
      rs.map((r) => makeFreshTrendCard({ id: `${r.owner}/${r.repo}`, platforms: [], icon: '' })),
    );
    const liteSpy = vi
      .spyOn(tauriApi, 'getPlatformsLite')
      .mockImplementation(async (id: string) => ({ id, platforms: [], is_stale: false }));
    const { container } = renderBoard();

    await screen.findByText('acme/atlas enriched desc', undefined, { timeout: 5000 });
    expect(container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(0);
    await waitFor(
      () => {
        expect(liteSpy.mock.calls.length).toBeGreaterThan(0);
      },
      { timeout: 5000 },
    );
  }, 15_000);

  it('lite 推导出具平台后重启直展：卡片经 repo_card_cache 水合零 lite', async () => {
    const backend = await mockBackendStores();
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(trendBoardResponseFixture());
    const enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (rs) =>
      rs.map((r) => {
        const card = makeEnrichedApp({ id: `${r.owner}/${r.repo}`, platforms: [], icon: '' });
        backend.recordEnriched(card);
        return card;
      }),
    );
    const liteSpy = vi.spyOn(tauriApi, 'getPlatformsLite').mockImplementation(async (id: string) => {
      backend.recordLite(id, ['windows']);
      return { id, platforms: ['windows'], is_stale: false };
    });
    const first = renderBoard();
    await screen.findByText('acme/atlas enriched desc');
    await waitFor(() => {
      expect(liteSpy).toHaveBeenCalledTimes(3);
    });
    await new Promise((r) => setTimeout(r, 50));
    first.unmount();
    cleanup();

    clearTrendsCache();
    clearTrendEnrichCache();
    __resetIconStoreForTests();
    enrichSpy.mockClear();
    liteSpy.mockClear();
    const second = renderBoard();
    await screen.findByText('acme/atlas enriched desc');
    await waitFor(() => {
      expect(second.container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(0);
    });
    await new Promise((r) => setTimeout(r, 80));
    expect(enrichSpy).not.toHaveBeenCalled();
    expect(liteSpy).not.toHaveBeenCalled();
    expect(snapshotTrendEnrichCache()['acme/atlas']?.platforms).toEqual(['windows']);
    expect(snapshotTrendEnrichCache()['acme/comet']?.platforms).toEqual(['windows']);
  });
});

describe('已确认Other落盘：重挂零lite直展Other卡、具平台可升级覆盖', () => {
  (globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

  beforeEach(async () => {
    // Restore first, then route per-row controls through the new batch mock.
    clearTrendsCache();
    clearTrendEnrichCache();
    __resetIconStoreForTests();
    vi.restoreAllMocks();
    vi.spyOn(tauriApi, 'getPlatformsLiteBatch').mockImplementation((ids, force = false) =>
      controlledPlatformBatch(ids, id => tauriApi.getPlatformsLite(id, force)),
    );
    await i18n.changeLanguage('zh-CN');
    vi.spyOn(tauriApi, 'getSettings').mockResolvedValue({});
    vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
  });

  afterEach(() => {
    cleanup();
    clearTrendsCache();
    clearTrendEnrichCache();
    __resetIconStoreForTests();
    vi.restoreAllMocks();
  });

  function renderBoard() {
    return render(
      <TrendsView
        apps={[makeApp({ id: 'other/app', name: 'Other' })]}
        platformResolvedOtherIds={new Set<string>()}
        favoriteIds={new Set<string>()}
        installedIds={new Set<string>()}
        installingIds={new Set<string>()}
        onOpenDetail={() => {}}
        onQuickInstall={() => {}}
        onToggleFavorite={() => {}}
        onResetPlatformFilter={() => {}}
      />,
    );
  }

  it('已确认 Other 跨重启：repo_card_cache 带回 confirmed_other，重挂零 lite 零 enrich 直展 Other 卡', async () => {
    const backend = await mockBackendStores();
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(trendBoardResponseFixture());
    const enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (rs) =>
      rs.map((r) => {
        const card = makeEnrichedApp({ id: `${r.owner}/${r.repo}`, platforms: [], icon: '' });
        backend.recordEnriched(card);
        return card;
      }),
    );
    const liteSpy = vi.spyOn(tauriApi, 'getPlatformsLite').mockImplementation(async (id: string) => {
      backend.recordLite(id, []);
      return { id, platforms: [], is_stale: false };
    });
    const first = renderBoard();
    await screen.findByText('acme/atlas enriched desc');
    await waitFor(() => {
      expect(liteSpy).toHaveBeenCalledTimes(3);
    });
    await waitFor(() => {
      expect(snapshotTrendConfirmedOthers()).toContain('acme/atlas');
    });
    expect(backend.cardStore.get('acme/atlas')?.confirmed_other).toBe(true);
    first.unmount();
    cleanup();

    clearTrendsCache();
    clearTrendEnrichCache();
    __resetIconStoreForTests();
    enrichSpy.mockClear();
    liteSpy.mockClear();
    const second = renderBoard();
    await screen.findByText('acme/atlas enriched desc');
    await waitFor(() => {
      expect(second.container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(0);
    });
    expect(second.container.querySelectorAll('.app-card').length).toBeGreaterThanOrEqual(3);
    await new Promise((r) => setTimeout(r, 80));
    expect(liteSpy).not.toHaveBeenCalled();
    expect(enrichSpy).not.toHaveBeenCalled();
    expect(snapshotTrendConfirmedOthers()).toContain('acme/atlas');
    expect(snapshotTrendConfirmedOthers()).toContain('acme/beacon');
    expect(snapshotTrendEnrichCache()['acme/atlas']?.platforms).toEqual([]);
  });

  it('具平台可升级覆盖：Other 确认后具平台到达即移除确认，未知空平台不覆盖具平台', async () => {
    await mockBackendStores();
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(trendBoardResponseFixture());
    vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (rs) =>
      rs.map((r) => makeFreshTrendCard({ id: `${r.owner}/${r.repo}`, platforms: [], icon: '' })),
    );
    const liteSpy = vi.spyOn(tauriApi, 'getPlatformsLite').mockImplementation(async (id: string) => {
      const k = String(id).trim().toLowerCase();
      if (k === 'acme/comet') return { id, platforms: ['windows'], is_stale: false };
      return { id, platforms: [], is_stale: false };
    });
    renderBoard();
    await screen.findByText('acme/atlas enriched desc');
    await waitFor(() => {
      expect(liteSpy).toHaveBeenCalledTimes(3);
    });
    await waitFor(() => {
      expect(snapshotTrendConfirmedOthers()).toContain('acme/atlas');
    });
    expect(snapshotTrendEnrichCache()['acme/comet']?.platforms).toEqual(['windows']);
    expect(snapshotTrendConfirmedOthers()).not.toContain('acme/comet');

    putTrendEnrichMemory({ 'acme/atlas': makeEnrichedApp({ id: 'acme/atlas', platforms: ['windows'] }) });
    expect(snapshotTrendConfirmedOthers()).not.toContain('acme/atlas');
    putTrendEnrichMemory({ 'acme/atlas': makeEnrichedApp({ id: 'acme/atlas', platforms: [] }) });
    expect(snapshotTrendEnrichCache()['acme/atlas']?.platforms).toEqual(['windows']);
  });
});

describe('重挂图标自愈：SWR 空图标经 DB-only 回填，不走网络', () => {
  (globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

  beforeEach(async () => {
    // Restore first, then route per-row controls through the new batch mock.
    clearTrendsCache();
    clearTrendEnrichCache();
    __resetIconStoreForTests();
    vi.restoreAllMocks();
    vi.spyOn(tauriApi, 'getPlatformsLiteBatch').mockImplementation((ids, force = false) =>
      controlledPlatformBatch(ids, id => tauriApi.getPlatformsLite(id, force)),
    );
    await i18n.changeLanguage('zh-CN');
    vi.spyOn(tauriApi, 'getSettings').mockResolvedValue({});
    vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
  });

  afterEach(() => {
    cleanup();
    clearTrendsCache();
    clearTrendEnrichCache();
    __resetIconStoreForTests();
    vi.restoreAllMocks();
  });

  function renderBoard() {
    return render(
      <TrendsView
        apps={[makeApp({ id: 'other/app', name: 'Other' })]}
        platformResolvedOtherIds={new Set<string>()}
        favoriteIds={new Set<string>()}
        installedIds={new Set<string>()}
        installingIds={new Set<string>()}
        onOpenDetail={() => {}}
        onQuickInstall={() => {}}
        onToggleFavorite={() => {}}
        onResetPlatformFilter={() => {}}
      />,
    );
  }

  it('SWR 快照空图标经 getConfirmedIconsBatch 回填实图：零 enrich 零 lite 零 getOrFetchIcon', async () => {
    putTrendEnrichMemory({
      'acme/atlas': makeEnrichedApp({ id: 'acme/atlas', platforms: ['windows'], icon: '' }),
      'acme/beacon': makeEnrichedApp({ id: 'acme/beacon', platforms: ['windows'], icon: '' }),
      'acme/comet': makeEnrichedApp({ id: 'acme/comet', platforms: ['windows'], icon: '' }),
    });
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(trendBoardResponseFixture());
    const enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos');
    const liteSpy = vi.spyOn(tauriApi, 'getPlatformsLite');
    const cycleSpy = vi
      .spyOn(tauriApi, 'getConfirmedIconsBatch')
      .mockImplementation(async (ids: string[]) =>
        ids.map((id) => `https://icons.example.com/${String(id).replace('/', '-')}.png`),
      );
    const fetchIconSpy = vi.spyOn(tauriApi, 'getOrFetchIcon');
    const { container } = renderBoard();

    await screen.findByText('acme/atlas enriched desc');
    await waitFor(() => {
      expect(container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(0);
    });
    await waitFor(() => {
      expect(cycleSpy).toHaveBeenCalledTimes(1);
    });
    const calledIds = (cycleSpy.mock.calls[0]?.[0] as string[]).map((s) =>
      String(s).trim().toLowerCase(),
    );
    expect(calledIds.sort()).toEqual(['acme/atlas', 'acme/beacon', 'acme/comet']);
    await waitFor(() => {
      const imgs = [...container.querySelectorAll('.app-icon-image')] as HTMLImageElement[];
      const srcs = imgs.map((img) => img.getAttribute('src') ?? '');
      expect(srcs.filter((s) => s.includes('https://icons.example.com/')).length).toBeGreaterThanOrEqual(3);
    });
    await new Promise((r) => setTimeout(r, 50));
    expect(enrichSpy).not.toHaveBeenCalled();
    expect(liteSpy).not.toHaveBeenCalled();
    expect(fetchIconSpy).not.toHaveBeenCalled();
  });

  it('单仓 enrich 返回 null 时同榜不连环重入调用 enrichTrendRepos（保护后端趋势通道世代与流式探测）', async () => {
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(trendBoardResponseFixture());
    const enrichSpy = vi
      .spyOn(tauriApi, 'enrichTrendRepos')
      .mockImplementation(async (rs) =>
        rs.map((r) => {
          const id = `${r.owner}/${r.repo}`.toLowerCase();
          if (id === 'acme/comet') return null;
          return makeEnrichedApp({ id, platforms: ['windows'], icon: 'https://icons.example.com/ok.png' });
        }),
      );
    const { container } = renderBoard();

    await screen.findByText('acme/atlas enriched desc');
    await screen.findByText('acme/beacon enriched desc');
    expect(container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(1);
    await new Promise((r) => setTimeout(r, 80));
    expect(enrichSpy).toHaveBeenCalledTimes(1);
  });

  it('enrich 返回预确认 data: 图标时写入 M1 iconStore 直显，且 trendEnrichCache 保持 icon 空串', async () => {
    vi.spyOn(clientModule, 'isTauri', 'get').mockReturnValue(true);
    vi.spyOn(clientModule, 'tauriInvoke').mockResolvedValue(undefined as never);
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(trendBoardResponseFixture());
    const dataUri = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';
    vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (rs) =>
      rs.map((r) =>
        makeFreshTrendCard({
          id: `${r.owner}/${r.repo}`,
          platforms: [],
          icon: `${r.owner}/${r.repo}` === 'acme/atlas' ? dataUri : '',
        }),
      ),
    );
    vi.spyOn(tauriApi, 'getPlatformsLite').mockImplementation(async (id: string) => ({
      id,
      platforms: ['windows'],
      is_stale: false,
    }));

    const { container } = renderBoard();
    await screen.findByText('acme/atlas enriched desc');
    expect(getBufferedIcon('acme/atlas')).toBe(dataUri);

    await waitFor(() => {
      const imgs = [...container.querySelectorAll('.app-icon-image')] as HTMLImageElement[];
      expect(imgs.some((img) => img.getAttribute('src') === dataUri)).toBe(true);
    });

    await waitFor(() => {
      expect(snapshotTrendEnrichCache()['acme/atlas']?.platforms).toEqual(['windows']);
    });
    expect(snapshotTrendEnrichCache()['acme/atlas']?.icon).toBe('');
  });
});
