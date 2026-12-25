/** 测试 `useCustomApps` 的写盘重拉序列与错误传播语义。 */
import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { DraftEntryWire } from '../../services/custom';

const mocks = vi.hoisted(() => ({
  listCustomApps: vi.fn(async (): Promise<unknown[]> => []),
  saveCustomApp: vi.fn(async () => {}),
  draftFromRepo: vi.fn(),
  deleteCustomApp: vi.fn(async () => true),
  markCustomSubmitted: vi.fn(async (): Promise<DraftEntryWire> => ({
    id: 'acme/atlas', status: 'submitted', created_at: 0, updated_at: 0, archived: false,
    item: { id: 'acme/atlas', owner: 'acme', repo: 'atlas', platforms: ['windows'] } as DraftEntryWire['item'],
  })),
  collectLocalApp: vi.fn(async (): Promise<DraftEntryWire> => { throw new Error("missing fixture"); }),
  withdrawSubmitted: vi.fn<() => Promise<DraftEntryWire>>(),
  revertCollectedApp: vi.fn<() => Promise<DraftEntryWire>>(),
  getLicenseAllowlist: vi.fn(async (): Promise<{ enabled: boolean; allowed: string[] }> => ({
    enabled: true,
    allowed: ['MIT'],
  })),
  getCustomAppPrUrl: vi.fn(async (id: string) => `https://example.com/issues/new?title=${id}`),
  getCustomAppPrPayload: vi.fn(async (id: string) => JSON.stringify({ id })),
}));

vi.mock('../../services/api', async () => {
  const actual = await vi.importActual<typeof import('../../services/api')>('../../services/api');
  const table: Record<string, unknown> = {
    listCustomApps: mocks.listCustomApps,
    saveCustomApp: mocks.saveCustomApp,
    draftFromRepo: mocks.draftFromRepo,
    deleteCustomApp: mocks.deleteCustomApp,
    markCustomSubmitted: mocks.markCustomSubmitted,
    collectLocalApp: mocks.collectLocalApp,
    withdrawSubmitted: mocks.withdrawSubmitted,
    revertCollectedApp: mocks.revertCollectedApp,
    getLicenseAllowlist: mocks.getLicenseAllowlist,
    getCustomAppPrUrl: mocks.getCustomAppPrUrl,
    getCustomAppPrPayload: mocks.getCustomAppPrPayload,
  };
  return {
    ...actual,
    tauriApi: new Proxy(actual.tauriApi, {
      get: (target, prop) =>
        typeof prop === 'string' && prop in table
          ? table[prop]
          : (target as Record<string | symbol, unknown>)[prop],
    }),
  };
});

import { useCustomApps } from './useCustomApps';

function renderCustomApps() {
  const rendered = renderHook(() => useCustomApps());
  return { rendered, deps: { showToast: vi.fn() } };
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.listCustomApps.mockResolvedValue([]);
  mocks.getLicenseAllowlist.mockResolvedValue({ enabled: true, allowed: ['MIT'] });
  const collected: DraftEntryWire = {
    id: 'acme/atlas', status: 'collected', created_at: 0, updated_at: 0, archived: false,
    item: { id: 'acme/atlas', owner: 'acme', repo: 'atlas', platforms: ['windows'] } as DraftEntryWire['item'],
  };
  mocks.collectLocalApp.mockResolvedValue(collected);
  mocks.withdrawSubmitted.mockResolvedValue(collected);
  mocks.revertCollectedApp.mockResolvedValue({ ...collected, status: 'draft' });
  mocks.saveCustomApp.mockResolvedValue(undefined);
  mocks.deleteCustomApp.mockResolvedValue(true);
});

