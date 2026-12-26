/** 测试关注提醒的持久化加载、「知道了」确认移出与规则管理恢复流程。 */
import { describe, expect, it, vi, afterEach } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import type { WatchDismissedEntry, WatchUpdatedPayload } from './types';

const hooks = vi.hoisted(() => {
  const pending: WatchUpdatedPayload[] = [];
  const dismissed: WatchDismissedEntry[] = [];
  const getWatchNotifications = vi.fn(async (): Promise<WatchUpdatedPayload[]> => pending.map((p) => ({ ...p })));
  const getDismissedWatchNotifications = vi.fn(async (): Promise<WatchDismissedEntry[]> =>
    dismissed.map((d) => ({ ...d })),
  );
  const dismissWatchNotification = vi.fn(async (appId: string, expectedVersion?: string): Promise<boolean> => {
    const idx = pending.findIndex((p) => p.app_id === appId &&
      (expectedVersion === undefined || p.version === expectedVersion));
    if (idx < 0) return false;
    const [item] = pending.splice(idx, 1);
    dismissed.unshift({ app_id: item.app_id, version: item.version, dismissed_at: 1_794_528_000 });
    return true;
  });
  const restoreWatchNotification = vi.fn(async (appId: string): Promise<boolean> => {
    const idx = dismissed.findIndex((d) => d.app_id === appId);
    if (idx < 0) return false;
    const [item] = dismissed.splice(idx, 1);
    pending.unshift({ app_id: item.app_id, version: item.version });
    return true;
  });
  // 捕获实时提醒订阅回调，供用例模拟 `yezi://watch-updated` 事件
  const live: { emit: ((p: WatchUpdatedPayload) => void) | null } = { emit: null };
  const watched: string[] = [];
  const getWatchedApps = vi.fn(async () =>
    watched.map((app_id) => ({ app_id, added_at: 0, last_notified_version: null, is_cataloged: false })),
  );
  // 关注检查：模拟后端发现新版本（经实时事件推送并落入待处理）后返回全部待处理提醒
  const found: WatchUpdatedPayload[] = [];
  const checkWatchedUpdates = vi.fn(async (_force?: boolean): Promise<WatchUpdatedPayload[]> => {
    for (const f of found.splice(0)) {
      pending.unshift(f);
      live.emit?.(f);
    }
    return pending.map((p) => ({ ...p }));
  });
  return {
    pending,
    dismissed,
    live,
    watched,
    getWatchedApps,
    found,
    checkWatchedUpdates,
    getWatchNotifications,
    getDismissedWatchNotifications,
    dismissWatchNotification,
    restoreWatchNotification,
  };
});

vi.mock('./services/api', () => {
  const listMethods = new Set([
    'searchApps',
    'getInstalledApps',
    'getFavorites',
    'getRecentlyViewedApps',
    'getSearchHistory',
    'getUpdateRules',
    'getCachedUpdates',
    'checkForUpdates',
  ]);
  const tauriApi = new Proxy(
    {},
    {
      get(_t, prop: string) {
        if (prop === 'then') return undefined;
        if (prop === 'getWatchNotifications') return () => hooks.getWatchNotifications();
        if (prop === 'getWatchedApps') return () => hooks.getWatchedApps();
        if (prop === 'checkWatchedUpdates') return async (f?: boolean) => ({ items: await hooks.checkWatchedUpdates(f), unconfirmed: 0, rate_limited: false });
        if (prop === 'dismissWatchNotification') return (id: string, version?: string) => hooks.dismissWatchNotification(id, version);
        if (prop === 'getDismissedWatchNotifications') return () => hooks.getDismissedWatchNotifications();
        if (prop === 'restoreWatchNotification') return (id: string) => hooks.restoreWatchNotification(id);
        if (prop === 'onWatchUpdated') {
          return async (cb: (p: WatchUpdatedPayload) => void) => {
            hooks.live.emit = cb;
            return () => {};
          };
        }
        if (prop === 'getSettings') return async () => ({ update_frequency: 'startup', language: 'zh-CN' });
        if (prop === 'getOAuthUser' || prop === 'getCliDeepLink') return async () => null;
        if (listMethods.has(prop)) return async () => [];
        if (prop.startsWith('on')) return async () => () => {};
        return async () => undefined;
      },
    },
  );
  return {
    tauriApi,
    DEFAULT_SETTINGS: {
      theme: 'dark',
      language: 'zh-CN',
      ui_scale: '100',
      font_size: '14',
      portable_dir: '',
      shared_dir: '',
      download_dir: '',
      active_mirror: '',
      launch_on_startup: false,
      update_frequency: 'startup',
      detail_cache_ttl_minutes: 30,
      catalog_source_urls: '[]',
      watch_notify_frequency: 'daily',
    },
  };
});

import { App } from './App';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

afterEach(() => {
  cleanup();
  window.localStorage.clear();
  hooks.pending.length = 0;
  hooks.dismissed.length = 0;
  hooks.live.emit = null;
  hooks.watched.length = 0;
  hooks.found.length = 0;
  vi.clearAllMocks();
});

