/** 测试持久化设置与主题/字号 DOM 属性的绑定同步。 */
import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';

const ipc = vi.hoisted(() => ({
  getSettings: vi.fn(),
  getFavorites: vi.fn(),
  saveSetting: vi.fn(),
  syncCatalog: vi.fn(),
}));

vi.mock('./services/api', () => {
  const listMethods = new Set([
    'searchApps',
    'getInstalledApps',
    'getUpdateRules',
    'getRecentlyViewedApps',
    'getWatchedApps',
    'getSearchHistory',
    'checkForUpdates',
  ]);
  const tauriApi = new Proxy(
    {},
    {
      get(_t, prop: string) {
        if (prop === 'then') return undefined;
        if (prop in ipc) return ipc[prop as keyof typeof ipc];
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
      ui_scale: '100',
      font_size: '14',
      portable_dir: '',
      shared_dir: '',
      download_dir: '',
      active_mirror: '',
      launch_on_startup: false,
      update_frequency: 'manual',
      detail_cache_ttl_minutes: 30,
      catalog_source_urls: '[]',
      watch_notify_frequency: 'daily',
    },
  };
});

import { App } from './App';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

const startupSettings = {
  theme: 'light',
  font_size: '16',
  ui_scale: '100',
  update_frequency: 'manual',
  language: 'zh-CN',
  catalog_source_urls: '[]',
};

beforeEach(() => {
  ipc.getSettings.mockReset().mockResolvedValue(startupSettings);
  ipc.getFavorites.mockReset().mockResolvedValue([]);
  ipc.saveSetting.mockReset().mockResolvedValue(true);
  ipc.syncCatalog.mockReset().mockResolvedValue({ updated: true, count: 1 });
});

afterEach(() => {
  cleanup();
  window.localStorage.clear();
  document.documentElement.removeAttribute('data-theme');
  document.documentElement.removeAttribute('data-font-size');
  vi.clearAllMocks();
});

describe('settings characterization (real App path)', () => {
  it('applies persisted theme/font-size snapshot to <html>', async () => {
    render(<App />);
    await waitFor(() => {
      expect(document.documentElement.getAttribute('data-theme')).toBe('light');
    });
    expect(document.documentElement.getAttribute('data-font-size')).toBe('16');
    expect(document.documentElement.style.getPropertyValue('--font-scale')).toBe('1.14');
  });
  it('a late backup snapshot cannot replace a saved source or reset a new draft', async () => {
    render(<App />);
    await waitFor(() => expect(document.documentElement.getAttribute('data-theme')).toBe('light'));

    fireEvent.click(document.querySelector('[data-view-id="settings"]')!);
    const catalog = (await screen.findByText('收录清单')).closest('.settings-row') as HTMLElement;
    fireEvent.click(within(catalog).getByRole('button', { name: '展开' }));
    fireEvent.click(within(catalog).getByText('添加源'));

    let resolveSettings!: (value: typeof startupSettings) => void;
    let resolveFavorites!: (value: string[]) => void;
    ipc.getSettings.mockImplementationOnce(() => new Promise((resolve) => { resolveSettings = resolve; }));
    ipc.getFavorites.mockImplementationOnce(() => new Promise((resolve) => { resolveFavorites = resolve; }));
    await act(async () => window.dispatchEvent(new Event('yezi:data-imported')));

    const url = 'https://example.org/new.json';
    fireEvent.change(within(catalog).getByLabelText('额外源地址 1'), { target: { value: url } });
    fireEvent.click(within(catalog).getByText('保存并同步'));
    fireEvent.click(within(catalog).getByText('确认保存'));
    await waitFor(() => expect(ipc.syncCatalog).toHaveBeenCalledExactlyOnceWith(true));
    expect(ipc.saveSetting).toHaveBeenCalledExactlyOnceWith('catalog_source_urls', JSON.stringify([url]));

    fireEvent.click(within(catalog).getByText('添加源'));
    const draft = 'https://example.org/draft.json';
    fireEvent.change(within(catalog).getByLabelText('额外源地址 2'), { target: { value: draft } });
    await act(async () => resolveSettings({
      ...startupSettings, catalog_source_urls: '["https://example.org/import.json"]',
    }));
    await act(async () => resolveFavorites(['owner/test']));

    expect(within(catalog).getByDisplayValue(url)).toBeTruthy();
    expect(within(catalog).getByDisplayValue(draft)).toBeTruthy();
    expect(within(catalog).queryByDisplayValue('https://example.org/import.json')).toBeNull();
    fireEvent.click(within(catalog).getByText('取消'));
    expect(within(catalog).getByDisplayValue(url)).toBeTruthy();
    expect(within(catalog).queryByDisplayValue(draft)).toBeNull();
  });
  it.each([false, true])('uses the stored list when save and import overlap (save won: %s)', async (saveWon) => {
    let finishSave!: (saved: boolean) => void;
    ipc.saveSetting.mockImplementationOnce(() => new Promise((resolve) => { finishSave = resolve; }));
    render(<App />);
    await waitFor(() => expect(document.documentElement.getAttribute('data-theme')).toBe('light'));
    fireEvent.click(document.querySelector('[data-view-id="settings"]')!);
    const catalog = (await screen.findByText('收录清单')).closest('.settings-row') as HTMLElement;
    fireEvent.click(within(catalog).getByRole('button', { name: '展开' }));
    fireEvent.click(within(catalog).getByText('添加源'));

    const requested = 'https://example.org/requested.json';
    const imported = 'https://example.org/imported.json';
    fireEvent.change(within(catalog).getByLabelText('额外源地址 1'), { target: { value: requested } });
    fireEvent.click(within(catalog).getByText('保存并同步'));
    fireEvent.click(within(catalog).getByText('确认保存'));
    expect(ipc.saveSetting).toHaveBeenCalledExactlyOnceWith('catalog_source_urls', JSON.stringify([requested]));

    ipc.getSettings.mockResolvedValueOnce({ ...startupSettings, catalog_source_urls: JSON.stringify([imported]) });
    await act(async () => window.dispatchEvent(new Event('yezi:data-imported')));
    await within(catalog).findByDisplayValue(imported);

    const actual = saveWon ? requested : imported;
    ipc.getSettings.mockResolvedValueOnce({ ...startupSettings, catalog_source_urls: JSON.stringify([actual]) });
    const refresh = vi.fn();
    window.addEventListener('yezi:catalog-synced', refresh);
    try {
      await act(async () => finishSave(true));
      expect(ipc.getSettings).toHaveBeenCalledTimes(3);
      expect(within(catalog).getByDisplayValue(actual)).toBeTruthy();
      expect(within(catalog).queryByDisplayValue(saveWon ? imported : requested)).toBeNull();
      expect(ipc.syncCatalog).toHaveBeenCalledTimes(saveWon ? 1 : 0);
      expect(refresh).toHaveBeenCalledTimes(1);
    } finally {
      window.removeEventListener('yezi:catalog-synced', refresh);
    }
  });

  it('ignores the old sync result after import changes the source list but still refreshes the catalog', async () => {
    ipc.getSettings.mockResolvedValue({ ...startupSettings, catalog_source_urls: '["https://example.org/a.json"]' });
    let finish!: (result: { count: number }) => void;
    ipc.syncCatalog.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    render(<App />);
    await waitFor(() => expect(document.documentElement.getAttribute('data-theme')).toBe('light'));
    fireEvent.click(document.querySelector('[data-view-id="settings"]')!);
    const catalog = (await screen.findByText('收录清单')).closest('.settings-row') as HTMLElement;
    fireEvent.click(within(catalog).getByRole('button', { name: '展开' }));
    await within(catalog).findByDisplayValue('https://example.org/a.json');
    fireEvent.click(within(catalog).getByRole('button', { name: '立即同步' }));

    ipc.getSettings.mockResolvedValueOnce({ ...startupSettings, catalog_source_urls: '["https://example.org/b.json"]' });
    await act(async () => window.dispatchEvent(new Event('yezi:data-imported')));
    await within(catalog).findByDisplayValue('https://example.org/b.json');

    const refresh = vi.fn();
    window.addEventListener('yezi:catalog-synced', refresh);
    try {
      await act(async () => finish({ count: 123 }));
      expect(refresh).toHaveBeenCalledTimes(1);
      expect(within(catalog).queryByText(/同步完成/)).toBeNull();
      expect(within(catalog).getByRole('button', { name: '立即同步' })).toBeTruthy();
    } finally {
      window.removeEventListener('yezi:catalog-synced', refresh);
    }
  });
});
