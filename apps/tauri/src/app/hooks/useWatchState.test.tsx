/** 测试 `useWatchState` 的关注订阅加载、实时提醒与卸载解绑。 */
import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { WatchDismissedEntry, WatchUpdatedPayload } from '../../types';

const subs = vi.hoisted(() => {
  type Listener = (payload: WatchUpdatedPayload) => void;
  const listeners = new Set<Listener>();
  const on = vi.fn((cb: Listener): Promise<() => void> => {
    listeners.add(cb);
    return Promise.resolve(() => {
      listeners.delete(cb);
    });
  });
  return {
    on,
    emit: (p: WatchUpdatedPayload): void => {
      for (const cb of [...listeners]) cb(p);
    },
    size: (): number => listeners.size,
    clear: (): void => listeners.clear(),
  };
});

const mocks = vi.hoisted(() => ({
  getWatchedApps: vi.fn(async () => [] as { app_id: string }[]),
  getWatchNotifications: vi.fn(async () => [] as WatchUpdatedPayload[]),
  getDismissedWatchNotifications: vi.fn(async () => [] as WatchDismissedEntry[]),
  watchApp: vi.fn(async () => {}),
  unwatchApp: vi.fn(async () => {}),
  checkWatchedUpdates: vi.fn(async () => ({ items: [] as WatchUpdatedPayload[], unconfirmed: 0, rate_limited: false })),
  dismissWatchNotification: vi.fn(async () => true),
  restoreWatchNotification: vi.fn(async () => true),
}));

vi.mock('../../services/api', async () => {
  const actual = await vi.importActual<typeof import('../../services/api')>('../../services/api');
  return {
    ...actual,
    tauriApi: new Proxy(actual.tauriApi, {
      get: (target, prop) => {
        const table: Record<string, unknown> = {
          getWatchedApps: mocks.getWatchedApps,
          getWatchNotifications: mocks.getWatchNotifications,
          getDismissedWatchNotifications: mocks.getDismissedWatchNotifications,
          watchApp: mocks.watchApp,
          unwatchApp: mocks.unwatchApp,
          checkWatchedUpdates: mocks.checkWatchedUpdates,
          dismissWatchNotification: mocks.dismissWatchNotification,
          restoreWatchNotification: mocks.restoreWatchNotification,
          onWatchUpdated: subs.on,
        };
        if (prop in table) return table[prop as string];
        return (target as Record<string | symbol, unknown>)[prop];
      },
    }),
  };
});

import { useWatchState } from './useWatchState';

async function flush(): Promise<void> {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  });
}

function renderWatch(isRulesModalOpen = false) {
  const showToast = vi.fn();
  const t = ((key: string, opts?: Record<string, unknown>) =>
    `${key}${opts ? ` ${JSON.stringify(opts)}` : ''}`) as never;
  const rendered = renderHook(
    ({ open }: { open: boolean }) => useWatchState({ isRulesModalOpen: open, showToast, t }),
    { initialProps: { open: isRulesModalOpen } },
  );
  return { rendered, showToast };
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.checkWatchedUpdates.mockReset().mockResolvedValue({ items: [], unconfirmed: 0, rate_limited: false });
  subs.clear();
  mocks.getWatchedApps.mockResolvedValue([]);
  mocks.getWatchNotifications.mockResolvedValue([]);
  mocks.getDismissedWatchNotifications.mockResolvedValue([]);
});

