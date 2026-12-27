/** 测试 `useUpdatesState` 的快照加载、流式更新、规则变更与批量更新。 */
import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { InstalledApp, UpdateItem, UpdateRule, ViewType } from '../../types';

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
    updateItemFound: makeEmitter(),
    updateCheckProgress: makeEmitter(),
    updateCheckFinished: makeEmitter(),
  };
  const clearAll = (): void => {
    for (const e of Object.values(emitters)) e.clear();
  };
  return { ...emitters, clearAll };
});

const mocks = vi.hoisted(() => ({
  installApp: vi.fn(),
  setAppSkipVersion: vi.fn(async () => {}),
  setAppFrozen: vi.fn(async () => {}),
  setAppHidden: vi.fn(async () => {}),
  getUpdateRules: vi.fn(async (): Promise<UpdateRule[]> => []),
  checkForUpdates: vi.fn(async () => ({ items: [] as UpdateItem[], unconfirmed: 0, rate_limited: false })),
  getCachedUpdates: vi.fn(async (): Promise<UpdateItem[]> => []),
  searchApps: vi.fn(async (_q: string): Promise<unknown[]> => []),
}));

vi.mock('../../services/api', async () => {
  const actual = await vi.importActual<typeof import('../../services/api')>('../../services/api');
  return {
    ...actual,
    tauriApi: new Proxy(actual.tauriApi, {
      get: (target, prop) => {
        const table: Record<string, unknown> = {
          installApp: mocks.installApp,
          setAppSkipVersion: mocks.setAppSkipVersion,
          setAppFrozen: mocks.setAppFrozen,
          setAppHidden: mocks.setAppHidden,
          getUpdateRules: mocks.getUpdateRules,
          checkForUpdates: mocks.checkForUpdates,
          getCachedUpdates: mocks.getCachedUpdates,
          searchApps: mocks.searchApps,
          onUpdateItemFound: subs.updateItemFound.on,
          onUpdateCheckProgress: subs.updateCheckProgress.on,
          onUpdateCheckFinished: subs.updateCheckFinished.on,
        };
        if (prop in table) return table[prop as string];
        return (target as Record<string | symbol, unknown>)[prop];
      },
    }),
  };
});

import { useUpdatesState } from './useUpdatesState';

function makeUpdate(id: string, over: Partial<UpdateItem> = {}): UpdateItem {
  return {
    app_id: id,
    app_name: `${id} App`,
    current_version: '1.0.0',
    latest_version: '2.0.0',
    changelog: 'fixed stuff',
    ...over,
  };
}

function makeInstalled(id: string): InstalledApp {
  return {
    app_id: id,
    app_name: `${id} App`,
    version: '2.0.0',
    installed_at: 1700000000,
    install_method: 'installer',
    install_path: 'C:\\x',
    asset_name: 'a.exe',
    asset_sha256: 'ab'.repeat(32),
  };
}

async function flush(): Promise<void> {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
}

function renderUpdates(initialUpdates: UpdateItem[] = [], searchQuery = '', initialView: ViewType = 'home') {
  mocks.getCachedUpdates.mockResolvedValue(initialUpdates);
  const deps = {
    setApps: vi.fn(),
    setFullCatalogApps: vi.fn(),
    setInstalledApps: vi.fn(),
    showToast: vi.fn(),
    t: ((key: string, opts?: Record<string, unknown>) => `${key}${opts ? ` ${JSON.stringify(opts)}` : ''}`) as never,
  };
  const rendered = renderHook(
    ({ q, view }: { q: string; view: ViewType }) =>
      useUpdatesState({
        catalogLists: { setApps: deps.setApps, setFullCatalogApps: deps.setFullCatalogApps },
        setInstalledApps: deps.setInstalledApps,
        searchQuery: q,
        currentView: view,
        showToast: deps.showToast,
        t: deps.t,
      }),
    { initialProps: { q: searchQuery, view: initialView } },
  );
  return { rendered, deps };
}

afterEach(cleanup);

