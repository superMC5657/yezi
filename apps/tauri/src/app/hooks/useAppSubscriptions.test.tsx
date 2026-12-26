/** 测试 `useAppSubscriptions` 的初始快照加载、事件订阅及卸载解绑。 */
import { StrictMode } from 'react';
import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type {
  AppSummary,
  OAuthUser,
} from '../../types';
import { DEFAULT_SETTINGS } from '../../services/api';
import type { StartupSnapshot } from '../../services/api/settings';

// 订阅事件发射器：on 注册 / emit 触发 / size 观测解绑 / clear 跨测试复位。
const subs = vi.hoisted(() => {
  type Listener = (payload: unknown) => void;
  function makeEmitter() {
    const listeners = new Set<Listener>();
    const on = vi.fn((cb: Listener): Promise<() => void> => {
      listeners.add(cb);
      return Promise.resolve(() => {
        listeners.delete(cb);
      });
    });
    return {
      on,
      emit: (payload: unknown): void => {
        for (const cb of [...listeners]) cb(payload);
      },
      size: (): number => listeners.size,
      clear: (): void => listeners.clear(),
    };
  }
  const emitters = {
    catalogSynced: makeEmitter(),
    searchIconUpgraded: makeEmitter(),
    watchUpdated: makeEmitter(),
    updateItemFound: makeEmitter(),
    updateCheckProgress: makeEmitter(),
    updateCheckFinished: makeEmitter(),
    oauthExpired: makeEmitter(),
    resync: makeEmitter(),
  };
  const clearAll = (): void => {
    for (const e of Object.values(emitters)) e.clear();
  };
  return { ...emitters, clearAll };
});

const mocks = vi.hoisted(() => ({
  searchApps: vi.fn(),
  searchAppsOnline: vi.fn(),
  saveSearchListCache: vi.fn(),
  getInstalledApps: vi.fn(),
  getFavorites: vi.fn(),
  getUpdateRules: vi.fn(),
  getCachedUpdates: vi.fn(),
  getRecentlyViewedApps: vi.fn(),
  getRuntimeConfig: vi.fn(),
  getSettings: vi.fn(),
  checkForUpdates: vi.fn(),
  getWatchedApps: vi.fn(),
  getOAuthUser: vi.fn(),
  getFavoriteEntries: vi.fn(),
  syncCatalog: vi.fn(),
  consumeStartupCatalogSynced: vi.fn(),
  getStartupCatalogSyncToken: vi.fn(),
  acknowledgeStartupCatalogSync: vi.fn(),
}));

vi.mock('../../services/api', async () => {
  const actual = await vi.importActual<typeof import('../../services/api')>('../../services/api');
  return {
    ...actual,
    tauriApi: new Proxy(actual.tauriApi, {
      get: (target, prop) => {
        const table: Record<string, unknown> = {
          searchApps: mocks.searchApps,
          searchAppsOnline: mocks.searchAppsOnline,
          saveSearchListCache: mocks.saveSearchListCache,
          getInstalledApps: mocks.getInstalledApps,
          getFavorites: mocks.getFavorites,
          getUpdateRules: mocks.getUpdateRules,
          getCachedUpdates: mocks.getCachedUpdates,
          getRecentlyViewedApps: mocks.getRecentlyViewedApps,
          getRuntimeConfig: mocks.getRuntimeConfig,
          getSettings: mocks.getSettings,
          checkForUpdates: mocks.checkForUpdates,
          getWatchedApps: mocks.getWatchedApps,
          getOAuthUser: mocks.getOAuthUser,
          syncCatalog: mocks.syncCatalog,
          consumeStartupCatalogSynced: mocks.consumeStartupCatalogSynced,
          getStartupCatalogSyncToken: mocks.getStartupCatalogSyncToken,
          acknowledgeStartupCatalogSync: mocks.acknowledgeStartupCatalogSync,
          onCatalogSynced: subs.catalogSynced.on,
          onIconReady: subs.searchIconUpgraded.on,
          onWatchUpdated: subs.watchUpdated.on,
          onUpdateItemFound: subs.updateItemFound.on,
          onUpdateCheckProgress: subs.updateCheckProgress.on,
          onUpdateCheckFinished: subs.updateCheckFinished.on,
          onOAuthExpired: subs.oauthExpired.on,
          onResyncSnapshot: subs.resync.on,
        };
        if (prop in table) return table[prop as string];
        return (target as Record<string | symbol, unknown>)[prop];
      },
    }),
  };
});

import { useAppSubscriptions } from './useAppSubscriptions';
import { useSearchState } from './useSearchState';
import { useDetailCacheSync } from './useDetailCacheSync';
import { useCatalogLists } from './useCatalogLists';
import { getRecentViewDisplayLimit, resetRuntimeConfigOverrideForTest } from '../../config/projectConfig';

// emitters 须在 vi.mock 工厂可见（hoist 顺序），统一收进 vi.hoisted。
const catalogSynced = subs.catalogSynced;
const searchIconUpgraded = subs.searchIconUpgraded;
const watchUpdated = subs.watchUpdated;
const updateItemFound = subs.updateItemFound;
const updateCheckProgress = subs.updateCheckProgress;
const updateCheckFinished = subs.updateCheckFinished;
const oauthExpired = subs.oauthExpired;

function makeRow(id: string, over: Partial<AppSummary> = {}): AppSummary {
  const [owner, repo] = id.split('/');
  return {
    id,
    name: repo ?? id,
    owner: owner ?? id,
    repo: repo ?? id,
    icon: '',
    icon_bg: 'linear-gradient(135deg, #475569, #334155)',
    description: `${id} desc`,
    stars: 1,
    forks: 1,
    license: 'MIT',
    latest_version: '1.0.0',
    category: 'dev',
    category_name: '开发工具',
    is_verified: false,
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: ['windows'],
    ...over,
  };
}

const unmounts: Array<() => void> = [];