const RELEASE_V2 = '你关注的 owner/watched-app 发布了 v2.0.0';

/** 进入收藏页「关注」签（签名带关注总数角标）。 */
async function openWatchedTab() {
  fireEvent.click(screen.getByRole('button', { name: /^星标/ }));
  await act(async () => { await vi.dynamicImportSettled(); });
  const watchedTab = await screen.findByRole('tab', { name: /^关注/ });
  await act(async () => { fireEvent.click(watchedTab); });
}

/** 进入「我的应用」，规则入口在顶栏「更多工具」菜单里。 */
function openMyApps() {
  fireEvent.click(screen.getByRole('button', { name: /^我的应用/ }));
}

async function openHeaderMoreMenu() {
  fireEvent.click(await screen.findByRole('button', { name: '更多工具' }));
}

async function findWatchReleasesPanel(appId: string, version: string): Promise<HTMLElement> {
  return waitFor(() => {
    const el = document.querySelector('.watch-releases-panel') as HTMLElement | null;
    expect(el).toBeTruthy();
    expect(within(el!).getByText(appId)).toBeTruthy();
    expect(within(el!).getByText(version)).toBeTruthy();
    return el!;
  });
}

describe('watch notifications persistence (real App path)', () => {
  it('lists persisted alerts on startup and dismisses them through the backend', async () => {
    hooks.pending.push({ app_id: 'owner/watched-app', version: 'v2.0.0' });
    render(<App />);

    await openWatchedTab();
    await findWatchReleasesPanel('owner/watched-app', 'v2.0.0');
    expect(screen.getByText('有新版本')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '知道了' }));
    await waitFor(() => {
      expect(hooks.dismissWatchNotification).toHaveBeenCalledWith('owner/watched-app', 'v2.0.0');
    });
    await waitFor(() => {
      expect(document.querySelector('.watch-releases-panel')).toBeNull();
    });
    // 清空后仍停留在关注签，提醒分节不再渲染
    expect(screen.getByRole('tab', { name: /^关注/ }).getAttribute('aria-selected')).toBe('true');
    expect(screen.queryByText('有新版本')).toBeNull();
  });

  it('keeps the unseen release unread when the stored version changes before the click', async () => {
    const app_id = 'owner/watched-app';
    hooks.pending.push({ app_id, version: 'v1.0.0' });
    render(<App />);
    await openWatchedTab();
    await findWatchReleasesPanel(app_id, 'v1.0.0');
    // Core has already committed v2, but the UI has not received its push.
    hooks.pending[0] = { app_id, version: 'v2.0.0' };
    fireEvent.click(screen.getByRole('button', { name: '知道了' }));
    await findWatchReleasesPanel(app_id, 'v2.0.0');
    expect(hooks.dismissWatchNotification).toHaveBeenCalledWith(app_id, 'v1.0.0');
    expect(hooks.pending).toEqual([{ app_id, version: 'v2.0.0' }]);
    expect(hooks.dismissed).toEqual([]);
  });

  it('lists confirmed alerts in the rules manager and restores them to the watch feed', async () => {
    hooks.pending.push({ app_id: 'owner/watched-app', version: 'v2.0.0' });
    render(<App />);

    await openWatchedTab();
    fireEvent.click(await screen.findByRole('button', { name: '知道了' }));
    await waitFor(() => {
      expect(document.querySelector('.watch-releases-panel')).toBeNull();
    });

    // 已读计入规则数，规则管理「已读」签列出
    openMyApps();
    await openHeaderMoreMenu();
    fireEvent.click(await screen.findByRole('button', { name: /规则\s*1$/ }));
    expect(await screen.findByRole('heading', { name: '规则管理' })).toBeTruthy();
    fireEvent.click(screen.getByRole('tab', { name: '已读 1' }));
    expect(await screen.findByText('已读 v2.0.0')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '恢复提醒' }));
    await waitFor(() => {
      expect(hooks.restoreWatchNotification).toHaveBeenCalledWith('owner/watched-app');
    });
    await waitFor(() => {
      expect(screen.queryByText('已读 v2.0.0')).toBeNull();
    });

    // 回到收藏页关注签，提醒重新出现
    fireEvent.click(screen.getByRole('button', { name: '完成' }));
    await openWatchedTab();
    await findWatchReleasesPanel('owner/watched-app', 'v2.0.0');
  });

  it('reports a failed restore in the rules manager instead of claiming success', async () => {
    hooks.dismissed.push({ app_id: 'owner/watched-app', version: 'v2.0.0', dismissed_at: 1_794_528_000 });
    hooks.restoreWatchNotification.mockRejectedValueOnce(new Error('db locked'));
    render(<App />);

    openMyApps();
    await openHeaderMoreMenu();
    fireEvent.click(await screen.findByRole('button', { name: /规则\s*1$/ }));
    fireEvent.click(await screen.findByRole('tab', { name: '已读 1' }));
    fireEvent.click(await screen.findByRole('button', { name: '恢复提醒' }));

    expect(await screen.findByText(/保存失败: Error: db locked/)).toBeTruthy();
    expect(screen.queryByText(/已恢复 owner\/watched-app 关注提醒/)).toBeNull();
    expect(screen.getByText('已读 v2.0.0')).toBeTruthy();
  });

  it('drops a seen entry from the rules count as soon as a newer release alerts', async () => {
    hooks.dismissed.push({ app_id: 'owner/watched-app', version: 'v2.0.0', dismissed_at: 1_794_528_000 });
    render(<App />);

    openMyApps();
    await openHeaderMoreMenu();
    expect(await screen.findByRole('button', { name: /规则\s*1$/ })).toBeTruthy();

    await waitFor(() => expect(hooks.live.emit).not.toBeNull());
    await act(async () => {
      hooks.live.emit?.({ app_id: 'owner/watched-app', version: 'v2.1.0' });
    });

    await waitFor(() => {
      expect(screen.queryByRole('button', { name: /规则\s*1$/ })).toBeNull();
    });
    await openWatchedTab();
    // 实时事件同时弹出同文案 Toast，这里只看关注签里的提醒分节
    await findWatchReleasesPanel('owner/watched-app', 'v2.1.0');
  });

  it('keeps the alert when the backend dismiss fails', async () => {
    hooks.pending.push({ app_id: 'owner/watched-app', version: 'v2.0.0' });
    hooks.dismissWatchNotification.mockRejectedValueOnce(new Error('db locked'));
    render(<App />);

    await openWatchedTab();
    const panel = await findWatchReleasesPanel('owner/watched-app', 'v2.0.0');

    fireEvent.click(screen.getByRole('button', { name: '知道了' }));
    expect(await screen.findByText(/关注操作失败: Error: db locked/)).toBeTruthy();
    expect(within(panel).getByText('owner/watched-app')).toBeTruthy();
    expect(within(panel).getByText('v2.0.0')).toBeTruthy();
  });
});