beforeEach(() => {
  vi.clearAllMocks();
  subs.clearAll();
  mocks.getUpdateRules.mockResolvedValue([]);
  mocks.getCachedUpdates.mockResolvedValue([]);
  mocks.checkForUpdates.mockResolvedValue({ items: [], unconfirmed: 0, rate_limited: false });
  mocks.searchApps.mockResolvedValue([]);
});

describe('useUpdatesState：状态自有与流式事件', () => {
  it('初始加载快照与规则；切入 installed 视图重读 DB 快照', async () => {
    const initial = [makeUpdate('acme/atlas')];
    const rules = [{ app_id: 'acme/atlas', skipped_version: null, is_frozen: false, is_hidden: false, updated_at: 1 }];
    mocks.getUpdateRules.mockResolvedValueOnce(rules);
    const { rendered } = renderUpdates(initial, '', 'home');
    await flush();
    expect(rendered.result.current.updates).toEqual(initial);
    expect(rendered.result.current.updateRules).toEqual(rules);

    const nextSnap = [makeUpdate('beta/bravo')];
    mocks.getCachedUpdates.mockResolvedValueOnce(nextSnap);
    rendered.rerender({ q: '', view: 'installed' });
    await flush();
    expect(rendered.result.current.updates).toEqual(nextSnap);
  });

  it('full recovery clears old rows, while delayed snapshots cannot overwrite live rows', async () => {
    const { rendered } = renderUpdates([makeUpdate('old/row')]);
    await flush();
    const start = (generation: number) => window.dispatchEvent(new CustomEvent('yezi:recovery-started', { detail: generation }));
    const empty = (generation: number) => window.dispatchEvent(new CustomEvent('yezi:replace-updates', { detail: { generation, rows: [] } }));
    act(() => { start(1); empty(1); });
    expect(rendered.result.current.updates).toEqual([]);
    const next = makeUpdate('new/row');
    act(() => { start(2); subs.updateItemFound.emit(next); empty(2); });
    expect(rendered.result.current.updates).toEqual([next]);
  });

  it('keeps the committed list when catalog sync and finish are replayed before a delayed read', async () => {
    const old = makeUpdate('acme/tool');
    const committed = makeUpdate('acme/tool', { latest_version: '3.0.0' });
    const { rendered } = renderUpdates([old]);
    await flush();
    let finishRead!: (rows: UpdateItem[]) => void;
    mocks.getCachedUpdates
      .mockImplementationOnce(() => new Promise(resolve => { finishRead = resolve; }))
      .mockResolvedValueOnce([committed]);
    await act(async () => {
      window.dispatchEvent(new CustomEvent('yezi:recovery-started', { detail: 1 }));
      window.dispatchEvent(new CustomEvent('yezi:replace-updates', { detail: { generation: 1, rows: [committed] } }));
      window.dispatchEvent(new Event('yezi:catalog-synced'));
      subs.updateCheckFinished.emit(null);
      subs.updateItemFound.emit(old);
    });
    expect(rendered.result.current.updates).toEqual([committed]);
    await act(async () => { finishRead([old]); });
    expect(rendered.result.current.updates).toEqual([committed]);
    const next = makeUpdate('acme/tool', { latest_version: '4.0.0' });
    act(() => {
      subs.updateCheckProgress.emit({ checked: 0, total: 1, app_id: '', app_name: '' });
      subs.updateItemFound.emit(next);
    });
    expect(rendered.result.current.updates).toEqual([next]);
  });

  it('更新流：逐条 upsert（大小写不敏感）+ 进度 + 完成复位', async () => {
    const { rendered } = renderUpdates([]);
    await flush();

    const item = makeUpdate('ACME/ATLAS');
    await act(async () => {
      subs.updateItemFound.emit({ ...item, app_id: 'acme/atlas' });
      subs.updateItemFound.emit(item);
    });
    expect(rendered.result.current.updates).toHaveLength(1);

    await act(async () => {
      subs.updateCheckProgress.emit({ checked: 3, total: 10, app_id: 'a', app_name: 'b' });
    });
    expect(rendered.result.current.updateProgressStore.getSnapshot()).toEqual({
      checked: 3,
      total: 10,
      app_id: 'a',
      app_name: 'b',
    });

    await act(async () => {
      subs.updateCheckFinished.emit(null);
    });
    expect(rendered.result.current.isCheckingUpdates).toBe(false);
    expect(rendered.result.current.updateProgressStore.getSnapshot()).toBeNull();
  });
});