import { getBufferedIcon } from '../../services/iconStore';
import {
  clearSearchListCache,
  readSearchListCacheEntry,
  writeSearchListCache,
} from '../../services/search/searchListCache';
import {
  clearRepoEnrichCache,
  readSharedRepoEnrich,
  upsertRepoCardFromDetail,
} from '../../services/repoEnrichCache';
import {
  getQueryMemory,
  rememberQuery,
  resetStarredMemory,
  selfQueryKey,
  STARRED_CACHE_NAMESPACE,
} from '../../services/starred/starredMemory';

function renderSubs(
  overrides: {
    activeQuery?: string;
    appsRef?: { current: AppSummary[] };
    fullCatalogAppsRef?: { current: AppSummary[] };
    localApps?: readonly AppSummary[];
    currentView?: 'home' | 'installed';
    startupSnapshot?: Promise<StartupSnapshot>;
    captureSettingsSnapshot?: () => (settings: Record<string, string>) => void;
    favoriteWrites?: { current: Map<string, number> };
  } = {},
  options: { strict?: boolean } = {},
) {
  const spies = {
    setApps: vi.fn(),
    setFullCatalogApps: vi.fn(),
    setOnlineApps: vi.fn(),
    setRecentlyViewedApps: vi.fn(),
    setUncatalogedExtraApps: vi.fn(),
    setInstalledApps: vi.fn(),
    setFavoriteIds: vi.fn(),
    setOAuthUser: vi.fn(),
    applyPersistedSettings: vi.fn(),
    showToast: vi.fn(),
  };
  const appsRef = overrides.appsRef ?? { current: [] as AppSummary[] };
  const fullCatalogAppsRef = overrides.fullCatalogAppsRef ?? { current: [] as AppSummary[] };
  const onlineAppsRef = { current: [] as AppSummary[] };
  const recentsRef = { current: [] as AppSummary[] };
  const uncatalogedExtraAppsRef = { current: [] as AppSummary[] };
  const currentSearchIdRef = { current: '' };
  const localResultSeqRef = { current: 0 };
  const findById = (idLower: string) => {
    const lk = idLower.trim().toLowerCase();
    return (
      appsRef.current.find((a) => a.id.toLowerCase() === lk) ??
      onlineAppsRef.current.find((a) => a.id.toLowerCase() === lk) ??
      recentsRef.current.find((a) => a.id.toLowerCase() === lk) ??
      uncatalogedExtraAppsRef.current.find((a) => a.id.toLowerCase() === lk)
    );
  };
  const deps = {
    catalogLists: {
      appsRef,
      fullCatalogAppsRef,
      setApps: spies.setApps,
      setFullCatalogApps: spies.setFullCatalogApps,
      setRecentlyViewedApps: spies.setRecentlyViewedApps,
      recentReads: { started: 0, applied: 0 },
      findById,
    },
    searchContext: { currentSearchIdRef, localResultSeqRef, activeQuery: overrides.activeQuery },
    currentView: overrides.currentView ?? ('home' as const),
    localApps: overrides.localApps,
    library: {
      setInstalledApps: spies.setInstalledApps,
      setFavoriteIds: spies.setFavoriteIds,
      setOAuthUser: spies.setOAuthUser,
      captureSettingsSnapshot: overrides.captureSettingsSnapshot ?? (() => spies.applyPersistedSettings),
      startupSnapshot: overrides.startupSnapshot,
      favoriteWrites: overrides.favoriteWrites,
    },
    notify: {
      showToast: spies.showToast,
      t: ((key: string, opts?: Record<string, unknown>) =>
        `${key}${opts ? ` ${JSON.stringify(opts)}` : ''}`) as never,
    },
  };
  const rendered = renderHook(
    () => useAppSubscriptions(deps as Parameters<typeof useAppSubscriptions>[0]),
    options.strict ? { wrapper: StrictMode } : undefined,
  );
  unmounts.push(rendered.unmount);
  return {
    rendered,
    deps: spies as Record<string, ReturnType<typeof vi.fn>>,
    currentSearchIdRef,
    localResultSeqRef,
  };
}

function applySetter<T>(setter: { mock: { calls: unknown[][] } }, prev: T): T {
  const arg = setter.mock.calls[setter.mock.calls.length - 1][0];
  return typeof arg === 'function' ? (arg as (p: T) => T)(prev) : (arg as T);
}

async function flush(): Promise<void> {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  });
}

function renderRecentViews() {
  const rendered = renderHook(() => {
    const catalogLists = useCatalogLists();
    const { loadRecentViews } = useDetailCacheSync({
      catalogLists, selectedApp: null, setSelectedApp: vi.fn(), setPlatformResolvedOtherIds: vi.fn(),
    });
    useAppSubscriptions({
      catalogLists,
      searchContext: { currentSearchIdRef: { current: '' }, localResultSeqRef: { current: 0 } },
      library: { setFavoriteIds: vi.fn(), setOAuthUser: vi.fn(), captureSettingsSnapshot: () => vi.fn() },
      notify: { showToast: vi.fn(), t: vi.fn() as never },
    });
    return { loadRecentViews, rows: catalogLists.recentlyViewedApps, limit: getRecentViewDisplayLimit() };
  });
  unmounts.push(rendered.unmount);
  return rendered.result;
}

afterEach(() => {
  while (unmounts.length) {
    try {
      unmounts.pop()!();
    } catch {
      // 已卸载实例重复 unmount 忽略
    }
  }
});

beforeEach(() => {
  vi.clearAllMocks();
  subs.clearAll();
  catalogSynced.on.mockClear();
  searchIconUpgraded.on.mockClear();
  watchUpdated.on.mockClear();
  updateItemFound.on.mockClear();
  updateCheckProgress.on.mockClear();
  updateCheckFinished.on.mockClear();
  oauthExpired.on.mockClear();

  mocks.searchApps.mockResolvedValue([]);
  mocks.getInstalledApps.mockResolvedValue([]);
  mocks.getFavorites.mockResolvedValue([]);
  mocks.getUpdateRules.mockResolvedValue([]);
  mocks.getCachedUpdates.mockResolvedValue([]);
  mocks.getRecentlyViewedApps.mockResolvedValue([]);
  mocks.getRuntimeConfig.mockResolvedValue({});
  resetRuntimeConfigOverrideForTest();
  mocks.getWatchedApps.mockResolvedValue([]);
  mocks.getFavoriteEntries.mockResolvedValue([]);
  mocks.getSettings.mockResolvedValue({ ...DEFAULT_SETTINGS, update_frequency: 'manual' });
  mocks.getOAuthUser.mockResolvedValue(null);
  mocks.checkForUpdates.mockResolvedValue({ items: [], unconfirmed: 0, rate_limited: false });
  mocks.syncCatalog.mockResolvedValue({ updated: false, count: 0, message: '' });
  mocks.consumeStartupCatalogSynced.mockResolvedValue(false);
  mocks.getStartupCatalogSyncToken.mockResolvedValue(null);
  mocks.acknowledgeStartupCatalogSync.mockResolvedValue(true);
});