describe('useCustomApps：写入—重拉序列', () => {
  it('成功后重拉一次（挂载拉取之外）', async () => {
    const { rendered, deps } = renderCustomApps();
    await waitFor(() => expect(mocks.listCustomApps).toHaveBeenCalledTimes(1));

    await act(async () => {
      await rendered.result.current.handleDeleteCustomApp('acme/atlas', 'version');
    });

    expect(mocks.deleteCustomApp).toHaveBeenCalledWith('acme/atlas', 'version');
    expect(mocks.listCustomApps).toHaveBeenCalledTimes(2);
    expect(deps.showToast).not.toHaveBeenCalled();
  });

  it('删除令牌过期时重拉列表，不自动重试删除', async () => {
    const { rendered } = renderCustomApps();
    await waitFor(() => expect(mocks.listCustomApps).toHaveBeenCalledTimes(1));
    mocks.deleteCustomApp.mockResolvedValueOnce(false);
    await act(async () => {
      await expect(rendered.result.current.handleDeleteCustomApp('acme/atlas', 'old')).rejects.toThrow();
    });
    expect(mocks.deleteCustomApp).toHaveBeenCalledTimes(1);
    expect(mocks.listCustomApps).toHaveBeenCalledTimes(2);
  });

  it('写入失败：错误向上抛出且不重拉（不静默刷新）', async () => {
    const { rendered, deps } = renderCustomApps();
    await waitFor(() => expect(mocks.listCustomApps).toHaveBeenCalledTimes(1));
    mocks.deleteCustomApp.mockRejectedValueOnce(new Error('disk full'));

    await act(async () => {
      await expect(rendered.result.current.handleDeleteCustomApp('acme/atlas', 'version')).rejects.toThrow(
        'disk full',
      );
    });

    expect(mocks.listCustomApps).toHaveBeenCalledTimes(1);
    expect(deps.showToast).not.toHaveBeenCalled();
  });

  it('revert 失败：错误向上抛出、由视图层统一提示，且不重拉', async () => {
    const { rendered, deps } = renderCustomApps();
    await waitFor(() => expect(mocks.listCustomApps).toHaveBeenCalledTimes(1));
    mocks.revertCollectedApp.mockRejectedValueOnce(new Error('db locked'));

    await act(async () => {
      await expect(
        rendered.result.current.handleRevertCollectedApp('acme/atlas'),
      ).rejects.toThrow('db locked');
    });

    // 提示只在视图层出一份，hook 不重复 toast。
    expect(deps.showToast).not.toHaveBeenCalled();
    expect(mocks.listCustomApps).toHaveBeenCalledTimes(1);
  });
});

type CustomAppsHook = ReturnType<typeof useCustomApps>;

describe('useCustomApps：落盘后目录同步广播', () => {
  it.each<[string, (h: CustomAppsHook) => Promise<unknown>]>([
    ['handleRevertCollectedApp', (h) => h.handleRevertCollectedApp('acme/atlas')],
    ['handleDeleteCustomApp', (h) => h.handleDeleteCustomApp('acme/atlas', 'version')],
    ['handleCollectLocalApp', (h) => h.handleCollectLocalApp('acme/atlas')],
    ['handleWithdrawSubmitted', (h) => h.handleWithdrawSubmitted('acme/atlas')],
    [
      'handleMarkCustomSubmitted',
      (h) => h.handleMarkCustomSubmitted('acme/atlas', 'https://github.com/acme/atlas/pull/1'),
    ],
  ])('%s 重拉完成后派发 yezi:catalog-synced', async (_name, run) => {
    const { rendered } = renderCustomApps();
    await waitFor(() => expect(mocks.listCustomApps).toHaveBeenCalledTimes(1));
    let reloadsAtSync = -1;
    const synced = vi.fn(() => {
      reloadsAtSync = mocks.listCustomApps.mock.calls.length;
    });
    window.addEventListener('yezi:catalog-synced', synced);
    try {
      await act(async () => {
        await run(rendered.result.current);
      });
    } finally {
      window.removeEventListener('yezi:catalog-synced', synced);
    }
    expect(synced).toHaveBeenCalledTimes(1);
    // 广播时重拉已完成：订阅方据此刷新的目录与 customApps 同代。
    expect(reloadsAtSync).toBe(2);
  });

  it('按仓库地址建好的草稿立即进入列表，其余结果原样返回且不重拉', async () => {
    const { rendered } = renderCustomApps();
    await waitFor(() => expect(mocks.listCustomApps).toHaveBeenCalledTimes(1));
    mocks.draftFromRepo.mockResolvedValueOnce({ status: 'cataloged', id: 'acme/atlas' });
    await expect(rendered.result.current.handleDraftFromRepo('acme/atlas'))
      .resolves.toEqual({ status: 'cataloged', id: 'acme/atlas' });
    expect(mocks.listCustomApps).toHaveBeenCalledTimes(1);

    const offline = new Error('offline');
    mocks.listCustomApps.mockRejectedValueOnce(offline);
    mocks.draftFromRepo.mockResolvedValueOnce({
      status: 'created',
      entry: {
        id: 'acme/tool', status: 'draft', created_at: 0, updated_at: 0, archived: false,
        item: { id: 'acme/tool', owner: 'acme', repo: 'tool', platforms: ['windows'] },
      },
    });
    await act(async () => {
      expect(await rendered.result.current.handleDraftFromRepo('acme/tool')).toMatchObject({
        status: 'created', entry: { id: 'acme/tool' }, refreshFailure: { error: offline },
      });
    });
    expect(rendered.result.current.customAppEntries?.map((e) => e.id)).toEqual(['acme/tool']);
  });

  it('写入失败不广播目录同步', async () => {
    const { rendered } = renderCustomApps();
    await waitFor(() => expect(mocks.listCustomApps).toHaveBeenCalledTimes(1));
    mocks.deleteCustomApp.mockRejectedValueOnce(new Error('nope'));
    const synced = vi.fn();
    window.addEventListener('yezi:catalog-synced', synced);
    try {
      await act(async () => {
        await expect(rendered.result.current.handleDeleteCustomApp('acme/atlas', 'version')).rejects.toThrow(
          'nope',
        );
      });
    } finally {
      window.removeEventListener('yezi:catalog-synced', synced);
    }
    expect(synced).not.toHaveBeenCalled();
  });
});