describe('useUpdatesState：单项与规则动作', () => {
  it.each(['single', 'batch'])('passes the checked release through %s updates', async mode => {
    const id = 'yetone/cumora';
    const target = { app_id: id, repo: 'yetone/cumora-releases', id: '494102258', tag: 'v0.21.1' };
    const item = makeUpdate(id, { latest_version: target.tag, release_target: target });
    const { rendered } = renderUpdates([item]);
    await flush();
    mocks.installApp.mockResolvedValue(makeInstalled(id));
    await act(async () => {
      if (mode === 'single') await rendered.result.current.handleApplyUpdate(id);
      else await rendered.result.current.handleBatchUpdateAll([item]);
    });
    expect(mocks.installApp).toHaveBeenCalledTimes(1);
    expect(mocks.installApp.mock.calls[0][1]).toMatchObject({expectedVersion: target.tag, releaseTarget: target});
  });

  it('单项更新成功：installed 替换 + updates 剔除 + success toast', async () => {
    const { rendered, deps } = renderUpdates([makeUpdate('acme/atlas'), makeUpdate('beta/bravo')]);
    await flush();
    mocks.installApp.mockResolvedValue(makeInstalled('acme/atlas'));

    await act(async () => {
      await rendered.result.current.handleApplyUpdate('acme/atlas');
    });

    expect(mocks.installApp).toHaveBeenCalledWith('acme/atlas', { mode: 'update' });
    expect(deps.setInstalledApps).toHaveBeenCalled();
    expect(rendered.result.current.updates).toEqual([makeUpdate('beta/bravo')]);
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('toast.update_success'), 'success');
  });

  it('单项更新失败：error toast，不剔除 updates', async () => {
    const { rendered, deps } = renderUpdates([makeUpdate('acme/atlas')]);
    await flush();
    mocks.installApp.mockRejectedValue(new Error('boom'));
    await act(async () => {
      await rendered.result.current.handleApplyUpdate('acme/atlas');
    });
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('toast.update_failed'), 'error');
    expect(rendered.result.current.updates).toEqual([makeUpdate('acme/atlas')]);
  });

  it('fallback without an install executor never posts native approval metadata to a toast', async () => {
    const { rendered, deps } = renderUpdates([makeUpdate('acme/atlas')]);
    await flush();
    const token = 'f'.repeat(64);
    mocks.installApp.mockRejectedValueOnce(
      `unverified-asset-required: fixture\ninstall-asset:"atlas.zip"\ninstall-approval:${token}`,
    );
    await act(async () => {
      await rendered.result.current.handleApplyUpdate('acme/atlas');
    });
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('install_confirm.unverified_source'), 'error');
    const toast = JSON.stringify(deps.showToast.mock.calls);
    expect(toast).not.toContain(token);
    expect(toast).not.toContain('install-approval');
    expect(toast).not.toContain('unverified-asset-required');
    expect(mocks.installApp).toHaveBeenCalledTimes(1);
  });

  it('跳过指定版本：写后剔除该更新项并重读规则', async () => {
    const { rendered } = renderUpdates([makeUpdate('acme/atlas')], 'query-x');
    await flush();
    await act(async () => {
      await rendered.result.current.handleSkipVersion('acme/atlas', '2.0.0');
    });
    expect(mocks.setAppSkipVersion).toHaveBeenCalledWith('acme/atlas', '2.0.0');
    expect(rendered.result.current.updates).toEqual([]);
    expect(mocks.getUpdateRules).toHaveBeenCalled();
  });

  it('清除跳过后本地重算同版本重构建提醒', async () => {
    const { rendered } = renderUpdates([makeUpdate('acme/atlas')]);
    await flush();
    const rebuilt = makeUpdate('acme/atlas', { current_version: '2.0.0', latest_version: '2.0.0' });
    mocks.checkForUpdates.mockResolvedValue({ items: [rebuilt], unconfirmed: 0, rate_limited: false });
    await act(async () => {
      await rendered.result.current.handleClearRuleSkip('acme/atlas');
    });
    expect(mocks.setAppSkipVersion).toHaveBeenCalledWith('acme/atlas', null);
    expect(mocks.checkForUpdates).toHaveBeenCalledWith(false, true);
    expect(rendered.result.current.updates).toEqual([rebuilt]);
  });

  it('无更新判定行时解冻仍显示共享发布和本地日志', async () => {
    const { rendered } = renderUpdates();
    await flush();
    const item = makeUpdate('acme/atlas', { changelog: 'local notes' });
    mocks.checkForUpdates.mockResolvedValue({ items: [item], unconfirmed: 0, rate_limited: false });
    await act(async () => { await rendered.result.current.handleToggleRuleFrozen('acme/atlas', false); });
    expect(mocks.checkForUpdates).toHaveBeenCalledWith(false, true);
    expect(rendered.result.current.updates).toEqual([item]);
  });

  it('toggle 冻结/隐藏：按入参写', async () => {
    const { rendered } = renderUpdates();
    await flush();
    mocks.checkForUpdates.mockResolvedValue({ items: [], unconfirmed: 0, rate_limited: false });
    await act(async () => {
      await rendered.result.current.handleToggleRuleFrozen('acme/atlas', true);
    });
    expect(mocks.setAppFrozen).toHaveBeenCalledWith('acme/atlas', true);
    await act(async () => {
      await rendered.result.current.handleToggleRuleHidden('acme/atlas', false);
    });
    expect(mocks.setAppHidden).toHaveBeenCalledWith('acme/atlas', false);
  });
});

