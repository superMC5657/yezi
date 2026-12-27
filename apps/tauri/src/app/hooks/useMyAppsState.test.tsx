/** 测试「我的应用」状态域：已装列表单发加载、卸载即清更新项、受管态门控与平台过滤视图。 */
import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppSummary, InstalledApp, UpdateItem, ViewType } from '../../types';
import { UNVERIFIED_ASSET_MARKER } from '../../services/api';
import { PLATFORM_IDS, type PlatformId } from '../../lib/platformFilter';

const assetFileName = 'backend-selected-x64.zip';
const token = 'a'.repeat(64);
const gateError = `${UNVERIFIED_ASSET_MARKER} fixture\ninstall-asset:${JSON.stringify(assetFileName)}\ninstall-approval:${token}`;

const mocks = vi.hoisted(() => ({
  showToast: vi.fn(),
  getInstalledApps: vi.fn(async (): Promise<InstalledApp[]> => []),
  getUpdateRules: vi.fn(async () => []),
  getCachedUpdates: vi.fn(async (): Promise<UpdateItem[]> => []),
  installApp: vi.fn(),
  previewFileConsent: vi.fn(async (): Promise<import('../../services/api/installer').ActionPreview | null> => null),
  uninstallApp: vi.fn(async (): Promise<import('../../services/api/installer').UninstallOutcome> => ({ kind: 'done' as const, candidates: [], items: [], warning: null, token: '' })),
  checkForUpdates: vi.fn(async (..._args: boolean[]): Promise<UpdateItem[]> => []),
  listen: vi.fn(async () => () => {}),
  hydrateCardsByIds: vi.fn(async () => ({ byId: new Map() })),
}));

vi.mock('../../services/api', async () => {
  const actual = await vi.importActual<typeof import('../../services/api')>('../../services/api');
  const table: Record<string, unknown> = {
    getInstalledApps: mocks.getInstalledApps,
    getUpdateRules: mocks.getUpdateRules,
    getCachedUpdates: mocks.getCachedUpdates,
    installApp: mocks.installApp,
    previewFileConsent: mocks.previewFileConsent,
    revokeReview: async () => true,
    previewUninstall: async (id: string) => ({
      kind: 'confirm', token: 'ticket', name: 'win', version: '1', source: 'installer',
      target: 'win.exe', package: null, purge: false, app_id: id,
    }),
    uninstallApp: mocks.uninstallApp,
    checkForUpdates: async (...args: boolean[]) => ({ items: await mocks.checkForUpdates(...args), unconfirmed: 0, rate_limited: false }),
    onUpdateItemFound: mocks.listen,
    onUpdateCheckProgress: mocks.listen,
    onUpdateCheckFinished: mocks.listen,
  };
  return {
    ...actual,
    tauriApi: new Proxy(actual.tauriApi, {
      get: (target, prop) =>
        typeof prop === 'string' && prop in table ? table[prop] : (target as Record<string | symbol, unknown>)[prop],
    }),
  };
});

vi.mock('../../services/repoEnrichCache', async () => {
  const actual = await vi.importActual<typeof import('../../services/repoEnrichCache')>('../../services/repoEnrichCache');
  return { ...actual, hydrateCardsByIds: mocks.hydrateCardsByIds };
});

import { useMyAppsState } from './useMyAppsState';

function makeInstalled(id: string): InstalledApp {
  return {
    app_id: id,
    app_name: `${id} App`,
    version: '1.0.0',
    installed_at: 1700000000,
    install_method: 'msi',
    install_path: 'C:\\x',
    asset_name: 'a.msi',
    asset_sha256: 'ab'.repeat(32),
  };
}

function makeSummary(id: string, platforms: string[]): AppSummary {
  const [owner, repo] = id.split('/');
  return {
    id,
    name: repo,
    owner,
    repo,
    icon: '',
    icon_bg: '',
    description: '',
    stars: 0,
    forks: 0,
    license: 'MIT',
    latest_version: '2.0.0',
    category: 'dev',
    category_name: 'dev',
    is_verified: true,
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms,
  };
}