describe('useAppSubscriptions：初始加载扇出', () => {
  it('目录/已装/收藏/最近浏览/设置 全部落位，且不从前端重复调 syncCatalog', async () => {
    const catalog = [makeRow('acme/atlas')];
    mocks.searchApps.mockResolvedValue(catalog);
    mocks.getInstalledApps.mockResolvedValue([]);
    mocks.getFavorites.mockResolvedValue(['acme/atlas']);
    const localApps = [makeRow('acme/atlas', { source: 'local', status: 'collected' })];
    mocks.getRecentlyViewedApps.mockResolvedValue([makeRow('acme/atlas', { source: undefined, status: undefined })]);

    const { deps } = renderSubs({ localApps });
    await flush();

    expect(deps.setApps).toHaveBeenCalledWith(catalog);
    expect(deps.setFavoriteIds).toHaveBeenCalledWith(new Set(['acme/atlas']));
    // 最近浏览黄标叠加：目录命中 + localApps 标记。
    const recents = applySetter<AppSummary[]>(deps.setRecentlyViewedApps, []);
    expect(recents[0].is_cataloged).toBe(true);
    expect(recents[0].source).toBe('local');
    expect(mocks.syncCatalog).not.toHaveBeenCalled();
    expect(deps.applyPersistedSettings).toHaveBeenCalled();
  });

  it('最近浏览在运行期配置就绪后才落位，首次渲染即用配置的展示数量', async () => {
    let resolveConfig!: (cfg: { recent_view_display_limit: number }) => void;
    mocks.getRuntimeConfig.mockReturnValue(new Promise((resolve) => { resolveConfig = resolve; }));
    mocks.getRecentlyViewedApps.mockResolvedValue([makeRow('acme/atlas')]);

    const { deps } = renderSubs();
    await flush();
    // 本地标记重标会先以空列表调用一次 setter，此时不应有任何浏览行。
    expect(applySetter<AppSummary[]>(deps.setRecentlyViewedApps, [])).toEqual([]);

    let limitWhenPlaced: number | undefined;
    deps.setRecentlyViewedApps.mockImplementation(() => {
      limitWhenPlaced = getRecentViewDisplayLimit();
    });
    resolveConfig({ recent_view_display_limit: 12 });
    await flush();
    const recents = applySetter<AppSummary[]>(deps.setRecentlyViewedApps, []);
    expect(recents.map((r) => r.id)).toEqual(['acme/atlas']);
    expect(limitWhenPlaced).toBe(12);
  });

  it('运行期配置读取失败时最近浏览照常落位', async () => {
    mocks.getRuntimeConfig.mockRejectedValue(new Error('ipc down'));
    mocks.getRecentlyViewedApps.mockResolvedValue([makeRow('acme/atlas')]);

    const { deps } = renderSubs();
    await flush();
    const recents = applySetter<AppSummary[]>(deps.setRecentlyViewedApps, []);
    expect(recents.map((r) => r.id)).toEqual(['acme/atlas']);
  });

  it('配置晚到时保留详情刷新后的全部记录，展示数量交给平台筛选后的精选页', async () => {
    let resolveConfig!: (cfg: { recent_view_display_limit: number }) => void;
    mocks.getRuntimeConfig.mockReturnValueOnce(new Promise((resolve) => { resolveConfig = resolve; }));
    const old = makeRow('acme/old');
    mocks.getRecentlyViewedApps.mockResolvedValueOnce([old]).mockResolvedValueOnce([makeRow('acme/new'), old]);
    const result = renderRecentViews();
    await flush();
    await act(() => result.current.loadRecentViews());
    expect(result.current.rows.map(row => row.id)).toEqual(['acme/new', 'acme/old']);
    resolveConfig({ recent_view_display_limit: 1 });
    await flush();
    expect(result.current.limit).toBe(1);
    expect(result.current.rows.map(row => row.id)).toEqual(['acme/new', 'acme/old']);
  });

  it('启动读取和详情刷新逆序返回时，空列表也是有效的最新结果', async () => {
    let resolveStartup!: (rows: AppSummary[]) => void;
    let resolveDetail!: (rows: AppSummary[]) => void;
    mocks.getRecentlyViewedApps
      .mockReturnValueOnce(new Promise((resolve) => { resolveStartup = resolve; }))
      .mockReturnValueOnce(new Promise((resolve) => { resolveDetail = resolve; }))
      .mockResolvedValueOnce([]);
    const result = renderRecentViews();
    await flush();
    const earlier = result.current.loadRecentViews();
    await act(() => result.current.loadRecentViews());
    resolveDetail([makeRow('acme/earlier')]);
    await act(() => earlier);
    resolveStartup([makeRow('acme/old')]);
    await flush();
    expect(result.current.rows).toEqual([]);
  });

  it('详情刷新失败时仍能使用尚未返回的启动记录', async () => {
    let resolveStartup!: (rows: AppSummary[]) => void;
    mocks.getRecentlyViewedApps
      .mockReturnValueOnce(new Promise((resolve) => { resolveStartup = resolve; }))
      .mockRejectedValueOnce(new Error('offline'));
    const result = renderRecentViews();
    await act(() => result.current.loadRecentViews());
    resolveStartup([makeRow('acme/old')]);
    await flush();
    expect(result.current.rows.map(row => row.id)).toEqual(['acme/old']);
  });

  it('资产区门禁：startup 频率也不自动检查', async () => {
    // 资产区网络仅经检查更新按钮手动触发。
    mocks.getSettings.mockResolvedValue({ ...DEFAULT_SETTINGS, update_frequency: 'startup' });
    mocks.checkForUpdates.mockResolvedValue({ items: [], unconfirmed: 0, rate_limited: false });
    renderSubs();
    await flush();
    expect(mocks.checkForUpdates).not.toHaveBeenCalled();
  });

  it('订阅后端 yezi://catalog-synced：StrictMode 双挂载只保留 1 个有效监听且收到事件后刷新目录', async () => {
    const seededRows = [makeRow('acme/seed')];
    const remoteRows = [makeRow('acme/remote-new')];
    mocks.searchApps
      .mockResolvedValueOnce(seededRows)
      .mockResolvedValueOnce(seededRows)
      .mockResolvedValue(remoteRows);

    const syncedEvents: string[] = [];
    const onSynced = () => syncedEvents.push('catalog');
    const onCustom = () => syncedEvents.push('custom');
    window.addEventListener('yezi:catalog-synced', onSynced);
    window.addEventListener('yezi:custom-apps-changed', onCustom);
    try {
      const { deps } = renderSubs({}, { strict: true });
      await flush();

      expect(mocks.syncCatalog).not.toHaveBeenCalled();
      expect(catalogSynced.size()).toBe(1);
      expect(deps.setApps).toHaveBeenLastCalledWith(seededRows);

      await act(async () => {
        catalogSynced.emit(undefined);
        await flush();
      });

      expect(syncedEvents).toEqual(['catalog', 'custom']);
      expect(deps.setApps).toHaveBeenLastCalledWith(remoteRows);
      expect(deps.showToast).not.toHaveBeenCalled();
    } finally {
      window.removeEventListener('yezi:catalog-synced', onSynced);
      window.removeEventListener('yezi:custom-apps-changed', onCustom);
    }
  });

  it('监听就绪前后端已落库广播：StrictMode 只由活动挂载消费一次标记并补齐刷新，不与实时事件双刷', async () => {
    const seededRows = [makeRow('acme/seed')];
    const remoteRows = [makeRow('acme/remote-new')];
    mocks.searchApps
      .mockResolvedValueOnce(seededRows)
      .mockResolvedValueOnce(seededRows)
      .mockResolvedValue(remoteRows);
    mocks.consumeStartupCatalogSynced.mockResolvedValueOnce(true);

    const syncedEvents: string[] = [];
    const onSynced = () => syncedEvents.push('catalog');
    const onCustom = () => syncedEvents.push('custom');
    window.addEventListener('yezi:catalog-synced', onSynced);
    window.addEventListener('yezi:custom-apps-changed', onCustom);
    try {
      const { deps } = renderSubs({}, { strict: true });
      await flush();

      // StrictMode 卸载的首个挂载不消费标记，仅活动挂载消费一次。
      expect(mocks.consumeStartupCatalogSynced).toHaveBeenCalledTimes(1);
      expect(syncedEvents).toEqual(['catalog', 'custom']);
      expect(deps.setApps).toHaveBeenLastCalledWith(remoteRows);
    } finally {
      window.removeEventListener('yezi:catalog-synced', onSynced);
      window.removeEventListener('yezi:custom-apps-changed', onCustom);
    }
  });

  it('实时事件先于 consumeStartupCatalogSynced 返回时只刷新一次（不双刷）', async () => {
    const seededRows = [makeRow('acme/seed')];
    const remoteRows = [makeRow('acme/remote-new')];
    mocks.searchApps.mockResolvedValueOnce(seededRows).mockResolvedValue(remoteRows);
    let resolveConsume!: (v: boolean) => void;
    mocks.consumeStartupCatalogSynced.mockImplementationOnce(
      () =>
        new Promise<boolean>((resolve) => {
          resolveConsume = resolve;
        }),
    );

    const syncedEvents: string[] = [];
    const onSynced = () => syncedEvents.push('catalog');
    const onCustom = () => syncedEvents.push('custom');
    window.addEventListener('yezi:catalog-synced', onSynced);
    window.addEventListener('yezi:custom-apps-changed', onCustom);
    try {
      renderSubs();
      await flush();

      await act(async () => {
        catalogSynced.emit(undefined);
        resolveConsume(true);
        await flush();
      });

      expect(syncedEvents).toEqual(['catalog', 'custom']);
    } finally {
      window.removeEventListener('yezi:catalog-synced', onSynced);
      window.removeEventListener('yezi:custom-apps-changed', onCustom);
    }
  });
});