describe('useWatchState：关注集与提醒流', () => {
  it('初始加载关注集、实时提醒去重与已读互斥', async () => {
    mocks.getWatchedApps.mockResolvedValue([{ app_id: 'acme/atlas' }]);
    mocks.getDismissedWatchNotifications.mockResolvedValue([
      { app_id: 'acme/atlas', version: '1.0.0', dismissed_at: 100 },
      { app_id: 'beta/bravo', version: '1.0.0', dismissed_at: 100 },
    ]);
    const { rendered, showToast } = renderWatch();
    await flush();
    expect(rendered.result.current.watchedIds).toEqual(new Set(['acme/atlas']));
    expect(rendered.result.current.activeDismissedWatches).toHaveLength(2);

    const payload = { app_id: 'acme/atlas', version: '2.0.0', app_name: 'Atlas' };
    await act(async () => {
      subs.emit(payload);
      subs.emit({ ...payload, version: '2.1.0' });
    });
    expect(showToast).toHaveBeenCalledWith(expect.stringContaining('toast.watch_update_released'), 'info');
    expect(rendered.result.current.watchNotifications).toHaveLength(1);
    expect(rendered.result.current.watchNotifications[0].version).toBe('2.1.0');
    expect(rendered.result.current.activeDismissedWatches.map((d) => d.app_id)).toEqual(['beta/bravo']);
  });

  it('yezi:data-imported 重载关注集；卸载后迟到订阅立即解绑', async () => {
    mocks.getWatchedApps
      .mockResolvedValueOnce([])
      .mockResolvedValueOnce([{ app_id: 'beta/bravo' }]);
    const { rendered } = renderWatch();
    await flush();

    mocks.getWatchedApps.mockResolvedValue([{ app_id: 'beta/bravo' }]);
    await act(async () => {
      window.dispatchEvent(new Event('yezi:data-imported'));
    });
    await waitFor(() => {
      expect(rendered.result.current.watchedIds).toEqual(new Set(['beta/bravo']));
    });
    rendered.unmount();

    let releaseUnlisten: ((fn: () => void) => void) | undefined;
    const unlisten = vi.fn();
    subs.on.mockImplementationOnce(
      () =>
        new Promise<() => void>((resolve) => {
          releaseUnlisten = resolve;
        }),
    );
    const late = renderWatch();
    late.rendered.unmount();
    await act(async () => {
      releaseUnlisten?.(unlisten);
    });
    expect(unlisten).toHaveBeenCalledTimes(1);
  });
});

function delayed<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((done, fail) => { resolve = done; reject = fail; });
  return { promise, resolve, reject };
}