describe('useUpdatesState：批量升级与手动检查', () => {
  it('混合成败：失败者保留，partial warning', async () => {
    const a = makeUpdate('acme/atlas');
    const b = makeUpdate('beta/bravo');
    const { rendered, deps } = renderUpdates([a, b]);
    await flush();
    mocks.installApp.mockResolvedValueOnce(makeInstalled('acme/atlas')).mockRejectedValueOnce(new Error('x'));

    await act(async () => {
      await rendered.result.current.handleBatchUpdateAll();
    });

    expect(mocks.installApp).toHaveBeenCalledTimes(2);
    expect(rendered.result.current.updates).toEqual([b]);
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('toast.batch_update_partial'), 'warning');
  });

  it('targets 之外的更新项既不安装也不剔除', async () => {
    const a = makeUpdate('acme/atlas');
    const b = makeUpdate('beta/bravo');
    const { rendered } = renderUpdates([a, b]);
    await flush();
    mocks.installApp.mockResolvedValue(makeInstalled('acme/atlas'));
    await act(async () => {
      await rendered.result.current.handleBatchUpdateAll([a]);
    });
    expect(mocks.installApp).toHaveBeenCalledTimes(1);
    expect(mocks.installApp).toHaveBeenCalledWith('acme/atlas', { mode: 'update', expectedVersion: a.latest_version });
    expect(rendered.result.current.updates).toEqual([b]);
  });

  it('force 检查后优先读 DB 快照；隐藏规则不计入提示数；支持 countVisibleUpdatable', async () => {
    const { rendered, deps } = renderUpdates();
    await flush();
    const visible = makeUpdate('acme/atlas');
    const hidden = makeUpdate('Yetone/Magpie');
    mocks.checkForUpdates.mockResolvedValue({ items: [makeUpdate('net/only')], unconfirmed: 0, rate_limited: false });
    mocks.getCachedUpdates.mockResolvedValue([visible, hidden]);
    mocks.getUpdateRules.mockResolvedValueOnce([
      { app_id: 'yetone/magpie', skipped_version: null, is_frozen: false, is_hidden: true, updated_at: 1 } as UpdateRule,
    ]);

    await act(async () => {
      await rendered.result.current.handleCheckUpdates();
    });

    expect(mocks.checkForUpdates).toHaveBeenCalledWith(true);
    expect(rendered.result.current.updates).toEqual([visible, hidden]);
    expect(deps.showToast).toHaveBeenCalledWith('toast.updates_found {"count":1}', 'info');
    expect(rendered.result.current.isCheckingUpdates).toBe(false);
    expect(rendered.result.current.updateProgressStore.getSnapshot()).toBeNull();

    const customCounter = vi.fn(() => 2);
    mocks.getCachedUpdates.mockResolvedValue([visible]);
    await act(async () => {
      await rendered.result.current.handleCheckUpdates(customCounter);
    });
    expect(customCounter).toHaveBeenCalled();
    expect(deps.showToast).toHaveBeenCalledWith('toast.updates_found {"count":2}', 'info');
  });

  it('账号切换后忽略在途的旧部分结果', async () => {
    const { rendered, deps } = renderUpdates();
    await flush();
    let finish!: (report: Awaited<ReturnType<typeof mocks.checkForUpdates>>) => void;
    mocks.checkForUpdates.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    const current = makeUpdate('org/public');
    mocks.getCachedUpdates.mockResolvedValue([current]);
    await act(async () => {
      const request = rendered.result.current.handleCheckUpdates();
      window.dispatchEvent(new CustomEvent('yezi:oauth-changed'));
      finish({ items: [makeUpdate('org/private')], unconfirmed: 1, rate_limited: false });
      await request;
    });
    expect(rendered.result.current.updates).toEqual([current]);
    expect(deps.showToast).not.toHaveBeenCalled();
  });

  it.each([true, false])('部分检查失败时保留快照并提示未确认数量，限流 %s', async (limited) => {
    const { rendered, deps } = renderUpdates();
    await flush();
    const items = [makeUpdate('acme/retained'), makeUpdate('acme/fresh')];
    mocks.checkForUpdates.mockResolvedValue({ items, unconfirmed: 2, rate_limited: limited });
    mocks.getCachedUpdates.mockClear().mockRejectedValue(new Error('no db'));
    await act(async () => { await rendered.result.current.handleCheckUpdates(); });
    expect(rendered.result.current.updates).toEqual(items);
    expect(mocks.getCachedUpdates).not.toHaveBeenCalled();
    expect(deps.showToast).toHaveBeenCalledWith(
      `toast.check_${limited ? 'limited' : 'partial'} {"count":2}`, 'warning',
    );
    expect(deps.showToast).not.toHaveBeenCalledWith('toast.all_latest', 'success');
  });

  it('空结果 all_latest；快照缺席回退网络回包；检查失败 finally 复位进度', async () => {
    const { rendered, deps } = renderUpdates();
    await flush();
    mocks.checkForUpdates.mockResolvedValue({ items: [], unconfirmed: 0, rate_limited: false });
    mocks.getCachedUpdates.mockResolvedValue([]);
    await act(async () => {
      await rendered.result.current.handleCheckUpdates();
    });
    expect(deps.showToast).toHaveBeenCalledWith(expect.any(String), 'success');

    mocks.checkForUpdates.mockResolvedValue({ items: [makeUpdate('net/fallback')], unconfirmed: 0, rate_limited: false });
    mocks.getCachedUpdates.mockRejectedValue(new Error('no db'));
    await act(async () => {
      await rendered.result.current.handleCheckUpdates();
    });
    expect(rendered.result.current.updates).toEqual([makeUpdate('net/fallback')]);

    mocks.checkForUpdates.mockRejectedValue(new Error('offline'));
    await act(async () => {
      await rendered.result.current.handleCheckUpdates();
    });
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('toast.check_failed'), 'error');
    expect(rendered.result.current.isCheckingUpdates).toBe(false);
    expect(rendered.result.current.updateProgressStore.getSnapshot()).toBeNull();
  });
});