describe('useAppSubscriptions：目录同步与图标升级', () => {
  it('yezi:catalog-synced：重拉目录 + localApps 黄标重标最近浏览', async () => {
    const localApps = [makeRow('acme/atlas', { source: 'local', status: 'collected' })];
    mocks.getRecentlyViewedApps.mockResolvedValue([makeRow('acme/atlas')]);
    const { deps } = renderSubs({ localApps });
    await flush();
    deps.setRecentlyViewedApps.mockClear();

    mocks.searchApps.mockResolvedValue([makeRow('acme/atlas')]);
    await act(async () => {
      window.dispatchEvent(new Event('yezi:catalog-synced'));
      await flush();
    });

    expect(deps.setApps).toHaveBeenCalledWith([expect.objectContaining({ id: 'acme/atlas' })]);
    const restamped = applySetter<AppSummary[]>(deps.setRecentlyViewedApps, [makeRow('acme/atlas')]);
    expect(restamped[0].is_cataloged).toBe(true);
    expect(restamped[0].source).toBe('local');
  });

  it('yezi:catalog-synced：localApps 因转正归档清空([])时也应校准最近浏览为 remote 蓝标', async () => {
    const emptyLocal: AppSummary[] = [];
    mocks.getRecentlyViewedApps.mockResolvedValue([
      makeRow('acme/graduated', { source: 'local', status: 'collected', is_cataloged: true }),
    ]);
    const { deps } = renderSubs({ localApps: emptyLocal });
    await flush();
    deps.setRecentlyViewedApps.mockClear();

    mocks.searchApps.mockResolvedValue([makeRow('acme/graduated')]);
    await act(async () => {
      window.dispatchEvent(new Event('yezi:catalog-synced'));
      await flush();
    });

    const restamped = applySetter<AppSummary[]>(deps.setRecentlyViewedApps, [
      makeRow('acme/graduated', { source: 'local', status: 'collected', is_cataloged: true }),
    ]);
    expect(restamped[0].is_cataloged).toBe(true);
    expect(restamped[0].source).toBe('remote');
    expect(restamped[0].status).toBeUndefined();
  });

  it.each([false, true])('最近浏览已认证源消失后保留记录、清除蓝标（额外源仍收录: %s）', async (stillCataloged) => {
    const viewed = makeRow('acme/tool', { is_verified: true, is_cataloged: true, stars: 42 });
    const local = makeRow('acme/local', { source: 'local', status: 'collected', is_cataloged: true });
    const { deps } = renderSubs({ localApps: [local] });
    await flush();

    mocks.searchApps.mockResolvedValueOnce(stillCataloged ? [makeRow(viewed.id)] : []);
    await act(async () => {
      window.dispatchEvent(new Event('yezi:catalog-synced'));
      await flush();
    });
    const restamped = applySetter<AppSummary[]>(deps.setRecentlyViewedApps, [viewed, local]);
    expect(restamped).toEqual([{ ...viewed, is_verified: false, is_cataloged: stillCataloged }, local]);
    expect(restamped[1]).toBe(local);
  });

  it('同步重放已有本地搜索，迟到的旧结果不复活已移除源的应用', async () => {
    let late!: (rows: AppSummary[]) => void;
    const stale = [makeRow('acme/old')];
    mocks.searchApps.mockResolvedValueOnce(stale)
      .mockResolvedValueOnce(stale)
      .mockImplementationOnce(() => new Promise<AppSummary[]>((resolve) => { late = resolve; }))
      .mockResolvedValue([]);
    const { deps, localResultSeqRef } = renderSubs({ activeQuery: 'acme' });
    expect(localResultSeqRef.current).toBe(0);
    await flush();
    expect(deps.setApps).not.toHaveBeenCalled();
    await act(async () => {
      window.dispatchEvent(new Event('yezi:catalog-synced'));
      await flush();
      window.dispatchEvent(new Event('yezi:catalog-synced'));
      await flush();
      late(stale);
      await flush();
    });
    expect(mocks.searchApps).toHaveBeenLastCalledWith('acme');
    expect(localResultSeqRef.current).toBe(2);
    expect(deps.setApps).toHaveBeenCalledExactlyOnceWith([]);
    expect(deps.setFullCatalogApps).toHaveBeenLastCalledWith([]);
  });

  it('目录刷新读失败隐藏旧行并提示，下一次同步可正常重试', async () => {
    const stale = [makeRow('acme/removed')];
    const fresh = [makeRow('acme/new')];
    mocks.searchApps.mockResolvedValueOnce(stale)
      .mockRejectedValueOnce(new Error('catalog query failed'))
      .mockResolvedValueOnce(fresh)
      .mockResolvedValueOnce(fresh);
    const { deps } = renderSubs({ activeQuery: 'acme' });
    await flush();
    expect(deps.setFullCatalogApps).toHaveBeenLastCalledWith(stale);

    await act(async () => {
      window.dispatchEvent(new Event('yezi:catalog-synced'));
      await flush();
    });
    expect(deps.setFullCatalogApps).toHaveBeenLastCalledWith([]);
    expect(deps.setApps).toHaveBeenLastCalledWith([]);
    expect(deps.showToast).toHaveBeenCalledWith('settings.catalog_refresh_failed', 'error');

    await act(async () => {
      window.dispatchEvent(new Event('yezi:catalog-synced'));
      await flush();
    });
    expect(deps.setFullCatalogApps).toHaveBeenLastCalledWith(fresh);
    expect(deps.setApps).toHaveBeenLastCalledWith(fresh);
    expect(deps.showToast).toHaveBeenCalledTimes(1);
  });

  it('初始 searchApps 晚于 yezi:catalog-synced 返回时不得覆盖同步后新目录', async () => {
    let resolveInitial!: (rows: AppSummary[]) => void;
    const initialPromise = new Promise<AppSummary[]>((r) => {
      resolveInitial = r;
    });
    const staleRows = [makeRow('acme/old')];
    const freshRows = [makeRow('acme/fresh')];
    mocks.searchApps.mockReturnValueOnce(initialPromise).mockResolvedValueOnce(freshRows);

    const { deps } = renderSubs();
    await act(async () => {
      window.dispatchEvent(new Event('yezi:catalog-synced'));
      await flush();
    });
    expect(deps.setApps).toHaveBeenLastCalledWith(freshRows);

    deps.setApps.mockClear();
    await act(async () => {
      resolveInitial(staleRows);
      await flush();
    });
    expect(deps.setApps).not.toHaveBeenCalled();
  });

  it('onIconReady adopts the search echo and updates only the icon store', async () => {
    const rows = [makeRow('acme/atlas', { icon: '' })];
    const { deps, currentSearchIdRef } = renderSubs({ appsRef: { current: rows } });
    await flush();
    expect(searchIconUpgraded.on).toHaveBeenCalled();

    const searchIdRef = currentSearchIdRef;
    searchIdRef.current = '';
    deps.setApps.mockClear();
    deps.setFullCatalogApps.mockClear();
    deps.setRecentlyViewedApps.mockClear();
    await act(async () => {
      searchIconUpgraded.emit({
        id: 'acme/atlas',
        icon: 'https://cdn.example.com/i.png',
        level: 2,
        via: 'cycle',
        context: { kind: 'search', search_id: 'sid-77' },
      });
      await flush();
    });

    // 回声窗：窗内（期望空）首个搜索回声立期望。
    expect(searchIdRef.current).toBe('sid-77');
    expect(getBufferedIcon('acme/atlas')).toBe('https://cdn.example.com/i.png');
    expect(rows[0].icon).toBe('');
    for (const setter of [deps.setApps, deps.setFullCatalogApps, deps.setOnlineApps, deps.setRecentlyViewedApps, deps.setUncatalogedExtraApps]) {
      expect(setter).not.toHaveBeenCalled();
    }
  });
});