function renderMyApps(initialView: ViewType = 'home', selected: PlatformId[] = [...PLATFORM_IDS]) {
  const appsById = new Map([
    ['acme/win', makeSummary('acme/win', ['windows'])],
    ['acme/mac', makeSummary('acme/mac', ['macos'])],
  ]);
  return renderHook(
    ({ view, platforms }: { view: ViewType; platforms: Set<PlatformId> }) =>
      useMyAppsState({
        currentView: view,
        catalogLists: { apps: [], setApps: vi.fn(), setFullCatalogApps: vi.fn() },
        searchQuery: '',
        appsById,
        selectedPlatforms: platforms,
        platformResolvedOtherIds: new Set<string>(),
        showToast: mocks.showToast,
        t: ((key: string, options: unknown) => [key, options]) as never,
      }),
    { initialProps: { view: initialView, platforms: new Set<PlatformId>(selected) } },
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.getInstalledApps.mockResolvedValue([makeInstalled('acme/win'), makeInstalled('acme/mac')]);
  mocks.getCachedUpdates.mockResolvedValue([]);
});

describe('useMyAppsState：已装列表加载', () => {
  it('启动读一次，进入「我的应用」仅再读一次', async () => {
    const { result, rerender } = renderMyApps('home');
    await waitFor(() => expect(result.current.managedLoaded).toBe(true));
    expect(mocks.getInstalledApps).toHaveBeenCalledTimes(1);
    expect(result.current.installedApps).toHaveLength(2);

    rerender({ view: 'installed', platforms: new Set<PlatformId>(PLATFORM_IDS) });
    await waitFor(() => expect(mocks.getInstalledApps).toHaveBeenCalledTimes(2));
    await act(async () => {
      await Promise.resolve();
    });
    expect(mocks.getInstalledApps).toHaveBeenCalledTimes(2);
  });

  it('首读失败同样放行受管态并记录错误', async () => {
    mocks.getInstalledApps.mockRejectedValueOnce(new Error('boom'));
    const { result } = renderMyApps('home');
    await waitFor(() => expect(result.current.managedLoaded).toBe(true));
    expect(result.current.installLoadError).toContain('boom');
  });

  it('直接以 installed 视图挂载时并发单飞，仅触发一次 getInstalledApps', async () => {
    const { result } = renderMyApps('installed');
    await waitFor(() => expect(result.current.managedLoaded).toBe(true));
    expect(mocks.getInstalledApps).toHaveBeenCalledTimes(1);
    expect(result.current.installedApps).toHaveLength(2);
  });
});

describe('useMyAppsState：卸载与更新项同域', () => {
  it('卸载成功即剔除该应用的残留更新项', async () => {
    mocks.getCachedUpdates.mockResolvedValue([
      { app_id: 'acme/win', app_name: 'win', current_version: '1.0.0', latest_version: '2.0.0', changelog: '' },
      { app_id: 'acme/mac', app_name: 'mac', current_version: '1.0.0', latest_version: '2.0.0', changelog: '' },
    ]);
    const { result } = renderMyApps('home');
    await waitFor(() => expect(result.current.updates).toHaveLength(2));
    await waitFor(() => expect(result.current.installedApps).toHaveLength(2));

    mocks.getInstalledApps.mockResolvedValueOnce([makeInstalled('acme/mac')]);
    await act(async () => {
      await result.current.requestUninstallPreview('ACME/Win');
    });
    await act(async () => result.current.confirmUninstall());
    expect(result.current.installedApps.map((a) => a.app_id)).toEqual(['acme/mac']);
    expect(result.current.updates.map((u) => u.app_id)).toEqual(['acme/mac']);
    expect(result.current.updatableInstalledCount).toBe(1);
  });
});