describe('watched release check (real App path)', () => {
  it('checks locally on entering the Watched tab and remotely only on click', async () => {
    hooks.watched.push('owner/watched-app');
    render(<App />);

    await openWatchedTab();
    const manual = await screen.findByRole('button', { name: '检查更新' });
    expect(hooks.checkWatchedUpdates).toHaveBeenCalledExactlyOnceWith(false);
    hooks.found.push({ app_id: 'owner/watched-app', version: 'v2.0.0' });
    await act(async () => { fireEvent.click(manual); });
    expect(hooks.checkWatchedUpdates).toHaveBeenLastCalledWith(true);
    expect((await screen.findAllByText(RELEASE_V2)).length).toBeGreaterThan(0);
    await findWatchReleasesPanel('owner/watched-app', 'v2.0.0');

    // 离开再回来：本会话已自动检查过，不再联网
    fireEvent.click(screen.getByRole('tab', { name: /^收藏/ }));
    fireEvent.click(screen.getByRole('tab', { name: /^关注/ }));
    await act(async () => {});
    expect(hooks.checkWatchedUpdates).toHaveBeenCalledTimes(2);
  });

  it('retries on the next entry when the check failed', async () => {
    hooks.watched.push('owner/watched-app');
    hooks.checkWatchedUpdates.mockRejectedValueOnce(new Error('offline'));
    render(<App />);

    await openWatchedTab();
    await waitFor(() => {
      expect(hooks.checkWatchedUpdates).toHaveBeenCalledTimes(1);
    });
    await act(async () => {});

    fireEvent.click(screen.getByRole('tab', { name: /^收藏/ }));
    fireEvent.click(screen.getByRole('tab', { name: /^关注/ }));
    await waitFor(() => {
      expect(hooks.checkWatchedUpdates).toHaveBeenCalledTimes(2);
    });
  });

  it('skips the auto check when nothing is watched', async () => {
    render(<App />);
    await openWatchedTab();
    await act(async () => {});
    expect(hooks.checkWatchedUpdates).not.toHaveBeenCalled();
  });

  it('runs the check once watchedIds finishes loading even if the Watched tab opened first', async () => {
    let resolveWatched!: (
      rows: Array<{ app_id: string; added_at: number; last_notified_version: null; is_cataloged: boolean }>,
    ) => void;
    hooks.getWatchedApps.mockImplementationOnce(
      () =>
        new Promise((res) => {
          resolveWatched = res;
        }),
    );
    hooks.found.push({ app_id: 'owner/watched-app', version: 'v2.0.0' });
    render(<App />);

    await openWatchedTab();
    await act(async () => {});
    expect(hooks.checkWatchedUpdates).not.toHaveBeenCalled();

    await act(async () => {
      resolveWatched([
        { app_id: 'owner/watched-app', added_at: 0, last_notified_version: null, is_cataloged: false },
      ]);
    });

    await waitFor(() => {
      expect(hooks.checkWatchedUpdates).toHaveBeenCalledTimes(1);
    });
    expect(hooks.checkWatchedUpdates).toHaveBeenCalledWith(false);
    expect((await screen.findAllByText(RELEASE_V2)).length).toBeGreaterThan(0);
  });
});