describe('useUpdatesState：大小写归一与隐藏目录同步', () => {
  it('单项更新 & 跳过版本大小写不敏感剔除', async () => {
    const { rendered, deps } = renderUpdates([makeUpdate('owner/repo'), makeUpdate('beta/bravo')]);
    await flush();
    mocks.installApp.mockResolvedValue(makeInstalled('Owner/Repo'));
    await act(async () => {
      await rendered.result.current.handleApplyUpdate('Owner/Repo');
    });
    const installedUpdater = deps.setInstalledApps.mock.calls[0][0] as (p: InstalledApp[]) => InstalledApp[];
    expect(installedUpdater([makeInstalled('owner/repo')]).map((a) => a.app_id)).toEqual(['Owner/Repo']);
    expect(rendered.result.current.updates).toEqual([makeUpdate('beta/bravo')]);
  });

  it('空/非空搜索词隐藏规则同步 fullCatalogApps 与 apps', async () => {
    const full = [{ id: 'acme/atlas' }, { id: 'videolan/vlc' }];
    const hits = [{ id: 'videolan/vlc' }];
    mocks.searchApps.mockImplementation(async (q: string) => (q === '' ? full : hits));

    const { rendered, deps } = renderUpdates([], '');
    await flush();
    await act(async () => {
      await rendered.result.current.handleToggleRuleHidden('acme/atlas', true);
    });
    expect(mocks.searchApps).toHaveBeenCalledWith('');
    expect(deps.setFullCatalogApps).toHaveBeenCalledWith(full);
    expect(deps.setApps).toHaveBeenCalledWith(full);

    rendered.rerender({ q: 'vlc', view: 'home' });
    await act(async () => {
      await rendered.result.current.handleToggleRuleHidden('acme/atlas', true);
    });
    expect(deps.setFullCatalogApps).toHaveBeenCalledWith(full);
    expect(deps.setApps).toHaveBeenCalledWith(hits);
  });

  it('规则变更 IPC 成功返回 true，失败时捕获异常、弹 error toast 并返回 false', async () => {
    const { rendered, deps } = renderUpdates([makeUpdate('acme/atlas')]);
    await flush();
    await act(async () => {
      await expect(rendered.result.current.handleSkipVersion('acme/atlas', '2.0.0')).resolves.toBe(true);
    });

    mocks.setAppSkipVersion.mockRejectedValueOnce(new Error('skip fail'));
    mocks.setAppSkipVersion.mockRejectedValueOnce(new Error('clear fail'));
    mocks.setAppFrozen.mockRejectedValueOnce(new Error('freeze fail'));
    mocks.setAppHidden.mockRejectedValueOnce(new Error('hide fail'));

    await act(async () => {
      await expect(rendered.result.current.handleSkipVersion('acme/atlas', '2.0.0')).resolves.toBe(false);
      await expect(rendered.result.current.handleClearRuleSkip('acme/atlas')).resolves.toBe(false);
      await expect(rendered.result.current.handleToggleRuleFrozen('acme/atlas', true)).resolves.toBe(false);
      await expect(rendered.result.current.handleToggleRuleHidden('acme/atlas', true)).resolves.toBe(false);
    });

    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('skip fail'), 'error');
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('clear fail'), 'error');
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('freeze fail'), 'error');
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('hide fail'), 'error');
  });

  it('传 silentToast 与 rethrowOnError 时静默抑制 Toast 并向上抛出异常给弹窗处理', async () => {
    const { rendered, deps } = renderUpdates([makeUpdate('acme/atlas')]);
    await flush();
    deps.showToast.mockClear();

    await act(async () => {
      await expect(
        rendered.result.current.handleSkipVersion('acme/atlas', '2.0.0', {
          silentToast: true,
          rethrowOnError: true,
        }),
      ).resolves.toBe(true);
    });
    expect(deps.showToast).not.toHaveBeenCalled();

    mocks.setAppFrozen.mockRejectedValueOnce(new Error('freeze modal fail'));
    await act(async () => {
      await expect(
        rendered.result.current.handleToggleRuleFrozen('acme/atlas', true, {
          silentToast: true,
          rethrowOnError: true,
        }),
      ).rejects.toThrow('freeze modal fail');
    });
    expect(deps.showToast).not.toHaveBeenCalled();
  });

  it('流式发现更新与手动检查完成后派发 yezi:detail-cache-invalidate 驱逐旧详情缓存', async () => {
    const { rendered } = renderUpdates();
    await flush();
    const events: string[][] = [];
    const listener = (e: Event) => {
      const ids = (e as CustomEvent<{ ids?: string[] }>).detail?.ids ?? [];
      events.push(ids);
    };
    window.addEventListener('yezi:detail-cache-invalidate', listener);
    try {
      act(() => {
        subs.updateItemFound.emit(makeUpdate('acme/atlas', { latest_version: 'v0.2.3' }));
      });
      expect(events).toContainEqual(['acme/atlas']);

      events.length = 0;
      mocks.checkForUpdates.mockResolvedValue({ items: [makeUpdate('acme/atlas', { latest_version: 'v0.2.3' })], unconfirmed: 0, rate_limited: false });
      mocks.getCachedUpdates.mockResolvedValue([
        makeUpdate('acme/atlas', { latest_version: 'v0.2.3' }),
        makeUpdate('beta/bravo', { latest_version: 'v2.0.0' }),
      ]);
      await act(async () => {
        await rendered.result.current.handleCheckUpdates();
      });
      expect(events).toContainEqual(['acme/atlas', 'beta/bravo']);
    } finally {
      window.removeEventListener('yezi:detail-cache-invalidate', listener);
    }
  });
});