describe('useWatchState：关注检查快照', () => {
  const a = { app_id: 'org/a', version: '1' };
  const b = { app_id: 'org/b', version: '1' };
  const newer = { app_id: 'gh:Org/B', version: '2' };
  const c = { app_id: 'org/c', version: '1' };

  beforeEach(() => {
    mocks.getWatchedApps.mockResolvedValue([a, b, c]);
    mocks.getWatchNotifications.mockResolvedValue([a, b]);
  });

  it('进入关注页时用本地快照移除撤版提醒，保留其他仓库', async () => {
    const { rendered: { result }, showToast } = renderWatch();
    await flush();
    expect(result.current.watchNotifications).toEqual([a, b]);
    mocks.checkWatchedUpdates.mockResolvedValue({ items: [b], unconfirmed: 0, rate_limited: false });
    await act(async () => { await result.current.handleEnterWatchedTab(); });
    expect(mocks.checkWatchedUpdates).toHaveBeenCalledWith(false);
    expect(result.current.watchNotifications).toEqual([b]);
    expect(showToast).not.toHaveBeenCalled();
  });

  it('手动检查部分限流仍应用成功的提醒，自动检查静默', async () => {
    mocks.checkWatchedUpdates.mockResolvedValue({ items: [c], unconfirmed: 1, rate_limited: true });
    const { rendered: { result }, showToast } = renderWatch();
    await flush();
    await act(async () => { await result.current.handleEnterWatchedTab(); });
    expect(showToast).not.toHaveBeenCalled();
    await act(async () => { await result.current.handleCheckWatched(); });
    expect(result.current.watchNotifications).toEqual([c]);
    expect(showToast).toHaveBeenCalledWith('toast.check_limited {"count":1}', 'warning');
  });

  it('手动检查失败可重试，重复点击不并发发送', async () => {
    const check = delayed<Awaited<ReturnType<typeof mocks.checkWatchedUpdates>>>();
    mocks.checkWatchedUpdates.mockReturnValueOnce(check.promise);
    const { rendered: { result } } = renderWatch();
    await flush();
    await act(async () => {
      const pending = result.current.handleCheckWatched();
      await result.current.handleCheckWatched();
      check.reject(new Error('offline'));
      await pending;
    });
    expect(result.current.checkingWatched).toBe(false);
    await act(async () => { await result.current.handleCheckWatched(); });
    expect(mocks.checkWatchedUpdates.mock.calls).toEqual([[true], [true]]);
  });

  it('检查只触发一次；保留已读和新版本，未修改项仍从快照补齐', async () => {
    const check = delayed<Awaited<ReturnType<typeof mocks.checkWatchedUpdates>>>();
    mocks.checkWatchedUpdates.mockReturnValueOnce(check.promise);
    const { rendered: { result } } = renderWatch();
    await flush();
    const request = result.current.handleEnterWatchedTab();
    await result.current.handleEnterWatchedTab();
    const read = { ...a, dismissed_at: 100 };
    mocks.getDismissedWatchNotifications.mockResolvedValue([read]);
    await act(async () => {
      await result.current.handleDismissWatchNotification(a.app_id, a.version);
      subs.emit(newer);
      check.resolve({ items: [a, b, c], unconfirmed: 0, rate_limited: false });
      await request;
    });
    expect(result.current.watchNotifications).toEqual([newer, c]);
    expect(result.current.activeDismissedWatches).toEqual([read]);
    await result.current.handleEnterWatchedTab();
    expect(mocks.checkWatchedUpdates).toHaveBeenCalledExactlyOnceWith(false);
  });

  it('检查期间取消关注和恢复提醒均生效；延迟的初始加载不能复活旧项', async () => {
    const initial = delayed<WatchUpdatedPayload[]>();
    const check = delayed<Awaited<ReturnType<typeof mocks.checkWatchedUpdates>>>();
    mocks.getWatchNotifications.mockReturnValueOnce(initial.promise).mockResolvedValueOnce([b]);
    mocks.checkWatchedUpdates.mockReturnValueOnce(check.promise);
    const { rendered: { result } } = renderWatch();
    await flush();
    const request = result.current.handleEnterWatchedTab();
    await act(async () => {
      await result.current.handleToggleWatch(a.app_id);
      await result.current.handleRestoreWatchNotification(b.app_id);
      check.resolve({ items: [a, c], unconfirmed: 0, rate_limited: false });
      await request;
      initial.resolve([a]);
    });
    expect(result.current.watchNotifications).toEqual([b, c]);
  });

  it('恢复回读晚于检查返回时，不回滚检查补齐的其他仓库', async () => {
    const restore = delayed<WatchUpdatedPayload[]>();
    const check = delayed<Awaited<ReturnType<typeof mocks.checkWatchedUpdates>>>();
    mocks.getWatchNotifications.mockResolvedValueOnce([]).mockReturnValueOnce(restore.promise);
    mocks.checkWatchedUpdates.mockReturnValueOnce(check.promise);
    const { rendered: { result } } = renderWatch();
    await flush();
    const request = result.current.handleEnterWatchedTab();
    await act(async () => {
      const restoring = result.current.handleRestoreWatchNotification(a.app_id);
      await Promise.resolve();
      check.resolve({ items: [c], unconfirmed: 0, rate_limited: false });
      await request;
      restore.resolve([a, b]);
      await restoring;
    });
    expect(result.current.watchNotifications).toEqual([c, a]);
  });

  it('先结束的较新恢复回读保护不同仓库的新标签，旧检查仍可补齐其他仓库', async () => {
    const check = delayed<Awaited<ReturnType<typeof mocks.checkWatchedUpdates>>>();
    mocks.checkWatchedUpdates.mockReturnValueOnce(check.promise);
    mocks.getWatchNotifications.mockResolvedValueOnce([b]).mockResolvedValueOnce([a, newer]);
    const { rendered: { result } } = renderWatch();
    await flush();
    const request = result.current.handleEnterWatchedTab();
    await act(async () => {
      await result.current.handleRestoreWatchNotification(a.app_id);
      check.resolve({ items: [b, c], unconfirmed: 0, rate_limited: false });
      await request;
    });
    expect(result.current.watchNotifications).toEqual([a, newer, c]);
  });

  it('恢复已撤版的已读项时只采纳核心回读结果', async () => {
    mocks.getWatchNotifications.mockResolvedValue([b]);
    mocks.restoreWatchNotification.mockResolvedValueOnce(false);
    const { rendered: { result } } = renderWatch();
    await flush();
    await act(async () => { await result.current.handleRestoreWatchNotification(a.app_id); });
    expect(result.current.watchNotifications).toEqual([b]);
  });

  it('切换账号时清除旧提醒并重新读取公开项', async () => {
    const { rendered: { result } } = renderWatch();
    await flush();
    expect(result.current.watchNotifications).toEqual([a, b]);
    mocks.getWatchNotifications.mockResolvedValue([b]);
    await act(async () => { window.dispatchEvent(new CustomEvent('yezi:oauth-changed')); });
    expect(result.current.watchNotifications).toEqual([b]);
  });

  it('OAuth 变更后保留已显示的公开关注，丢弃旧检查并允许重新进入', async () => {
    const oldCheck = delayed<Awaited<ReturnType<typeof mocks.checkWatchedUpdates>>>();
    mocks.checkWatchedUpdates.mockReturnValueOnce(oldCheck.promise).mockResolvedValueOnce({ items: [c], unconfirmed: 0, rate_limited: false });
    const { rendered: { result } } = renderWatch();
    await flush();
    const request = result.current.handleEnterWatchedTab();
    await act(async () => {
      window.dispatchEvent(new CustomEvent('yezi:oauth-changed'));
      oldCheck.resolve({ items: [{ app_id: 'org/private', version: '1' }], unconfirmed: 0, rate_limited: false });
      await request;
    });
    expect(result.current.watchedIds).toEqual(new Set([a.app_id, b.app_id, c.app_id]));
    expect(result.current.watchNotifications).toEqual([a, b]);
    await act(async () => { await result.current.handleEnterWatchedTab(); });
    expect(result.current.watchNotifications).toEqual([c]);
  });

  it('已读版本及取消关注的迟到推送不复活提醒，仍接收另一个由核心认可的版本', async () => {
    const { rendered: { result }, showToast } = renderWatch();
    await flush();
    await act(async () => {
      await result.current.handleDismissWatchNotification(a.app_id, a.version);
      await result.current.handleToggleWatch(b.app_id);
      subs.emit({ ...a, app_id: 'gh:ORG/A' });
      subs.emit(b);
    });
    expect(result.current.watchNotifications).toEqual([]);
    expect(showToast).not.toHaveBeenCalled();
    const newTag = { ...a, version: 'rolling-2027' };
    act(() => subs.emit(newTag));
    act(() => subs.emit(a));
    expect(result.current.watchNotifications).toEqual([newTag]);
    expect(showToast).toHaveBeenCalledTimes(1);
  });

  it('已读请求迟到时仅移除提交时的版本，保留期间到达的推送', async () => {
    const dismiss = delayed<boolean>();
    mocks.dismissWatchNotification.mockReturnValueOnce(dismiss.promise);
    const { rendered: { result }, showToast } = renderWatch();
    await flush();
    const newTag = { app_id: 'gh:ORG/A', version: 'rolling-2028' };
    const request = result.current.handleDismissWatchNotification(a.app_id, a.version);
    expect(mocks.dismissWatchNotification).toHaveBeenCalledExactlyOnceWith(a.app_id, a.version);
    act(() => subs.emit(newTag));
    expect(result.current.watchNotifications).toEqual([newTag, b]);
    await act(async () => {
      dismiss.resolve(true);
      await request;
      subs.emit(a);
    });
    expect(result.current.watchNotifications).toEqual([newTag, b]);
    expect(showToast).toHaveBeenCalledTimes(1);
  });

  it('关注集未加载时也接收推送；失败检查可重试，失败操作不阻止快照替换', async () => {
    const apps = delayed<{ app_id: string }[]>();
    mocks.getWatchedApps.mockReturnValueOnce(apps.promise);
    mocks.checkWatchedUpdates.mockRejectedValueOnce(new Error('check')).mockResolvedValueOnce({ items: [c], unconfirmed: 0, rate_limited: false });
    mocks.dismissWatchNotification.mockRejectedValueOnce(new Error('dismiss'));
    const { rendered: { result }, showToast } = renderWatch();
    act(() => subs.emit(newer));
    await flush();
    expect(result.current.watchNotifications).toEqual([newer, a]);
    await act(async () => { apps.resolve([a, b, c]); });
    await act(async () => {
      await result.current.handleEnterWatchedTab();
      await result.current.handleDismissWatchNotification(a.app_id, a.version);
      await result.current.handleEnterWatchedTab();
    });
    expect(showToast).toHaveBeenCalledWith(expect.stringContaining('toast.watch_failed'), 'error');
    expect(result.current.watchNotifications).toEqual([c]);
    expect(mocks.checkWatchedUpdates).toHaveBeenCalledTimes(2);
  });
});