describe('useAppSubscriptions：OAuth / 导入刷新', () => {
  it('StrictMode startup shares the in-flight identity read across its two effect setups', async () => {
    const user = { login: 'current', has_list_scope: true, is_expired: false };
    mocks.getOAuthUser.mockResolvedValue(user);
    const { deps } = renderSubs({}, { strict: true });
    await flush();
    expect(mocks.getOAuthUser).toHaveBeenCalledTimes(1);
    expect(deps.setOAuthUser.mock.calls).toEqual([[user]]);
  });

  it('OAuth：过期 → warning toast + oauth-changed 派发 + 登录态重载', async () => {
    const user: OAuthUser = { login: 'acme', has_list_scope: true, is_expired: false };
    mocks.getOAuthUser.mockResolvedValue(user);
    const { deps } = renderSubs();
    await flush();
    expect(deps.setOAuthUser).toHaveBeenCalledWith(user);

    const oauthEvents: Event[] = [];
    const onEvt = (e: Event): void => {
      oauthEvents.push(e);
    };
    window.addEventListener('yezi:oauth-changed', onEvt);

    try {
      await act(async () => {
        oauthExpired.emit(null);
        await flush();
      });
      expect(deps.showToast).toHaveBeenCalledWith(expect.any(String), 'warning');
      expect(oauthEvents.length).toBeGreaterThanOrEqual(1);
      expect(mocks.getOAuthUser).toHaveBeenCalledTimes(2);
    } finally {
      window.removeEventListener('yezi:oauth-changed', onEvt);
    }
  });

  it('recovery distinguishes missing and empty fields, rejects late generations and startup reads', async () => {
    let finish!: (user: OAuthUser | null) => void;
    mocks.getOAuthUser.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    const { deps } = renderSubs();
    const user = { login: 'new', has_list_scope: true, is_expired: false };
    const updates = vi.fn();
    window.addEventListener('yezi:replace-updates', updates);
    try {
      act(() => {
        subs.resync.emit({ generation: 1, oauth_user: user });
        subs.resync.emit({ generation: 2, cached_updates: [] });
        subs.resync.emit({ generation: 1, oauth_user: null });
        oauthExpired.emit(true);
      });
      finish(null);
      await flush();
      expect(deps.setOAuthUser.mock.calls).toEqual([[user]]);
      expect(updates).toHaveBeenCalledTimes(1);
      expect((updates.mock.calls[0][0] as CustomEvent).detail.rows).toEqual([]);
      act(() => subs.resync.emit({ generation: 3, oauth_user: null }));
      expect(deps.setOAuthUser).toHaveBeenLastCalledWith(null);
    } finally {
      window.removeEventListener('yezi:replace-updates', updates);
    }
  });

  it.each(['bob', null])('recovery switching from Alice to %s rejects late online results without reloading identity', async (login) => {
    resetStarredMemory();
    clearSearchListCache();
    clearRepoEnrichCache();
    const alice = { login: 'Alice', has_list_scope: true, is_expired: false };
    mocks.getOAuthUser.mockResolvedValue(alice);
    let finish!: (response: unknown) => void;
    mocks.searchAppsOnline.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const notify = { showToast: vi.fn(), t: vi.fn() as never };
    const rendered = renderHook(() => {
      const catalogLists = useCatalogLists();
      const search = useSearchState({
        currentView: 'home', navigate: vi.fn(), catalogLists, lazyBackfillPlatforms: vi.fn(), ...notify,
      });
      useAppSubscriptions({
        catalogLists,
        searchContext: search,
        library: { setFavoriteIds: vi.fn(), setOAuthUser: vi.fn(), captureSettingsSnapshot: () => vi.fn() },
        notify,
      });
      return search;
    });
    unmounts.push(rendered.unmount);
    await flush();
    let pending!: Promise<void>;
    await act(async () => {
      pending = rendered.result.current.handleSearchSubmit('recovery', { forceRefresh: true });
    });
    expect(mocks.searchAppsOnline).toHaveBeenCalledTimes(1);
    act(() => {
      subs.resync.emit({ generation: 1, oauth_user: { ...alice, login: 'alice' } });
      subs.resync.emit({ generation: 2, pending: true });
    });
    expect(rendered.result.current.isSearchingOnline).toBe(true);
    const onSessionChange = vi.fn();
    window.addEventListener('yezi:oauth-changed', onSessionChange);
    try {
      await act(async () => {
        subs.resync.emit({ generation: 2, oauth_user: login ? { ...alice, login } : null });
        finish({ rows: [makeRow('alice/private')], private_ids: ['alice/private'], sid: 'old', has_more: false });
        await pending;
      });
    } finally {
      window.removeEventListener('yezi:oauth-changed', onSessionChange);
    }
    expect(onSessionChange).toHaveBeenCalledTimes(1);
    expect(onSessionChange.mock.calls[0][0].detail.recovered).toBe(true);
    expect(rendered.result.current.onlineApps).toEqual([]);
    expect(rendered.result.current.isSearchingOnline).toBe(false);
    expect(rendered.result.current.searchQuery).toBe('recovery');
    expect(mocks.getOAuthUser).toHaveBeenCalledTimes(1);
    expect(mocks.saveSearchListCache).not.toHaveBeenCalled();
    expect(readSharedRepoEnrich('alice/private')).toBeUndefined();
  });

  it('a login refresh issued during a recovery outranks its delayed logout snapshot', async () => {
    const { deps } = renderSubs();
    await flush();
    const user = { login: 'second-account', has_list_scope: true, is_expired: false };
    mocks.getOAuthUser.mockResolvedValue(user);
    act(() => {
      subs.resync.emit({ generation: 4, pending: true });
      window.dispatchEvent(new CustomEvent('yezi:oauth-changed'));
    });
    await flush();
    deps.setOAuthUser.mockClear();
    act(() => {
      subs.resync.emit({ generation: 4, oauth_user: null });
      oauthExpired.emit(true);
    });
    expect(deps.setOAuthUser).not.toHaveBeenCalled();
    expect(mocks.getOAuthUser).toHaveBeenCalledTimes(2);
  });

  it('OAuth 401 过期立即清除前端私有内存缓存（@me: Star 记忆、私有搜索列表与私有富卡）且保留公开缓存', async () => {
    resetStarredMemory();
    clearSearchListCache();
    clearRepoEnrichCache();

    const meKey = selfQueryKey('alice');
    rememberQuery({
      target: { key: meKey, input: '' },
      pages: 1,
      hasMore: false,
      emptyPages: [],
    });
    writeSearchListCache(
      { namespace: STARRED_CACHE_NAMESPACE, query: meKey, page: 1, perPage: 20 },
      [makeRow('alice/secret-star')],
    );
    writeSearchListCache(
      { query: 'secret', page: 1, perPage: 20 },
      [makeRow('alice/secret-search')],
      { hasPrivate: true },
    );
    writeSearchListCache(
      { query: 'public', page: 1, perPage: 20 },
      [makeRow('org/public-search')],
    );
    upsertRepoCardFromDetail({
      ...makeRow('alice/secret-card'),
      changelog: '',
      readme_markdown: '',
      releases: [],
      is_private: true,
    });
    upsertRepoCardFromDetail({
      ...makeRow('org/public-card'),
      changelog: '',
      readme_markdown: '',
      releases: [],
      is_private: false,
    });

    const expiredUser: OAuthUser = { login: 'alice', has_list_scope: true, is_expired: true };
    mocks.getOAuthUser.mockResolvedValue(expiredUser);
    renderSubs();
    await flush();

    await act(async () => {
      oauthExpired.emit(null);
      await flush();
    });

    expect(getQueryMemory(meKey)).toBeUndefined();
    expect(
      readSearchListCacheEntry({ namespace: STARRED_CACHE_NAMESPACE, query: meKey, page: 1, perPage: 20 }),
    ).toBeUndefined();
    expect(readSearchListCacheEntry({ query: 'secret', page: 1, perPage: 20 })).toBeUndefined();
    expect(
      readSearchListCacheEntry({ query: 'public', page: 1, perPage: 20 })?.rows.map((r) => r.id),
    ).toEqual(['org/public-search']);
    expect(readSharedRepoEnrich('alice/secret-card')).toBeUndefined();
    expect(readSharedRepoEnrich('org/public-card')).toBeDefined();

    resetStarredMemory();
    clearSearchListCache();
    clearRepoEnrichCache();
  });

  it('yezi:data-imported：设置/收藏全量回放', async () => {
    mocks.getSettings.mockResolvedValue({ ...DEFAULT_SETTINGS, theme: 'light' });
    mocks.getFavorites.mockResolvedValue(['acme/atlas']);
    const { deps } = renderSubs();
    await flush();
    deps.applyPersistedSettings.mockClear();
    deps.setFavoriteIds.mockClear();

    await act(async () => {
      window.dispatchEvent(new Event('yezi:data-imported'));
      await flush();
    });

    expect(deps.applyPersistedSettings).toHaveBeenCalledWith(expect.objectContaining({ theme: 'light' }));
    expect(deps.setFavoriteIds).toHaveBeenCalledWith(new Set(['acme/atlas']));
  });
  it('导入先应用设置，不等收藏，也不被迟到的启动或上次导入覆盖', async () => {
    let oldSettings!: (raw: Record<string, string>) => void;
    let oldFavorites!: (ids: string[]) => void;
    let importSettings!: (raw: Record<string, string>) => void;
    let newFavorites!: (ids: string[]) => void;
    const current = { catalog_source_urls: '["https://example.org/current.json"]' };
    mocks.getSettings
      .mockImplementationOnce(() => new Promise((resolve) => { oldSettings = resolve; }))
      .mockImplementationOnce(() => new Promise((resolve) => { importSettings = resolve; }))
      .mockResolvedValueOnce(current);
    mocks.getFavorites
      .mockImplementationOnce(() => new Promise((resolve) => { oldFavorites = resolve; }))
      .mockResolvedValueOnce([])
      .mockImplementationOnce(() => new Promise((resolve) => { newFavorites = resolve; }));
    const { deps } = renderSubs();

    await act(async () => {
      window.dispatchEvent(new Event('yezi:data-imported'));
      window.dispatchEvent(new Event('yezi:data-imported'));
      await flush();
    });
    expect(deps.applyPersistedSettings).toHaveBeenCalledExactlyOnceWith(current);
    expect(deps.setFavoriteIds).not.toHaveBeenCalled();

    await act(async () => {
      oldSettings({ catalog_source_urls: '[]' });
      importSettings({ catalog_source_urls: '[]' });
      oldFavorites(['outdated/app']);
      newFavorites(['current/app']);
      await flush();
    });
    expect(deps.setFavoriteIds).toHaveBeenCalledExactlyOnceWith(new Set(['current/app']));
    expect(deps.applyPersistedSettings).toHaveBeenCalledTimes(1);
  });
});

