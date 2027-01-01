import { controlledPlatformBatch } from '../test/controlledPlatformBatch';
/** 测试趋势榜前端调度、L1 缓存契约与视图交互。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockInstance } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import i18n from '../i18n';
import type { AppSummary, TrendBoardId, TrendBoardResponse } from '../types';
import * as trendsFacade from '../services/trends';
import {
  clearTrendEnrichCache,
  clearTrendsCache,
  fetchTrendsResult,
  formatStars,
  matchCatalogApp,
  buildTrendCatalogLookup,
  putTrendEnrichMemory,
  resolveTrendBoard,
} from '../services/trends';
import { TrendsView } from './TrendsView';
import {
  makeEnrichedApp,
  makeTrendRepo,
  repoIds,
  trendBoardResponseFixture,
} from './test-utils/trendFixture';
import { makeApp } from './test-utils/filterFixture';
import {
  loadPersistedTrendBoard,
  persistTrendBoard,
  TREND_BOARD_STORAGE_KEY,
} from './TrendsView/useTrendBoard';
import { tauriApi } from '../services/api';
import { patchIconMirror } from '../services/iconStore';
import { zlogInfo, zlogWarn } from '../lib/z-log';

vi.mock('../lib/z-log', () => ({
  zlogInfo: vi.fn(),
  zlogWarn: vi.fn(),
  zlogError: vi.fn(),
}));

type TrendCall = {
  board: TrendBoardId;
  opts?: { language?: string; category?: string; forceRefresh?: boolean };
};

let trendSpy: MockInstance<
  (
    board: TrendBoardId,
    opts?: { language?: string; category?: string; forceRefresh?: boolean },
  ) => Promise<TrendBoardResponse>
>;
let rawFetchMock: ReturnType<typeof vi.fn>;
let boardCalls: TrendCall[];
let nextBoardResponse: TrendBoardResponse | Error;

beforeEach(() => {
  vi.spyOn(tauriApi, 'getPlatformsLiteBatch').mockImplementation((ids, force = false) =>
      controlledPlatformBatch(ids, id => tauriApi.getPlatformsLite(id, force)),
    );
  clearTrendsCache();
  boardCalls = [];
  nextBoardResponse = trendBoardResponseFixture();
  rawFetchMock = vi.fn(async () => {
    throw new Error('raw fetch must not be used by trends');
  });
  vi.stubGlobal('fetch', rawFetchMock);
  trendSpy = vi.spyOn(tauriApi, 'getTrendBoard').mockImplementation(async (board, opts) => {
    boardCalls.push({ board, opts });
    if (nextBoardResponse instanceof Error) throw nextBoardResponse;
    return nextBoardResponse;
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
  trendSpy.mockRestore();
});

async function clickTrendsRefresh(): Promise<void> {
  const btn = (await screen.findByTestId('trends-refresh')) as HTMLButtonElement;
  await waitFor(() => expect(btn.disabled).toBe(false));
  await new Promise((r) => setTimeout(r, 20));
  fireEvent.click(btn);
}

describe('榜单数据源与门面契约', () => {
  it('公共门面仅导出当前公开接口，不泄漏已废弃历史导出与内部微步骤', () => {
    for (const name of [
      'sortAppsLocally',
      'fetchOSSInsightRepos',
      'fetchHNRepos',
      'fetchGitHubWindowRepos',
      'buildGitHubWindowQuery',
      'BOARD_TO_PERIOD',
      'TRENDING_SINCE',
      'DOFORCE_URL',
      'buildTrendingUrl',
      'fetchTrendingRepos',
      'buildDoforceUrl',
      'fetchDoforceRepos',
      'fetchGitHubNewRepos',
      'normalizeProxyPrefix',
    ]) {
      expect(name in trendsFacade, name).toBe(false);
    }
  });

  it('非法 board 直接抛错', async () => {
    await expect(fetchTrendsResult('day' as never)).rejects.toThrow(/unknown board/);
    await expect(fetchTrendsResult('week' as never)).rejects.toThrow(/unknown board/);
    await expect(fetchTrendsResult('all' as never)).rejects.toThrow(/unknown board/);
    await expect(fetchTrendsResult('top' as never)).rejects.toThrow(/unknown board/);
    await expect(fetchTrendsResult('category' as never)).rejects.toThrow(/unknown board/);
    expect(trendSpy).not.toHaveBeenCalled();
  });

  it('经 Rust get_trend_board 抓取（不直发 WebView fetch），正确映射字段与状态', async () => {
    const res = await fetchTrendsResult('daily', { language: 'Python' });
    expect(res.status).toBe('ok');
    expect(res.stale).toBe(false);
    expect(repoIds(res.repos)).toEqual(['acme/atlas', 'acme/beacon', 'acme/comet']);
    expect(res.repos[0]?.starsGained).toBe(1234);
    expect(boardCalls[0]).toEqual({ board: 'daily', opts: { language: 'Python' } });
    expect(rawFetchMock).not.toHaveBeenCalled();

    nextBoardResponse = { repos: [], growth_period: 'week', status: 'empty', stale: false };
    await expect(fetchTrendsResult('weekly')).resolves.toEqual({ repos: [], status: 'empty', stale: false });

    nextBoardResponse = { repos: [], growth_period: 'today', status: 'error', error_kind: 'rate-limited', stale: false };
    await expect(fetchTrendsResult('rising')).resolves.toEqual({
      repos: [],
      status: 'error',
      errorKind: 'rate-limited',
      stale: false,
    });

    vi.mocked(zlogWarn).mockClear();
    nextBoardResponse = new Error('ipc boom');
    await expect(fetchTrendsResult('healthy', { forceRefresh: true })).resolves.toEqual({
      repos: [],
      status: 'error',
      errorKind: 'unavailable',
      stale: false,
    });
    expect(vi.mocked(zlogWarn).mock.calls.some(([m]) => String(m).includes('board=healthy'))).toBe(true);
  });

  it('正常拉榜成功不刷屏冗余 info 日志；L1 成功写入缓存，错误不写入', async () => {
    vi.mocked(zlogInfo).mockClear();
    await fetchTrendsResult('weekly', { language: 'Python' });
    await fetchTrendsResult('weekly', { language: 'Python' });
    expect(vi.mocked(zlogInfo)).not.toHaveBeenCalled();
    expect(boardCalls).toHaveLength(1);

    await fetchTrendsResult('weekly', { language: 'Python', forceRefresh: true });
    expect(boardCalls).toHaveLength(2);

    boardCalls.length = 0;
    nextBoardResponse = { repos: [], growth_period: 'month', status: 'error', error_kind: 'unavailable', stale: false };
    await fetchTrendsResult('monthly');
    await fetchTrendsResult('monthly');
    expect(boardCalls).toHaveLength(2);
  });
});

describe('门面辅助函数与抓取入口', () => {
  it('抓取入口经 trends 门面返回 repos', async () => {
    const { repos } = await fetchTrendsResult('weekly');
    expect(repoIds(repos)).toHaveLength(3);
  });

  it('formatStars 与 AppCard 规范对齐', () => {
    expect(formatStars(999)).toBe('999');
    expect(formatStars(1500)).toBe('1.5k');
  });

  it('makeTrendRepo 兜底 owner/repo 解析', () => {
    const r = makeTrendRepo({ id: 'acme/nova', stars: 10 });
    expect(r.owner).toBe('acme');
    expect(r.repo).toBe('nova');
    expect(r.url).toBe('https://github.com/acme/nova');
  });

  it('matchCatalogApp：按 id 命中、未知返回 undefined', () => {
    const catalog = [
      makeApp({ id: 'acme/atlas', name: 'Atlas', owner: 'acme', repo: 'atlas', category: 'dev' }),
    ];
    const atlas = makeTrendRepo({ id: 'acme/atlas', stars: 12000 });
    expect(matchCatalogApp(atlas, buildTrendCatalogLookup(catalog))?.id).toBe('acme/atlas');
    expect(matchCatalogApp(makeTrendRepo({ id: 'unknown/void', stars: 1 }), buildTrendCatalogLookup(catalog))).toBeUndefined();
  });
});

describe('TrendsView 未收录行 enrich：成功升 AppCard，失败留小行', () => {
  (globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

  type EnrichFn = (repos: { owner: string; repo: string }[]) => Promise<(AppSummary | null)[]>;
  let enrichSpy: MockInstance<EnrichFn>;
  let settingsSpy: MockInstance<() => Promise<Record<string, string>>>;
  let openUrlSpy: MockInstance<(url: string) => Promise<void>>;

  beforeEach(async () => {
    await i18n.changeLanguage('zh-CN');
    settingsSpy = vi.spyOn(tauriApi, 'getSettings').mockResolvedValue({});
    openUrlSpy = vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
  });

  afterEach(() => {
    enrichSpy?.mockRestore();
    settingsSpy.mockRestore();
    openUrlSpy.mockRestore();
    cleanup();
  });

  function renderUncatalogedBoard() {
    const onQuickInstall = vi.fn();
    const utils = render(
      <TrendsView
        apps={[makeApp({ id: 'other/app', name: 'Other' })]}
        favoriteIds={new Set<string>()}
        installedIds={new Set<string>()}
        installingIds={new Set<string>()}
        onOpenDetail={() => {}}
        onQuickInstall={onQuickInstall}
        onToggleFavorite={() => {}}
        onResetPlatformFilter={() => {}}
      />,
    );
    return { ...utils, onQuickInstall };
  }

  it('enrich 成功渲染 AppCard 行：描述 + 涨星徽标；右按钮直开 GitHub 且不走安装链', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (repos) =>
      repos.map((r) => makeEnrichedApp({ id: `${r.owner}/${r.repo}` })),
    );
    const { container, onQuickInstall } = renderUncatalogedBoard();

    await clickTrendsRefresh();
    const descEl = await screen.findByText('acme/atlas enriched desc');
    const card = descEl.closest('.app-card');
    expect(card).toBeTruthy();
    expect(card?.querySelector('.trend-gain')?.textContent).toBe('本周 +1.2k');
    expect(card?.querySelector('.app-tag-star')?.textContent).toContain('1.5k');

    const actionBtn = card?.querySelector('.btn-install');
    expect(actionBtn).toBeTruthy();
    fireEvent.click(actionBtn!);
    expect(openUrlSpy).toHaveBeenCalledWith('https://github.com/acme/atlas');
    expect(onQuickInstall).not.toHaveBeenCalled();
    expect(container.querySelector('.trend-uncataloged-row')).toBeNull();
    expect(screen.queryByTestId('trends-skeleton')).toBeNull();
    expect(container.querySelector('.trends-skeleton')).toBeNull();
  });

  it('enrich 失败保留旧小行，榜单永不因此变空', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('offline'));
    const { container } = renderUncatalogedBoard();

    await clickTrendsRefresh();
    await screen.findByText('acme/atlas');
    await waitFor(() => {
      expect(enrichSpy).toHaveBeenCalled();
    });
    await waitFor(() => {
      expect(container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(3);
    });
    expect(container.querySelector('.app-card .app-desc')).toBeNull();
    expect(screen.queryByTestId('trends-skeleton')).toBeNull();
    expect(container.querySelector('.trends-skeleton')).toBeNull();
  });
});

describe('TrendsView 平台过滤与榜单口径计数', () => {
  (globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

  type EnrichFn = (repos: { owner: string; repo: string }[]) => Promise<(AppSummary | null)[]>;
  let enrichSpy: MockInstance<EnrichFn>;
  let settingsSpy: MockInstance<() => Promise<Record<string, string>>>;
  let openUrlSpy: MockInstance<(url: string) => Promise<void>>;

  beforeEach(async () => {
    await i18n.changeLanguage('zh-CN');
    settingsSpy = vi.spyOn(tauriApi, 'getSettings').mockResolvedValue({});
    openUrlSpy = vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
  });

  afterEach(() => {
    enrichSpy?.mockRestore();
    settingsSpy.mockRestore();
    openUrlSpy.mockRestore();
    cleanup();
  });

  function renderBoard(extraProps?: {
    apps?: AppSummary[];
    allApps?: AppSummary[];
    selectedPlatforms?: ReadonlySet<string>;
    onDisplayPlatformCounts?: (counts: Record<string, number>) => void;
  }) {
    const catalogApps = extraProps?.apps ?? [makeApp({ id: 'other/app', name: 'Other' })];
    return render(
      <TrendsView
        apps={catalogApps}
        allApps={extraProps?.allApps}
        selectedPlatforms={extraProps?.selectedPlatforms}
        onDisplayPlatformCounts={extraProps?.onDisplayPlatformCounts}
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

  it('取消 Other：裸远端行加载中恒可见（loading 不看 Other 勾选）', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('offline'));
    const { container } = renderBoard({
      selectedPlatforms: new Set(['windows', 'macos', 'linux', 'ios', 'android']),
    });
    await clickTrendsRefresh();
    await screen.findByText('acme/atlas');
    await waitFor(() => {
      expect(container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(3);
    });
  });

  it('空选择不放行平台未决的裸远端行', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('offline'));
    const { container } = renderBoard({ selectedPlatforms: new Set() });
    await clickTrendsRefresh();
    await waitFor(() => expect(container.querySelector('.trends-empty:not(.trends-error) .filter-empty-reset')).not.toBeNull());
    expect(container.querySelectorAll('.trend-uncataloged-row, .app-card')).toHaveLength(0);
  });

  it('不传 selectedPlatforms 时不过滤（3 个裸行保留）', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('offline'));
    const { container } = renderBoard();
    await clickTrendsRefresh();
    await screen.findByText('acme/atlas');
    await waitFor(() => {
      expect(container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(3);
    });
    expect(container.querySelector('.filter-empty-reset')).toBeNull();
  });

  it('收录命中行按其平台过滤：windows 收录在仅 ios+other 下直接消失（不降级为小行）', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('offline'));
    const atlas = makeApp({ id: 'acme/atlas', name: 'Atlas', platforms: ['windows'] });
    const { container } = renderBoard({
      apps: [atlas],
      allApps: [atlas],
      selectedPlatforms: new Set(['ios', 'other']),
    });
    await clickTrendsRefresh();
    await screen.findByText('acme/beacon');
    expect(container.textContent).not.toContain('Atlas');
    expect(container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(2);
  });

  it('上报榜单分布：enrich 回填 [] 即 loading 不计数（全部桶为 0）', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (repos) =>
      repos.map((r) => makeEnrichedApp({ id: `${r.owner}/${r.repo}`, platforms: [] })),
    );
    const onDisplayPlatformCounts = vi.fn();
    renderBoard({ onDisplayPlatformCounts });
    await clickTrendsRefresh();
    await screen.findByText('acme/atlas enriched desc');
    await waitFor(() => {
      const calls = onDisplayPlatformCounts.mock.calls;
      const last = calls[calls.length - 1]?.[0];
      expect(last).toEqual({
        windows: 0,
        macos: 0,
        linux: 0,
        ios: 0,
        android: 0,
        other: 0,
      });
    });
  });

  it('上报榜单分布不随平台勾选变化：0/6 全不选时仍按全榜单计数', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (repos) =>
      repos.map((r) => makeEnrichedApp({ id: `${r.owner}/${r.repo}`, platforms: ['windows'] })),
    );
    const onDisplayPlatformCounts = vi.fn();
    const { container } = renderBoard({ selectedPlatforms: new Set<string>(), onDisplayPlatformCounts });
    await clickTrendsRefresh();
    await waitFor(() => {
      const calls = onDisplayPlatformCounts.mock.calls;
      const last = calls[calls.length - 1]?.[0];
      expect(last?.windows).toBe(3);
    });
    expect(container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(0);
  });
});

describe('TrendsView 榜单选项卡记忆（yezi.trends.opts）', () => {
  (globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

  type EnrichFn = (repos: { owner: string; repo: string }[]) => Promise<(AppSummary | null)[]>;
  let enrichSpy: MockInstance<EnrichFn>;
  let settingsSpy: MockInstance<() => Promise<Record<string, string>>>;

  beforeEach(async () => {
    await i18n.changeLanguage('zh-CN');
    window.localStorage.clear();
    settingsSpy = vi.spyOn(tauriApi, 'getSettings').mockResolvedValue({});
  });

  afterEach(() => {
    enrichSpy?.mockRestore();
    settingsSpy.mockRestore();
    window.localStorage.clear();
    cleanup();
  });

  function renderBoard() {
    return render(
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
  }

  function activeTabLabel(container: HTMLElement): string | null {
    return container.querySelector('[role="tab"].active')?.textContent ?? null;
  }

  it('load/persist 单元：缺失→undefined，信封往返，非法/损坏→undefined', () => {
    expect(loadPersistedTrendBoard()).toBeUndefined();
    window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, JSON.stringify({ board: 'monthly' }));
    expect(loadPersistedTrendBoard()).toBe('monthly');
    window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, JSON.stringify({ board: 'top' }));
    expect(loadPersistedTrendBoard()).toBeUndefined();
    window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, JSON.stringify({ board: 'category' }));
    expect(loadPersistedTrendBoard()).toBeUndefined();
    window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, 'rising');
    expect(loadPersistedTrendBoard()).toBeUndefined();
    window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, '"weekly"');
    expect(loadPersistedTrendBoard()).toBe('weekly');
    window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, '"healthy"');
    expect(loadPersistedTrendBoard()).toBe('healthy');
    window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, '"top"');
    expect(loadPersistedTrendBoard()).toBeUndefined();
    window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, '"category"');
    expect(loadPersistedTrendBoard()).toBeUndefined();
    window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, '[]');
    expect(loadPersistedTrendBoard()).toBeUndefined();
    window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, '["weekly"]');
    expect(loadPersistedTrendBoard()).toBeUndefined();
    window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, '{bad');
    expect(loadPersistedTrendBoard()).toBeUndefined();
    persistTrendBoard('monthly');
    expect(window.localStorage.getItem(TREND_BOARD_STORAGE_KEY)).toBe(
      JSON.stringify({ board: 'monthly' }),
    );
  });

  it('resolveTrendBoard 非法输入返回 undefined（不抛错）：top/category/垃圾值', () => {
    expect(resolveTrendBoard('top')).toBeUndefined();
    expect(resolveTrendBoard('category')).toBeUndefined();
    expect(resolveTrendBoard('day')).toBeUndefined();
    expect(resolveTrendBoard('')).toBeUndefined();
    expect(resolveTrendBoard('WEEKLY')).toBeUndefined();
    expect(resolveTrendBoard('{"board":"weekly"}')).toBeUndefined();
    for (const b of ['daily', 'weekly', 'monthly', 'new', 'rising', 'healthy'] as const) {
      expect(resolveTrendBoard(b)).toBe(b);
    }
  });

  it('跨 reload 恢复：切 monthly→重挂仍是 monthly 且首抓 monthly', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('offline'));
    const first = renderBoard();
    await clickTrendsRefresh();
    await screen.findByText('acme/atlas');
    const tabs = first.container.querySelectorAll('[role="tab"]');
    expect(tabs).toHaveLength(6);
    fireEvent.click(tabs[2]);
    expect(window.localStorage.getItem(TREND_BOARD_STORAGE_KEY)).toBe(
      JSON.stringify({ board: 'monthly' }),
    );
    await clickTrendsRefresh();
    await waitFor(() => {
      expect(boardCalls.some((c) => c.board === 'monthly')).toBe(true);
    });
    first.unmount();
    cleanup();
    clearTrendsCache();
    boardCalls.length = 0;
    const second = renderBoard();
    expect(activeTabLabel(second.container)).toBe('月趋势');
    await clickTrendsRefresh();
    await screen.findByText('acme/atlas');
    await waitFor(() => {
      expect(boardCalls.some((c) => c.board === 'monthly')).toBe(true);
    });
    expect(boardCalls.some((c) => c.board === 'weekly')).toBe(false);
  });

  it('信封内非法值归一 weekly：残留 top 直接展周榜', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('offline'));
    window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, JSON.stringify({ board: 'top' }));
    const { container } = renderBoard();
    expect(activeTabLabel(container)).toBe('周趋势');
    await clickTrendsRefresh();
    await screen.findByText('acme/atlas');
    await waitFor(() => {
      expect(boardCalls.some((c) => c.board === 'weekly')).toBe(true);
    });
  });

  it('非法残留 category/垃圾值/损坏载荷一律回落 weekly（不白屏）', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('offline'));
    for (const payload of [
      JSON.stringify({ board: 'category' }),
      JSON.stringify({ board: 'nope' }),
      '"top"',
      '["weekly"]',
      '{bad',
    ]) {
      window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, payload);
      expect(loadPersistedTrendBoard()).toBeUndefined();
      const { container, unmount } = renderBoard();
      expect(activeTabLabel(container)).toBe('周趋势');
      await clickTrendsRefresh();
      await screen.findByText('acme/atlas');
      await waitFor(() => {
        expect(boardCalls.some((c) => c.board === 'weekly')).toBe(true);
      });
      unmount();
      cleanup();
      clearTrendsCache();
      boardCalls.length = 0;
    }
  });

  it('JSON-string 合法值恢复对应榜：weekly 首绘即周榜', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('offline'));
    window.localStorage.setItem(TREND_BOARD_STORAGE_KEY, '"weekly"');
    expect(loadPersistedTrendBoard()).toBe('weekly');
    const { container } = renderBoard();
    expect(activeTabLabel(container)).toBe('周趋势');
    await clickTrendsRefresh();
    await screen.findByText('acme/atlas');
  });
});

describe('TrendsView 榜单刷新按钮（forceRefresh 直抓）', () => {
  (globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

  type EnrichFn = (repos: { owner: string; repo: string }[]) => Promise<(AppSummary | null)[]>;
  let enrichSpy: MockInstance<EnrichFn>;
  let settingsSpy: MockInstance<() => Promise<Record<string, string>>>;

  beforeEach(async () => {
    await i18n.changeLanguage('zh-CN');
    window.localStorage.clear();
    settingsSpy = vi.spyOn(tauriApi, 'getSettings').mockResolvedValue({});
  });

  afterEach(() => {
    enrichSpy?.mockRestore();
    settingsSpy.mockRestore();
    window.localStorage.clear();
    cleanup();
  });

  function renderBoard() {
    return render(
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
  }

  it('点击触发 forceRefresh 直抓：旧榜保留、触发新请求', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('offline'));
    const { container } = renderBoard();
    await clickTrendsRefresh();
    await screen.findByText('acme/atlas');
    const btn = screen.getByTestId('trends-refresh') as HTMLButtonElement;
    expect(btn.disabled).toBe(false);

    const before = boardCalls.length;
    expect(before).toBeGreaterThan(0);

    let release!: (v: TrendBoardResponse) => void;
    trendSpy.mockImplementationOnce(async (board, opts) => {
      boardCalls.push({ board, opts });
      return new Promise<TrendBoardResponse>((resolve) => {
        release = resolve;
      });
    });
    fireEvent.click(btn);
    expect(btn.disabled).toBe(true);
    expect(container.querySelector('.icon-spin')).toBeTruthy();
    expect(screen.getByText('acme/atlas')).toBeTruthy();

    release(trendBoardResponseFixture());
    await waitFor(() => {
      expect((screen.getByTestId('trends-refresh') as HTMLButtonElement).disabled).toBe(false);
    });
    expect(boardCalls.length).toBe(before + 1);
    expect(boardCalls[boardCalls.length - 1]?.opts?.forceRefresh).toBe(true);
    expect(screen.getByText('acme/atlas')).toBeTruthy();
  });

  it('进入趋势榜首次加载中：右侧刷新按钮同步禁用并转圈，落定后停止转圈', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('offline'));
    let release!: (v: TrendBoardResponse) => void;
    trendSpy.mockImplementationOnce(async (board, opts) => {
      boardCalls.push({ board, opts });
      return new Promise<TrendBoardResponse>((resolve) => {
        release = resolve;
      });
    });

    const { container } = renderBoard();
    const btn = screen.getByTestId('trends-refresh') as HTMLButtonElement;
    expect(btn.disabled).toBe(true);
    expect(container.querySelector('.icon-spin')).toBeTruthy();

    await waitFor(() => {
      expect(typeof release).toBe('function');
    });
    expect(btn.disabled).toBe(true);
    expect(container.querySelector('.icon-spin')).toBeTruthy();

    release(trendBoardResponseFixture());
    await screen.findByText('acme/atlas');
    expect(btn.disabled).toBe(false);
    expect(container.querySelector('.icon-spin')).toBeNull();
  });

  it('刷新失败走现有 error lane（不弹框，按钮恢复可用）', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('offline'));
    renderBoard();
    await clickTrendsRefresh();
    await screen.findByText('acme/atlas');
    nextBoardResponse = { repos: [], growth_period: 'month', status: 'error', error_kind: 'unavailable', stale: false };
    fireEvent.click(screen.getByTestId('trends-refresh'));
    await screen.findByText('榜单加载失败');
    expect((screen.getByTestId('trends-refresh') as HTMLButtonElement).disabled).toBe(false);
  });
});

describe('TrendsView L2可信分档：具平台免验，loading后台补验', () => {
  (globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

  type EnrichFn = (repos: { owner: string; repo: string }[]) => Promise<(AppSummary | null)[]>;
  type LiteFn = (id: string) => Promise<{ id: string; platforms: string[]; is_stale: boolean }>;
  let enrichSpy: MockInstance<EnrichFn>;
  let liteSpy: MockInstance<LiteFn>;
  let settingsSpy: MockInstance<() => Promise<Record<string, string>>>;
  let openUrlSpy: MockInstance<(url: string) => Promise<void>>;

  beforeEach(async () => {
    await i18n.changeLanguage('zh-CN');
    window.localStorage.clear();
    clearTrendsCache();
    clearTrendEnrichCache();
    vi.restoreAllMocks();
    vi.spyOn(tauriApi, 'getPlatformsLiteBatch').mockImplementation((ids, force = false) =>
      controlledPlatformBatch(ids, id => tauriApi.getPlatformsLite(id, force)),
    );
    trendSpy = vi.spyOn(tauriApi, 'getTrendBoard').mockImplementation(async (board, opts) => {
      boardCalls.push({ board, opts });
      if (nextBoardResponse instanceof Error) throw nextBoardResponse;
      return nextBoardResponse;
    });
    settingsSpy = vi.spyOn(tauriApi, 'getSettings').mockResolvedValue({});
    openUrlSpy = vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
  });

  afterEach(() => {
    enrichSpy?.mockRestore();
    liteSpy?.mockRestore();
    settingsSpy.mockRestore();
    openUrlSpy.mockRestore();
    cleanup();
    clearTrendsCache();
    clearTrendEnrichCache();
    window.localStorage.clear();
  });

  function renderLiteBoard() {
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

  it('L2全具平台零lite：三仓新鲜具平台直展富卡，后台零补验', async () => {
    putTrendEnrichMemory({
      'acme/atlas': makeEnrichedApp({ id: 'acme/atlas', platforms: ['windows'] }),
      'acme/beacon': makeEnrichedApp({ id: 'acme/beacon', platforms: ['macos'] }),
      'acme/comet': makeEnrichedApp({ id: 'acme/comet', platforms: ['linux'] }),
    });
    vi.mocked(zlogInfo).mockClear();
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (repos) =>
      repos.map((r) => makeEnrichedApp({ id: `${r.owner}/${r.repo}` })),
    );
    liteSpy = vi
      .spyOn(tauriApi, 'getPlatformsLite')
      .mockImplementation(async (id: string) => ({ id, platforms: ['windows'], is_stale: false }));
    const { container } = renderLiteBoard();

    await screen.findByText('acme/atlas enriched desc');
    await waitFor(() => {
      expect(container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(0);
    });
    expect(container.querySelectorAll('.app-card').length).toBeGreaterThanOrEqual(3);
    await new Promise((r) => setTimeout(r, 50));
    expect(enrichSpy).not.toHaveBeenCalled();
    expect(liteSpy).not.toHaveBeenCalled();

    await clickTrendsRefresh();
    await waitFor(() => expect(enrichSpy).toHaveBeenCalledExactlyOnceWith(
      [
        { owner: 'acme', repo: 'atlas' },
        { owner: 'acme', repo: 'beacon' },
        { owner: 'acme', repo: 'comet' },
      ],
      true,
      'weekly',
    ));
    expect(liteSpy).not.toHaveBeenCalled();
  });

  it('含平台未知卡则仅其补验：具平台直展，未知卡免 enrich 只经 lite 落定', async () => {
    putTrendEnrichMemory({
      'acme/atlas': makeEnrichedApp({ id: 'acme/atlas', platforms: ['windows'] }),
      'acme/beacon': makeEnrichedApp({ id: 'acme/beacon', platforms: [] }),
      'acme/comet': makeEnrichedApp({ id: 'acme/comet', platforms: [] }),
    });
    vi.mocked(zlogInfo).mockClear();
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (repos) =>
      repos.map((r) => makeEnrichedApp({ id: `${r.owner}/${r.repo}`, platforms: [] })),
    );
    liteSpy = vi.spyOn(tauriApi, 'getPlatformsLite').mockImplementation(async (id: string) => {
      const k = String(id).trim().toLowerCase();
      if (k === 'acme/beacon') return { id, platforms: ['macos'], is_stale: false };
      return { id, platforms: [], is_stale: false };
    });
    const { container } = renderLiteBoard();

    await screen.findByText('acme/atlas enriched desc');
    await waitFor(() => {
      expect(liteSpy.mock.calls.length).toBeGreaterThan(0);
    });
    await new Promise((r) => setTimeout(r, 50));
    const calledIds = liteSpy.mock.calls.map(([id]) => String(id).trim().toLowerCase());
    expect(calledIds).toHaveLength(2);
    expect(calledIds).toContain('acme/beacon');
    expect(calledIds).toContain('acme/comet');
    expect(calledIds.some((id) => id === 'acme/atlas')).toBe(false);
    expect(enrichSpy).not.toHaveBeenCalled();
    await waitFor(() => {
      expect(container.querySelectorAll('.trend-uncataloged-row')).toHaveLength(0);
    });
    expect(screen.getByText('acme/beacon enriched desc')).toBeTruthy();
  });
});

describe('图标唯一通道：icon-ready → admitIconHit（无窗口总线）', () => {
  (globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

  type EnrichFn = (repos: { owner: string; repo: string }[]) => Promise<(AppSummary | null)[]>;
  let enrichSpy: MockInstance<EnrichFn>;
  let settingsSpy: MockInstance<() => Promise<Record<string, string>>>;
  let openUrlSpy: MockInstance<(url: string) => Promise<void>>;
  let fetchIconSpy: MockInstance<(appId: string | undefined, remoteUrl: string) => Promise<string>>;

  beforeEach(async () => {
    await i18n.changeLanguage('zh-CN');
    window.localStorage.clear();
    clearTrendsCache();
    clearTrendEnrichCache();
    vi.restoreAllMocks();
    vi.spyOn(tauriApi, 'getPlatformsLiteBatch').mockImplementation((ids, force = false) =>
      controlledPlatformBatch(ids, id => tauriApi.getPlatformsLite(id, force)),
    );
    trendSpy = vi.spyOn(tauriApi, 'getTrendBoard').mockImplementation(async (board, opts) => {
      boardCalls.push({ board, opts });
      if (nextBoardResponse instanceof Error) throw nextBoardResponse;
      return nextBoardResponse;
    });
    settingsSpy = vi.spyOn(tauriApi, 'getSettings').mockResolvedValue({});
    openUrlSpy = vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
    fetchIconSpy = vi
      .spyOn(tauriApi, 'getOrFetchIcon')
      .mockImplementation(async () => 'data:image/png;base64,AAA');
  });

  afterEach(() => {
    enrichSpy?.mockRestore();
    settingsSpy.mockRestore();
    openUrlSpy.mockRestore();
    fetchIconSpy.mockRestore();
    cleanup();
    clearTrendsCache();
    clearTrendEnrichCache();
    window.localStorage.clear();
  });

  it('dispatch icon-changed 对行内图标零效果（图标唯一经 icon-ready 通道）', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (repos) =>
      repos.map((r) =>
        makeEnrichedApp({
          id: `${r.owner}/${r.repo}`,
          icon: 'https://example.com/icons/atlas.png',
          platforms: ['windows'],
        }),
      ),
    );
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
    await clickTrendsRefresh();
    const descEl = await screen.findByText('acme/atlas enriched desc');
    const card = descEl.closest('.app-card') as HTMLElement;
    expect(card).toBeTruthy();
    await waitFor(() => {
      expect(card.querySelector('img.app-icon-image')).toBeTruthy();
    });

    window.dispatchEvent(
      new CustomEvent('yezi:icon-changed', { detail: { appId: 'acme/atlas', icon: '' } }),
    );

    await new Promise((r) => setTimeout(r, 50));
    expect(card.querySelector('img.app-icon-image')).toBeTruthy();
    expect(card.querySelector('.app-icon-fallback-badge')).toBeNull();
    expect(card.querySelector('img[src=""]')).toBeNull();
    expect(container.querySelector('img[src=""]')).toBeNull();
  });

  it('L5 清零语义收口 board 纯函数（与 admitIconHit 空守卫同口径，不复活旧图）', async () => {
    const prev: Record<string, AppSummary> = {
      'acme/atlas': makeEnrichedApp({
        id: 'acme/atlas',
        icon: 'https://example.com/icons/atlas.png',
        platforms: ['windows'],
      }),
    };
    const next = patchIconMirror(prev, 'acme/atlas', '');
    expect(next['acme/atlas'].icon).toBe('');
  });

  it('精选 apps 为空时仍正常渲染有效未收录趋势行而非隐藏为空态', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (repos) =>
      repos.map((r) =>
        makeEnrichedApp({
          id: `${r.owner}/${r.repo}`,
          platforms: [],
        }),
      ),
    );
    const { container } = render(
      <TrendsView
        apps={[]}
        allApps={[]}
        selectedPlatforms={new Set(['other'])}
        platformResolvedOtherIds={new Set(['acme/atlas'])}
        favoriteIds={new Set<string>()}
        installedIds={new Set<string>()}
        installingIds={new Set<string>()}
        onOpenDetail={() => {}}
        onQuickInstall={() => {}}
        onToggleFavorite={() => {}}
        onResetPlatformFilter={() => {}}
      />,
    );
    await clickTrendsRefresh();
    await screen.findByText('acme/atlas enriched desc');
    expect(container.querySelector('.trends-empty')).toBeNull();
    expect(container.querySelector('.page-title .count-badge')?.textContent).toBe('3');
  });
});