describe('useMyAppsState：平台过滤视图', () => {
  it('已装列表与更新按全局平台勾选过滤', async () => {
    mocks.getCachedUpdates.mockResolvedValue([
      { app_id: 'acme/mac', app_name: 'mac', current_version: '1.0.0', latest_version: '2.0.0', changelog: '' },
    ]);
    const { result } = renderMyApps('home', ['windows']);
    await waitFor(() => expect(result.current.installedApps).toHaveLength(2));
    await waitFor(() => expect(result.current.updates).toHaveLength(1));
    expect(result.current.filteredInstalledApps.map((a) => a.app_id)).toEqual(['acme/win']);
    expect(result.current.filteredUpdates).toEqual([]);
    expect(result.current.updatableInstalledCount).toBe(0);
    expect(mocks.hydrateCardsByIds).not.toHaveBeenCalled();
  });
});

describe('useMyAppsState：更新走无校验确认与全局锁', () => {
  it('单项更新命中 UNVERIFIED_ASSET_MARKER 时挂起确认，确认后 allowUnverified=true 完成并清更新项', async () => {
    mocks.getCachedUpdates.mockResolvedValue([
      { app_id: 'acme/win', app_name: 'win', current_version: '1.0.0', latest_version: '2.0.0', changelog: '' },
    ]);
    mocks.installApp
      .mockRejectedValueOnce(gateError)
      .mockResolvedValueOnce({ ...makeInstalled('acme/win'), version: '2.0.0' });

    const { result } = renderMyApps('home');
    await waitFor(() => expect(result.current.updates).toHaveLength(1));

    await act(async () => {
      await result.current.handleApplyUpdate('acme/win');
    });

    expect(result.current.unverifiedInstallPrompt).toEqual({ id: 'acme/win', mode: 'update', assetFileName });
    expect(result.current.updates).toHaveLength(1);

    await act(async () => {
      result.current.confirmUnverifiedInstall();
      await Promise.resolve();
    });

    await waitFor(() => expect(result.current.updates).toHaveLength(0));
    expect(mocks.installApp).toHaveBeenNthCalledWith(2, 'acme/win', { allowUnverified: true, mode: 'update', approval: token });
    expect(result.current.installedApps.find((a) => a.app_id === 'acme/win')?.version).toBe('2.0.0');
  });

  it('批量更新维护提升的 isUpdatingAll 与全局 installingAppIds，支持无校验确认并阻止并发重入', async () => {
    const updates: UpdateItem[] = [
      { app_id: 'acme/win', app_name: 'win', current_version: '1.0.0', latest_version: '2.0.0', changelog: '' },
      { app_id: 'acme/mac', app_name: 'mac', current_version: '1.0.0', latest_version: '2.0.0', changelog: '' },
    ];
    mocks.getCachedUpdates.mockResolvedValue(updates);
    mocks.installApp
      .mockRejectedValueOnce(gateError)
      .mockResolvedValueOnce({ ...makeInstalled('acme/win'), version: '2.0.0' })
      .mockResolvedValueOnce({ ...makeInstalled('acme/mac'), version: '2.0.0' });

    const { result } = renderMyApps('home');
    await waitFor(() => expect(result.current.updates).toHaveLength(2));

    let batchPromise!: Promise<void>;
    act(() => {
      batchPromise = result.current.handleBatchUpdateAll(updates);
    });

    await waitFor(() => {
      expect(result.current.isUpdatingAll).toBe(true);
      expect(result.current.unverifiedInstallPrompt).toEqual({ id: 'acme/win', mode: 'update', assetFileName });
    });

    // 重入调用被 isUpdatingAllRef 拦截
    await act(async () => {
      await result.current.handleBatchUpdateAll(updates);
    });
    expect(mocks.installApp).toHaveBeenCalledTimes(1);

    await act(async () => {
      result.current.confirmUnverifiedInstall();
      await batchPromise;
    });

    expect(result.current.isUpdatingAll).toBe(false);
    expect(result.current.updates).toHaveLength(0);
    expect(mocks.installApp).toHaveBeenCalledTimes(3);
    expect(mocks.installApp).toHaveBeenNthCalledWith(2, 'acme/win', { allowUnverified: true, mode: 'update', approval: token, expectedVersion: '2.0.0' });
  });
});