describe('useCustomApps：移入抑制集 customIds', () => {
  it('合并后端草稿 id（含 owner/repo 别名）与变更事件携带的乐观移入 id', async () => {
    mocks.listCustomApps.mockResolvedValue([
      {
        id: 'acme/atlas',
        item: { id: 'acme/atlas', owner: 'Acme', repo: 'Atlas', platforms: [] },
        status: 'draft',
        pr_url: null,
        created_at: 0,
        updated_at: 0,
        archived: false,
      },
    ]);
    const { rendered } = renderCustomApps();
    await waitFor(() => expect(rendered.result.current.customIds.has('acme/atlas')).toBe(true));
    expect(rendered.result.current.customIds.has('moved/one')).toBe(false);

    const reloadsBefore = mocks.listCustomApps.mock.calls.length;
    act(() => {
      window.dispatchEvent(new CustomEvent('yezi:custom-apps-changed', { detail: { id: 'Moved/One' } }));
    });
    // 乐观集即刻生效，不等后端往返；事件同时触发重拉
    expect(rendered.result.current.customIds.has('moved/one')).toBe(true);
    await waitFor(() => expect(mocks.listCustomApps.mock.calls.length).toBeGreaterThan(reloadsBefore));
  });

  it('删除草稿后 reloadCustomApps 清理 movedInIds，移入收录入口恢复可用', async () => {
    const draftWire = {
      id: 'moved/one',
      item: { id: 'moved/one', owner: 'Moved', repo: 'One', platforms: [] },
      status: 'draft',
      pr_url: null,
      created_at: 0,
      updated_at: 0,
      archived: false,
    };
    mocks.listCustomApps.mockResolvedValue([]);
    const { rendered } = renderCustomApps();
    await waitFor(() => expect(rendered.result.current.customApps).toEqual([]));

    // 移入草稿：事件携带 detail.id 触发乐观移入，后端返回包含该草稿的列表
    mocks.listCustomApps.mockResolvedValue([draftWire]);
    act(() => {
      window.dispatchEvent(new CustomEvent('yezi:custom-apps-changed', { detail: { id: 'Moved/One' } }));
    });
    expect(rendered.result.current.customIds.has('moved/one')).toBe(true);
    await waitFor(() => expect(rendered.result.current.customApps).toHaveLength(1));
    expect(rendered.result.current.customIds.has('moved/one')).toBe(true);

    // 删除该草稿：reloadCustomApps 返回空列表并清理 movedInIds，customIds 不再永久残留
    mocks.listCustomApps.mockResolvedValue([]);
    await act(async () => {
      await rendered.result.current.handleDeleteCustomApp('moved/one', 'version');
    });
    expect(rendered.result.current.customIds.has('moved/one')).toBe(false);
  });
});

describe('useCustomApps：协议白名单单飞查询', () => {
  it('并发调用共用一次请求，成功结果被缓存', async () => {
    const { rendered } = renderCustomApps();
    const [a, b] = await Promise.all([
      rendered.result.current.loadLicenseGate(),
      rendered.result.current.loadLicenseGate(),
    ]);
    expect(a).toEqual({ enabled: true, allowed: ['MIT'] });
    expect(b).toBe(a);
    await rendered.result.current.loadLicenseGate();
    expect(mocks.getLicenseAllowlist).toHaveBeenCalledTimes(1);
  });

  it('失败或门禁开但空名单时 fail-closed 返回 null，下次重试', async () => {
    const { rendered } = renderCustomApps();
    mocks.getLicenseAllowlist.mockRejectedValueOnce(new Error('offline'));
    expect(await rendered.result.current.loadLicenseGate()).toBeNull();
    mocks.getLicenseAllowlist.mockResolvedValueOnce({ enabled: true, allowed: [] });
    expect(await rendered.result.current.loadLicenseGate()).toBeNull();
    expect(await rendered.result.current.loadLicenseGate()).toEqual({ enabled: true, allowed: ['MIT'] });
    expect(mocks.getLicenseAllowlist).toHaveBeenCalledTimes(3);
  });
});

describe('useCustomApps：Issue 预填获取', () => {
  it('桌面端经 tauriApi 获取，演示站缺席', async () => {
    const desktop = renderHook(() => useCustomApps({ demoMode: false }));
    expect(await desktop.result.current.getPrUrl?.('acme/atlas')).toContain('acme/atlas');
    expect(await desktop.result.current.getPrPayload?.('acme/atlas')).toBe('{"id":"acme/atlas"}');

    const demo = renderHook(() => useCustomApps({ demoMode: true }));
    expect(demo.result.current.getPrUrl).toBeUndefined();
    expect(demo.result.current.getPrPayload).toBeUndefined();
  });
});
