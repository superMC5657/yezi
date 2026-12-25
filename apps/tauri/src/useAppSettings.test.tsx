/** 测试 `useAppSettings` 的乐观更新回滚、镜像钳制与快照合并逻辑。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import * as client from './services/api/client';

const listenClose = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({ onCloseRequested: listenClose }),
}));

const saveSettingMock = vi.fn(async () => true);
const syncCatalogMock = vi.fn(async () => ({ updated: true, count: 0, message: '' }));
const switchMirrorMock = vi.fn(async () => true);

vi.mock('./services/api', async () => {
  const actual = await vi.importActual<typeof import('./services/api')>('./services/api');
  return {
    ...actual,
    tauriApi: new Proxy(actual.tauriApi, {
      get: (target, prop) => {
        if (prop === 'saveSetting') return saveSettingMock;
        if (prop === 'syncCatalog') return syncCatalogMock;
        if (prop === 'switchMirror') return switchMirrorMock;
        return (target as Record<string | symbol, unknown>)[prop];
      },
    }),
  };
});

import { useAppSettings } from './useAppSettings';
import i18n, { changeUiLanguage } from './i18n';
import { DEFAULT_SETTINGS } from './services/api';
import type { AppSettings } from './types';

interface CapturedToast {
  text: string;
  type: string;
}

let toasts: CapturedToast[] = [];
let toastListener: ((e: Event) => void) | null = null;

function captureToasts(): void {
  toasts = [];
  toastListener = (e: Event) => {
    toasts.push((e as CustomEvent).detail as CapturedToast);
  };
  window.addEventListener('yezi:toast', toastListener);
}

beforeEach(() => {
  saveSettingMock.mockClear().mockResolvedValue(true);
  syncCatalogMock.mockClear();
  switchMirrorMock.mockClear().mockResolvedValue(true);
  captureToasts();
});

afterEach(() => {
  if (toastListener) window.removeEventListener('yezi:toast', toastListener);
  toastListener = null;
});

describe('useAppSettings 持久化', () => {
  it('后一次语言写入失败时，选项和界面都恢复到已落库的语言', async () => {
    const initial = i18n.language;
    await changeUiLanguage('zh-CN');
    const { result, unmount } = renderHook(() => useAppSettings());
    try {
      let release!: () => void;
      saveSettingMock
        .mockImplementationOnce(() => new Promise(resolve => { release = () => resolve(true); }))
        .mockRejectedValueOnce(new Error('disk full'));
      await act(async () => {
        const first = result.current.handleUpdateSetting('language', 'en-US');
        const last = result.current.handleUpdateSetting('language', 'zh-CN');
        release();
        await Promise.all([first, last]);
      });
      expect(result.current.settings.language).toBe('en-US');
      expect(i18n.language).toBe('en-US');
      expect(document.documentElement.lang).toBe('en-US');
    } finally {
      unmount();
      await changeUiLanguage(initial);
    }
  });

  it('关窗时未响应的写入不会无限阻塞', async () => {
    const native = vi.spyOn(client, 'isTauri', 'get').mockReturnValue(true);
    listenClose.mockClear().mockResolvedValue(vi.fn());
    const { result, unmount } = renderHook(() => useAppSettings());
    try {
      await waitFor(() => expect(listenClose).toHaveBeenCalled());
      vi.useFakeTimers();
      saveSettingMock.mockImplementationOnce(() => new Promise(() => {}));
      act(() => { void result.current.handleUpdateSetting('shared_dir', 'D:/pending'); });
      const closing = listenClose.mock.calls[0][0]({});
      await vi.advanceTimersByTimeAsync(4000);
      await expect(closing).resolves.toBeUndefined();
    } finally {
      vi.useRealTimers();
      unmount();
      native.mockRestore();
      listenClose.mockClear();
    }
  });

  it('原生关闭请求等待同键队列的最后一笔写回', async () => {
    const native = vi.spyOn(client, 'isTauri', 'get').mockReturnValue(true);
    const off = vi.fn();
    listenClose.mockResolvedValue(off);
    const { result, unmount } = renderHook(() => useAppSettings());
    try {
      await waitFor(() => expect(listenClose).toHaveBeenCalled());
      let release!: () => void;
      let finish!: () => void;
      saveSettingMock
        .mockImplementationOnce(() => new Promise(resolve => { release = () => resolve(true); }))
        .mockImplementationOnce(() => new Promise(resolve => { finish = () => resolve(true); }));
      act(() => {
        void result.current.handleUpdateSetting('shared_dir', 'D:/one');
        void result.current.handleUpdateSetting('shared_dir', 'D:/two');
      });
      let closed = false;
      const closing = Promise.resolve(listenClose.mock.calls[0][0]({ preventDefault: vi.fn() }))
        .then(() => { closed = true; });
      await Promise.resolve();
      expect(closed).toBe(false);
      await act(async () => { release(); });
      expect(saveSettingMock).toHaveBeenLastCalledWith('shared_dir', 'D:/two');
      expect(closed).toBe(false);
      await act(async () => { finish(); await closing; });
      expect(closed).toBe(true);
    } finally {
      unmount();
      native.mockRestore();
    }
    expect(off).toHaveBeenCalled();
  });

  it("快照合并保留 '0' 实时校验挡位，不再吞成默认 60", () => {
    const { result } = renderHook(() => useAppSettings());
    act(() => {
      result.current.applyPersistedSettings({ detail_cache_ttl_minutes: '0' });
    });
    expect(result.current.settings.detail_cache_ttl_minutes).toBe(0);
  });

  it("快照合并垃圾值仍回默认（NaN 防护不回退）", () => {
    const { result } = renderHook(() => useAppSettings());
    act(() => {
      result.current.applyPersistedSettings({ detail_cache_ttl_minutes: 'abc' });
    });
    expect(result.current.settings.detail_cache_ttl_minutes).toBe(
      DEFAULT_SETTINGS.detail_cache_ttl_minutes,
    );
  });

  it('成功保存合法挡位 0：落库透传 0，state 保持 0', async () => {
    const { result } = renderHook(() => useAppSettings());
    await act(async () => {
      await result.current.handleUpdateSetting('detail_cache_ttl_minutes', 0);
    });
    expect(saveSettingMock).toHaveBeenCalledWith('detail_cache_ttl_minutes', '0');
    expect(result.current.settings.detail_cache_ttl_minutes).toBe(0);
    expect(toasts).toHaveLength(0);
  });

  it('成功保存非法挡位 30：按后端归一口径回写为默认 60', async () => {
    const { result } = renderHook(() => useAppSettings());
    await act(async () => {
      await result.current.handleUpdateSetting('detail_cache_ttl_minutes', 30);
    });
    expect(saveSettingMock).toHaveBeenCalledWith('detail_cache_ttl_minutes', '30');
    expect(result.current.settings.detail_cache_ttl_minutes).toBe(
      DEFAULT_SETTINGS.detail_cache_ttl_minutes,
    );
  });

  it('成功保存非法通知频率：归一回写 daily', async () => {
    const { result } = renderHook(() => useAppSettings());
    await act(async () => {
      await result.current.handleUpdateSetting(
        'watch_notify_frequency',
        'hourly' as unknown as AppSettings['watch_notify_frequency'],
      );
    });
    expect(result.current.settings.watch_notify_frequency).toBe('daily');
  });

  it('持久化失败：回滚乐观值 + error toast，不再 unhandled rejection', async () => {
    saveSettingMock.mockRejectedValueOnce(new Error('db locked'));
    const { result } = renderHook(() => useAppSettings());
    await act(async () => {
      await result.current.handleUpdateSetting('detail_cache_ttl_minutes', 0);
    });
    expect(result.current.settings.detail_cache_ttl_minutes).toBe(
      DEFAULT_SETTINGS.detail_cache_ttl_minutes,
    );
    expect(toasts).toHaveLength(1);
    expect(toasts[0].type).toBe('error');
    expect(toasts[0].text).toContain('db locked');
  });

  it('同键两笔在途写：前一笔失败不回滚后一笔的值', async () => {
    let rejectFirst: (e: Error) => void = () => {};
    saveSettingMock
      .mockImplementationOnce(
        () => new Promise<boolean>((_, reject) => {
          rejectFirst = reject;
        }),
      )
      .mockResolvedValueOnce(true);
    const { result } = renderHook(() => useAppSettings());
    let first: Promise<void> = Promise.resolve();
    let second: Promise<void> = Promise.resolve();
    await act(async () => {
      first = result.current.handleUpdateSetting('detail_cache_ttl_minutes', 10);
      second = result.current.handleUpdateSetting('detail_cache_ttl_minutes', 360);
      rejectFirst(new Error('db locked'));
      await Promise.allSettled([first, second]);
    });
    expect(result.current.settings.detail_cache_ttl_minutes).toBe(360);
  });

  it.each([
    [true, true, 'D:/ab'],
    [true, false, 'D:/a'],
    [false, false, 'D:/initial'],
    [false, true, 'D:/ab'],
  ] as const)('同键目录按输入顺序写入，结果 %s / %s 时显示 %s', async (ok1, ok2, expected) => {
    const { result } = renderHook(() => useAppSettings());
    act(() => result.current.applyPersistedSettings({ shared_dir: 'D:/initial' }));
    let finishFirst!: () => void;
    saveSettingMock
      .mockImplementationOnce(() => new Promise<boolean>((resolve, reject) => {
        finishFirst = () => ok1 ? resolve(true) : reject(new Error('first'));
      }))
      .mockImplementationOnce(async () => {
        if (!ok2) throw new Error('second');
        return true;
      });
    let first!: Promise<void>;
    let second!: Promise<void>;
    act(() => { first = result.current.handleUpdateSetting('shared_dir', 'D:/a'); });
    act(() => { second = result.current.handleUpdateSetting('shared_dir', 'D:/ab'); });
    expect(result.current.settings.shared_dir).toBe('D:/ab');
    expect(saveSettingMock).toHaveBeenCalledExactlyOnceWith('shared_dir', 'D:/a');
    await act(async () => {
      finishFirst();
      await Promise.all([first, second]);
    });
    expect(saveSettingMock).toHaveBeenLastCalledWith('shared_dir', 'D:/ab');
    expect(result.current.settings.shared_dir).toBe(expected);
  });

  it('主题切换持久化失败：settings 与 data-theme 一起回滚', async () => {
    saveSettingMock.mockRejectedValueOnce(new Error('db locked'));
    const { result } = renderHook(() => useAppSettings());
    act(() => {
      result.current.applyPersistedSettings({ theme: 'dark' });
    });
    expect(document.documentElement.getAttribute('data-theme')).toBe('dark');

    act(() => {
      result.current.handleToggleTheme();
    });
    await act(async () => {});
    expect(result.current.settings.theme).toBe('dark');
    expect(result.current.theme).toBe('dark');
    expect(document.documentElement.getAttribute('data-theme')).toBe('dark');
    expect(toasts).toHaveLength(1);
  });

  it('启动和导入只显示后端状态，不把默认值回写数据库', () => {
    const { result } = renderHook(() => useAppSettings());
    act(() => result.current.applyPersistedSettings({}));
    expect(result.current.settings.active_mirror).toBe('direct');
    const url = 'https://saved.example.org';
    act(() => result.current.applyPersistedSettings({ active_mirror: url }));
    expect(result.current.settings.active_mirror).toBe(url);
    expect(switchMirrorMock).not.toHaveBeenCalled();
    expect(saveSettingMock).not.toHaveBeenCalled();
  });

  it('清单列表加载之前无法覆盖，保存后不受迟到的启动快照影响，导入仍可刷新', async () => {
    const { result } = renderHook(() => useAppSettings());
    const sources = ['https://example.org/a.json'];
    await act(async () => result.current.catalogSync.run(sources));
    expect(saveSettingMock).not.toHaveBeenCalled();
    const empty = { catalog_source_urls: '[]' };
    act(() => result.current.applyPersistedSettings(empty));
    await act(async () => result.current.catalogSync.run(sources));
    expect(saveSettingMock).toHaveBeenCalledExactlyOnceWith('catalog_source_urls', JSON.stringify(sources));
    expect(syncCatalogMock).toHaveBeenCalledExactlyOnceWith(true);
    act(() => result.current.applyPersistedSettings(empty, 'startup'));
    expect(result.current.settings.catalog_source_urls).toBe(JSON.stringify(sources));
    act(() => result.current.applyPersistedSettings(empty));
    expect(result.current.settings.catalog_source_urls).toBe('[]');
  });

  it('镜像仅在持久化成功后更新，不进行第二次写入', async () => {
    const { result } = renderHook(() => useAppSettings());
    const url = 'https://mirror.example.org';
    await act(async () => result.current.handleSelectMirror(url));
    expect(result.current.settings.active_mirror).toBe(url);
    act(() => result.current.applyPersistedSettings({ active_mirror: 'direct' }, 'startup'));
    expect(result.current.settings.active_mirror).toBe(url);
    switchMirrorMock.mockResolvedValueOnce(false).mockRejectedValueOnce(new Error('db locked'));
    await expect(result.current.handleSelectMirror('direct')).rejects.toThrow();
    await expect(result.current.handleSelectMirror('direct')).rejects.toThrow('db locked');
    expect(result.current.settings.active_mirror).toBe(url);
    expect(switchMirrorMock).toHaveBeenCalledTimes(3);
    expect(saveSettingMock).not.toHaveBeenCalled();
  });
});

it('an old grouped startup cannot revert changed language, theme, size or download path', async () => {
  const { result } = renderHook(() => useAppSettings());
  const finish = result.current.captureSettingsSnapshot('startup');
  await act(async () => { await result.current.handleUpdateSetting('language', 'en-US'); });
  await act(async () => { await result.current.handleUpdateSetting('theme', 'light'); });
  await act(async () => { await result.current.handleUpdateSetting('font_size', '18'); });
  await act(async () => { await result.current.handleUpdateSetting('download_dir', '~/New'); });
  act(() => finish({
    language: 'zh-CN', theme: 'dark', font_size: '14', download_dir: '~/Old',
    active_mirror: 'https://start.example.org', catalog_source_urls: '[]',
  }));
  expect(result.current.settings).toMatchObject({
    language: 'en-US', theme: 'light', font_size: '18', download_dir: '~/New',
    active_mirror: 'https://start.example.org',
  });
  expect(document.documentElement.lang).toBe('en-US');
  expect(document.documentElement.dataset.theme).toBe('light');
  expect(document.documentElement.dataset.fontSize).toBe('18');
});