describe('批量更新逐项授权', () => {
  const targets = ['a', 'b', 'c'].map((name) => ({
    app_id: 'acme/' + name, app_name: name, current_version: '1', latest_version: '2', changelog: '',
  }));

  it('把待重启、待核对和成功分别对待，待核对项仍可查看更新', async () => {
    mocks.installApp.mockRejectedValueOnce({kind:'restart_required',message:'restart'})
      .mockRejectedValueOnce({kind:'install_needs_verification',message:'review'}).mockResolvedValueOnce(makeInstalled('acme/c'));
    mocks.getInstalledApps.mockResolvedValue(targets.map(row => ({ ...makeInstalled(row.app_id), version: '1' })));
    mocks.getCachedUpdates.mockResolvedValue(targets);
    const {result}=renderMyApps();
    await waitFor(()=>expect(result.current.updates).toHaveLength(3));
    await act(async()=>{await result.current.handleBatchUpdateAll(targets);});
    expect(result.current.updates).toEqual(targets.slice(0,2));
    const pendingTasks = result.current.downloadTasksStore.getTasks().filter(task => task.status === 'restart_required' || task.status === 'install_needs_verification');
    expect(pendingTasks.map(task => [task.rawAppId, task.status]).sort()).toEqual([
      ['acme/a','restart_required'], ['acme/b','install_needs_verification'],
    ]);
    act(() => pendingTasks.forEach(task => result.current.handleRetryDownloadTask(task)));
    expect(mocks.installApp).toHaveBeenCalledTimes(3);
    expect(mocks.showToast.mock.calls).toEqual([[['toast.batch_with_pending',{success:1,failed:0,skipped:0,pending:2}],'warning']]);
  });

  it('A 确认并等待真实结果，B 单独取消，C 正常；只发一次汇总', async () => {
    let finish!: (app: InstalledApp) => void;
    mocks.installApp
      .mockRejectedValueOnce(gateError)
      .mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }))
      .mockRejectedValueOnce(gateError.replace(token, 'b'.repeat(64)))
      .mockResolvedValueOnce(makeInstalled('acme/c'));
    mocks.getInstalledApps.mockResolvedValue(targets.map((item) => ({
      ...makeInstalled(item.app_id), version: item.current_version,
    })));
    mocks.getCachedUpdates.mockResolvedValue(targets);
    const { result } = renderMyApps();
    await waitFor(() => expect(result.current.updates).toHaveLength(3));
    let pending!: Promise<void>;
    act(() => { pending = result.current.handleBatchUpdateAll(targets); });
    await waitFor(() => expect(result.current.unverifiedInstallPrompt?.id).toBe('acme/a'));
    const confirmA = result.current.confirmUnverifiedInstall;
    await act(async () => { confirmA(); });
    expect(mocks.installApp).toHaveBeenCalledTimes(2);
    expect(result.current.isUpdatingAll).toBe(true);
    expect(mocks.showToast).not.toHaveBeenCalled();
    await act(async () => { finish(makeInstalled('acme/a')); });
    await waitFor(() => expect(result.current.unverifiedInstallPrompt?.id).toBe('acme/b'));
    await act(async () => { confirmA(); });
    expect(result.current.unverifiedInstallPrompt?.id).toBe('acme/b');
    expect(mocks.installApp).toHaveBeenCalledTimes(3);
    await act(async () => {
      result.current.dismissUnverifiedInstall();
      await pending;
    });
    expect(mocks.installApp.mock.calls).toEqual([
      ['acme/a', { allowUnverified: false, mode: 'update', expectedVersion: '2' }],
      ['acme/a', { allowUnverified: true, mode: 'update', approval: token, expectedVersion: '2' }],
      ['acme/b', { allowUnverified: false, mode: 'update', expectedVersion: '2' }],
      ['acme/c', { allowUnverified: false, mode: 'update', expectedVersion: '2' }],
    ]);
    expect(result.current.updates).toEqual([targets[1]]);
    expect(result.current.isUpdatingAll).toBe(false);
    expect(mocks.showToast.mock.calls).toEqual([[['toast.batch_update_partial', { success: 2, failed: 0, skipped: 1 }], 'warning']]);
  });

  it('取消绑定、过期凭据和成功更新分别计数，失败不重放', async () => {
    const plan = { token: 'expired', detail: 'tool', target: 'D:/bin/tool.exe' };
    mocks.previewFileConsent.mockResolvedValueOnce({ ...plan, token: 'cancel' }).mockResolvedValueOnce(plan);
    mocks.installApp.mockRejectedValueOnce(new Error('expired binding')).mockResolvedValueOnce(makeInstalled('acme/c'));
    mocks.getInstalledApps.mockResolvedValue(targets.map(row => ({ ...makeInstalled(row.app_id), version: '1' })));
    mocks.getCachedUpdates.mockResolvedValue(targets);
    const { result } = renderMyApps();
    await waitFor(() => expect(result.current.updates).toHaveLength(3));
    let batch!: Promise<void>;
    act(() => { batch = result.current.handleBatchUpdateAll(targets); });
    await waitFor(() => expect(result.current.uninstallReview?.id).toBe('acme/a'));
    await act(async () => result.current.dismissReview());
    await waitFor(() => expect(result.current.uninstallReview?.id).toBe('acme/b'));
    await act(async () => {
      expect(result.current.claimReview(result.current.uninstallReview!)).toBe(true);
      result.current.dismissReview(true);
      await batch;
    });
    expect(mocks.installApp.mock.calls.map(args => args[0])).toEqual(['acme/b', 'acme/c']);
    expect(result.current.updates).toEqual(targets.slice(0, 2));
    expect(result.current.downloadTasksStore.getTask('acme/b')).toMatchObject({ status: 'error', message: 'expired binding' });
    expect(result.current.isUpdatingAll).toBe(false);
    expect(mocks.showToast.mock.calls).toEqual([[['toast.batch_update_partial', { success: 1, failed: 1, skipped: 1 }], 'warning']]);
  });

  it('卸载时解除等待，停止其余队列且不发完成提示', async () => {
    const { result, unmount } = renderMyApps();
    mocks.installApp.mockRejectedValueOnce(gateError);
    let pending!: Promise<void>;
    act(() => { pending = result.current.handleBatchUpdateAll(targets); });
    await waitFor(() => expect(result.current.unverifiedInstallPrompt?.id).toBe('acme/a'));
    unmount();
    await pending;
    expect(mocks.installApp).toHaveBeenCalledTimes(1);
    expect(mocks.showToast).not.toHaveBeenCalled();
  });
});