it('counts a changed target as skipped and continues the remaining batch', async () => {
  const items = [makeUpdate('acme/tool'), makeUpdate('other/tool')];
  const { rendered, deps } = renderUpdates(items);
  await flush();
  mocks.installApp.mockRejectedValueOnce({ kind: 'release_changed' }).mockResolvedValueOnce(makeInstalled('other/tool'));
  await act(async () => { await rendered.result.current.handleBatchUpdateAll(items); });
  expect(mocks.installApp).toHaveBeenCalledTimes(2);
  expect(deps.showToast).toHaveBeenCalledWith('toast.batch_update_partial {"success":1,"failed":0,"skipped":1}', 'warning');
});

it('catalog sync invalidates old rows, pending checks, late streams and open batch targets', async () => {
  const old = makeUpdate('acme/tool', {release_target: {app_id:'acme/tool', repo:'old/builds', id:'R1', tag:'2.0.0'}});
  const next = makeUpdate('acme/tool', {release_target: {...old.release_target!, repo:'new/builds', id:'R2'}});
  const { rendered } = renderUpdates([old]);
  await flush();
  let finish!: () => void;
  mocks.checkForUpdates.mockImplementationOnce(() => new Promise(resolve => {
    finish = () => resolve({items:[old], unconfirmed:1, rate_limited:false});
  }));
  let pending!: Promise<void>;
  act(() => { pending = rendered.result.current.handleCheckUpdates(); });
  mocks.getCachedUpdates.mockResolvedValue([]);
  await act(async () => { window.dispatchEvent(new Event('yezi:catalog-synced')); });
  await act(async () => { subs.updateItemFound.emit(old); finish(); await pending; });
  expect(rendered.result.current.updates).toHaveLength(0);
  await act(async () => { await rendered.result.current.handleApplyUpdate(old.app_id); });
  mocks.getCachedUpdates.mockResolvedValue([next]);
  await act(async () => { subs.updateCheckFinished.emit(null); });
  expect(rendered.result.current.updates).toEqual([next]);
  await act(async () => { await rendered.result.current.handleBatchUpdateAll([old]); });
  expect(mocks.installApp).not.toHaveBeenCalled();
});