describe('useAppSubscriptions：迟到订阅守卫', () => {
  it('卸载后才 resolve 的订阅立即解绑（不泄漏）', async () => {
    let releaseUnlisten: ((fn: () => void) => void) | undefined;
    const unlisten = vi.fn();
    oauthExpired.on.mockImplementationOnce(
      () =>
        new Promise<() => void>((resolve) => {
          releaseUnlisten = resolve;
        }),
    );

    const { rendered } = renderSubs();
    rendered.unmount();
    // 订阅 promise 在卸载后才落地：unlisten 应被立即调用。
    await act(async () => {
      releaseUnlisten?.(unlisten);
    });
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('正常卸载：已注册的 unlisten 全部执行', async () => {
    const { rendered } = renderSubs();
    await flush();
    const total = searchIconUpgraded.size() + catalogSynced.size() + oauthExpired.size();
    expect(total).toBeGreaterThan(0);
    rendered.unmount();
    const after = searchIconUpgraded.size() + catalogSynced.size() + oauthExpired.size();
    expect(after).toBe(0);
  });

  it('冷启动竞态：getRecentlyViewedApps 先于 searchApps 返回后，目录就绪时自动重标 is_cataloged=true', async () => {
    let resolveCatalog!: (rows: AppSummary[]) => void;
    mocks.searchApps.mockImplementationOnce(
      () => new Promise<AppSummary[]>((resolve) => { resolveCatalog = resolve; }),
    );
    const recentRow = makeRow('acme/atlas', { is_cataloged: undefined });
    mocks.getRecentlyViewedApps.mockResolvedValueOnce([recentRow]);
    mocks.getFavorites.mockResolvedValueOnce(['Acme/Atlas']);

    const { deps } = renderSubs();
    await flush();

    // 收藏集合自动归一小写
    expect(deps.setFavoriteIds).toHaveBeenCalledWith(new Set(['acme/atlas']));

    // 目录尚未到达时 recents 先以空目录打标为 false
    expect(deps.setRecentlyViewedApps).toHaveBeenCalledWith([
      expect.objectContaining({ id: 'acme/atlas', is_cataloged: false }),
    ]);

    deps.setRecentlyViewedApps.mockClear();
    await act(async () => {
      resolveCatalog([makeRow('acme/atlas')]);
      await flush();
    });

    // 初始目录加载完成后自动触发 recents 重标为 is_cataloged=true
    const updater = deps.setRecentlyViewedApps.mock.calls.at(-1)?.[0] as (prev: AppSummary[]) => AppSummary[];
    expect(typeof updater).toBe('function');
    const restamped = updater([{ ...recentRow, is_cataloged: false }]);
    expect(restamped[0].is_cataloged).toBe(true);
  });
});

function deferredStartup() {
  let resolve!: (value: StartupSnapshot) => void;
  const promise = new Promise<StartupSnapshot>(settle => { resolve = settle; });
  return { promise, resolve };
}

describe('grouped startup through real shell subscription code', () => {
  it('does not apply logged-out A after sign-out/new B, preserves new favorite, and acknowledges only after replay', async () => {
    const startup = deferredStartup();
    const favoriteWrites = { current: new Map<string, number>() };
    const original: OAuthUser = { login: 'account-a', avatar_url: '', has_list_scope: false, is_expired: false };
    const current = { ...original, login: 'account-b' };
    const { deps } = renderSubs({ startupSnapshot: startup.promise, favoriteWrites });
    await flush();
    expect(mocks.getOAuthUser).not.toHaveBeenCalled();
    expect(mocks.getSettings).not.toHaveBeenCalled();
    expect(mocks.getFavorites).not.toHaveBeenCalled();
    expect(mocks.getRecentlyViewedApps).toHaveBeenCalledOnce();
    expect(mocks.searchApps).toHaveBeenCalledOnce();

    mocks.getOAuthUser.mockResolvedValueOnce(null).mockResolvedValueOnce(current);
    act(() => window.dispatchEvent(new CustomEvent('yezi:oauth-changed')));
    await flush();
    act(() => window.dispatchEvent(new CustomEvent('yezi:oauth-changed')));
    await flush();
    favoriteWrites.current.set('new/favorite', 1);
    const catalogEvents = vi.fn();
    window.addEventListener('yezi:catalog-synced', catalogEvents);
    try {
      mocks.acknowledgeStartupCatalogSync.mockImplementationOnce(async () => {
        expect(catalogEvents).toHaveBeenCalledOnce();
        return true;
      });
      startup.resolve({
        generation: 5, downloads: [], oauth_user: original, favorites: ['old/favorite'],
        startup_catalog_sync_token: 3,
      });
      await flush();
      expect(deps.setOAuthUser.mock.calls.map(([user]) => user)).toEqual([null, current]);
      const favorites = applySetter(deps.setFavoriteIds, new Set(['new/favorite']));
      expect(favorites).toEqual(new Set(['new/favorite', 'old/favorite']));
      expect(deps.applyPersistedSettings).not.toHaveBeenCalled();
      expect(mocks.acknowledgeStartupCatalogSync).toHaveBeenCalledExactlyOnceWith(3);
      expect(mocks.consumeStartupCatalogSynced).not.toHaveBeenCalled();
    } finally {
      window.removeEventListener('yezi:catalog-synced', catalogEvents);
    }
  });

  it('replays a pending startup notice after an unrelated event, but not after its live token', async () => {
    const listener = vi.fn();
    window.addEventListener('yezi:catalog-synced', listener);
    try {
      const first = deferredStartup();
      const subscription = renderSubs({ startupSnapshot: first.promise });
      await flush();
      act(() => catalogSynced.emit(undefined));
      first.resolve({ generation: 1, downloads: [], startup_catalog_sync_token: 3 });
      await flush();
      expect(listener).toHaveBeenCalledTimes(2);
      expect(mocks.acknowledgeStartupCatalogSync).toHaveBeenCalledExactlyOnceWith(3);
      subscription.rendered.unmount();

      listener.mockClear();
      mocks.acknowledgeStartupCatalogSync.mockClear();
      const second = deferredStartup();
      renderSubs({ startupSnapshot: second.promise });
      await flush();
      act(() => catalogSynced.emit(5));
      second.resolve({ generation: 2, downloads: [], startup_catalog_sync_token: 5 });
      await flush();
      expect(listener).toHaveBeenCalledOnce();
      expect(mocks.acknowledgeStartupCatalogSync).toHaveBeenCalledExactlyOnceWith(5);
    } finally {
      window.removeEventListener('yezi:catalog-synced', listener);
    }
  });

  it('does not acknowledge or overwrite after unmount, and missing fields do not manufacture empty state', async () => {
    const startup = deferredStartup();
    const { deps, rendered } = renderSubs({ startupSnapshot: startup.promise });
    await flush();
    rendered.unmount();
    startup.resolve({ generation: 1, downloads: [], startup_catalog_sync_token: 3 });
    await flush();
    expect(deps.setFavoriteIds).not.toHaveBeenCalled();
    expect(deps.setOAuthUser).not.toHaveBeenCalled();
    expect(mocks.acknowledgeStartupCatalogSync).not.toHaveBeenCalled();
  });
});