describe('本地盘点优先', () => {
  const stale: UpdateItem = {
    app_id: 'acme/win', app_name: 'win', current_version: '1.0.0', latest_version: '2.0.0', changelog: '',
  };

  it('联网尚未完成时已清除外部卸载的徽标和更新，迟到快照也不复活', async () => {
    mocks.getCachedUpdates.mockResolvedValue([stale]);
    const { result } = renderMyApps('installed');
    await waitFor(() => expect(result.current.updatableInstalledCount).toBe(1));
    mocks.getInstalledApps.mockResolvedValueOnce([makeInstalled('acme/mac')]);
    let finish!: (items: UpdateItem[]) => void;
    mocks.checkForUpdates.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    let pending!: Promise<void>;
    act(() => { pending = result.current.checkUpdatesAndRefresh(); });
    await waitFor(() => expect(mocks.checkForUpdates).toHaveBeenCalledWith(true, true));
    expect(mocks.getInstalledApps).toHaveBeenCalledTimes(2);
    expect(result.current.isCheckingUpdates).toBe(true);
    expect(result.current.installedIds.has('acme/win')).toBe(false);
    expect(result.current.updatableInstalledCount).toBe(0);
    await act(async () => { finish([stale]); await pending; });
    expect(result.current.updates).toEqual([]);
    expect(result.current.allUpdatesById.size).toBe(0);
  });

  it('未完成的启动读取不覆盖进入页面后的离线盘点', async () => {
    let finish!: (apps: InstalledApp[]) => void;
    mocks.getInstalledApps.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    const { result, rerender } = renderMyApps();
    mocks.getInstalledApps.mockResolvedValueOnce([makeInstalled('acme/mac')]);
    rerender({ view: 'installed', platforms: new Set<PlatformId>(PLATFORM_IDS) });
    await waitFor(() => expect(result.current.installedApps).toHaveLength(1));
    await act(async () => finish([makeInstalled('acme/win')]));
    expect(result.current.installedApps[0].app_id).toBe('acme/mac');
    expect(mocks.checkForUpdates).not.toHaveBeenCalled();
  });

  it('卸载取消保留原状；成功后旧列表和离线更新失败都不能复活', async () => {
    const { result } = renderMyApps('installed');
    await waitFor(() => expect(result.current.installedApps).toHaveLength(2));
    mocks.uninstallApp.mockResolvedValueOnce({ kind: 'cancelled' });
    await act(async () => { await result.current.requestUninstallPreview('acme/win'); });
    await act(async () => result.current.confirmUninstall());
    expect(result.current.installedApps).toHaveLength(2);
    let finish!: (apps: InstalledApp[]) => void;
    mocks.getInstalledApps.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    let pending!: Promise<boolean>;
    act(() => { pending = result.current.loadInstalledApps(); });
    await act(async () => { await result.current.requestUninstallPreview('acme/win'); });
    mocks.getInstalledApps.mockResolvedValueOnce([makeInstalled('acme/mac')]);
    await act(async () => result.current.confirmUninstall());
    await act(async () => { finish([makeInstalled('acme/win')]); await pending; });
    expect(result.current.installedApps.map((a) => a.app_id)).toEqual(['acme/mac']);
    mocks.getInstalledApps.mockResolvedValueOnce([]);
    mocks.checkForUpdates.mockRejectedValueOnce(new Error('offline'));
    await act(async () => { await result.current.checkUpdatesAndRefresh(); });
    expect(result.current.installedApps).toEqual([]);
    expect(result.current.isCheckingUpdates).toBe(false);
  });
  it('A 卸载回执先于慢盘点：重读后同时去掉外部移除的 B，手动检查仅执行一次', async () => {
    mocks.getCachedUpdates.mockResolvedValue([stale, { ...stale, app_id: 'acme/mac' }]);
    const { result } = renderMyApps('installed');
    await waitFor(() => expect(result.current.updates).toHaveLength(2));
    let finish!: (apps: InstalledApp[]) => void;
    mocks.getInstalledApps.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    let pending!: Promise<void>;
    act(() => { pending = result.current.checkUpdatesAndRefresh(); });
    // The post-operation read sees both removals while the earlier scan still waits.
    mocks.getInstalledApps.mockResolvedValueOnce([]);
    await act(async () => { await result.current.requestUninstallPreview('acme/win'); });
    await act(async () => result.current.confirmUninstall());
    expect(result.current.installedApps).toEqual([]);
    expect(mocks.checkForUpdates).not.toHaveBeenCalled();
    await act(async () => { finish([makeInstalled('acme/win')]); await pending; });
    expect(mocks.getInstalledApps).toHaveBeenCalledTimes(3);
    expect(result.current.installedApps).toEqual([]);
    expect(result.current.updates).toEqual([]);
    expect(result.current.updatableInstalledCount).toBe(0);
    expect(mocks.checkForUpdates).toHaveBeenCalledTimes(1);
    expect(mocks.checkForUpdates).toHaveBeenCalledWith(true, true);
  });

});

it('drops the update count and old batch target after a catalog sync', async () => {
  const old = {app_id:'acme/win', app_name:'win', current_version:'1.0.0', latest_version:'2.0.0', changelog:'',
    release_target:{app_id:'acme/win', repo:'other/builds', id:'R1', tag:'2.0.0'}};
  mocks.getCachedUpdates.mockResolvedValue([old]);
  const {result}=renderMyApps('home');
  await waitFor(() => expect(result.current.updatableInstalledCount).toBe(1));
  mocks.getCachedUpdates.mockResolvedValue([]);
  await act(async () => {window.dispatchEvent(new Event('yezi:catalog-synced'));});
  expect(result.current.updatableInstalledCount).toBe(0);
  expect(result.current.filteredUpdates).toEqual([]);
  await act(async () => {await result.current.handleBatchUpdateAll([old]);});
  expect(mocks.installApp).not.toHaveBeenCalled();
});
