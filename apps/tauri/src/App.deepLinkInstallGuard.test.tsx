/** 测试深度链接路由分发与安装确认门禁（防止未经用户确认静默安装）。 */
import { describe, expect, it, vi, afterEach, beforeEach } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { act } from 'react';
import i18n from './i18n';
import type { AppDetail, DeepLinkAction, InstalledApp } from './types';

const hooks = vi.hoisted(() => ({
  installApp: vi.fn(async (id: string): Promise<InstalledApp> => ({
    app_id: id,
    app_name: 'DeepLink Guard Fixture',
    version: '1.0.0',
    installed_at: Date.now(),
    install_method: 'test',
    install_path: 'C:\\test',
    asset_name: 'fixture.exe',
    asset_sha256: 'ab'.repeat(32),
  })),
  handleDeepLinkImpl: vi.fn(async (_url: string): Promise<DeepLinkAction> => ({
    action: 'app_detail',
    payload: { app_id: 'testowner/testrepo' },
  })),
  searchApps: vi.fn(async (_q: string) => []),
  getAppDetailsImpl: vi.fn(async (id: string, _forceRefresh?: boolean): Promise<AppDetail> => ({
    id,
    name: 'DeepLink Guard Fixture',
    owner: 'testowner',
    repo: 'testrepo',
    icon: '📦',
    icon_bg: 'linear-gradient(135deg, #475569, #334155)',
    description: 'fixture for deeplink install guard',
    stars: 1,
    forks: 0,
    license: 'MIT',
    latest_version: '1.0.0',
    changelog: '',
    is_verified: true,
    readme_markdown: '',
    releases: [
      {
        name: 'fixture.exe',
        download_url: 'https://example.com/fixture.exe',
        size_bytes: 8,
        sha256: 'cd'.repeat(32),
        os: 'windows',
        arch: 'x64',
        kind: 'installer',
      },
    ],
    category: 'system',
    category_name: '应用',
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: ['windows'],
  })),
}));

vi.mock('./services/api', () => {
  const listMethods = new Set([
    'getInstalledApps',
    'getFavorites',
    'getUpdateRules',
    'getRecentlyViewedApps',
    'getWatchedApps',
    'checkForUpdates',
    'getSearchHistory',
  ]);
  const tauriApi = new Proxy(
    {},
    {
      get(_t, prop: string) {
        if (prop === 'then') return undefined;
        if (prop === 'installApp') return hooks.installApp;
        if (prop === 'handleDeepLink') return (url: string) => hooks.handleDeepLinkImpl(url);
        if (prop === 'searchApps') return (q: string) => hooks.searchApps(q);
        if (prop === 'getAppDetails') return (id: string, forceRefresh?: boolean) => hooks.getAppDetailsImpl(id, forceRefresh);
        if (prop === 'resolveCollectionApps') return async (ids: string[]) =>
          Promise.all(ids.map(async (id) => ({
            ...(await hooks.getAppDetailsImpl(id)), name: id, platforms: [],
          })));
        if (prop === 'getSettings') return async () => ({ language: 'zh-CN' });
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

beforeEach(async () => {
  await i18n.changeLanguage('zh-CN');
});

afterEach(() => {
  cleanup();
  window.localStorage.clear();
  vi.clearAllMocks();
});

function dispatchDeepLink(url: string): void {
  const fn = (window as unknown as Record<string, unknown>)['dispatchYeZiDeepLink'];
  if (typeof fn !== 'function') throw new Error('dispatchYeZiDeepLink not wired');
  (fn as (url: string) => Promise<void>)(url);
}

describe('deeplink install guard (real App path)', () => {
  it('install_app deeplink never auto-installs: it opens detail + confirm dialog, install starts only on confirm click', async () => {
    hooks.handleDeepLinkImpl.mockResolvedValueOnce({
      action: 'install_app',
      payload: { app_id: 'testowner/testrepo' },
    });
    render(<App />);
    await waitFor(() => {
      expect((window as unknown as Record<string, unknown>)['dispatchYeZiDeepLink']).toBeTypeOf('function');
    });

    await act(async () => {
      dispatchDeepLink('yezi://install/testowner/testrepo');
    });

    // 关卡门控：未经显式点击确认，绝不可启动安装。
    const dialog = await screen.findByRole('dialog', { name: /确认安装/ });
    expect(dialog).toBeTruthy();
    expect(hooks.installApp).not.toHaveBeenCalled();

    // 详情视图与弹窗同步打开（复用 handleOpenDetail 链路）。
    await waitFor(() => {
      expect(hooks.getAppDetailsImpl).toHaveBeenCalledWith('testowner/testrepo', false);
    });

    // 弹窗展示应用名称、仓库/来源以及 SHA-256（如可用）。
    expect(dialog.textContent).toContain('DeepLink Guard Fixture');
    expect(dialog.textContent).toContain('testowner/testrepo');
    expect(dialog.textContent).toContain('cd'.repeat(32));

    // 仅在显式点击确认按钮后才启动安装。
    fireEvent.click(screen.getByRole('button', { name: /确认安装/ }));
    await waitFor(() => {
      expect(hooks.installApp).toHaveBeenCalledTimes(1);
    });
    expect(hooks.installApp).toHaveBeenCalledWith('testowner/testrepo', { quickInstall: true, mode: 'install' });
  });

  it('cancelling the confirm dialog aborts the deeplink install', async () => {
    hooks.handleDeepLinkImpl.mockResolvedValueOnce({
      action: 'install_app',
      payload: { app_id: 'testowner/testrepo' },
    });
    render(<App />);
    await waitFor(() => {
      expect((window as unknown as Record<string, unknown>)['dispatchYeZiDeepLink']).toBeTypeOf('function');
    });

    await act(async () => {
      dispatchDeepLink('yezi://install/testowner/testrepo');
    });
    await screen.findByRole('dialog', { name: /确认安装/ });

    fireEvent.click(screen.getByRole('button', { name: /取消/ }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: /确认安装/ })).toBeNull();
    });
    expect(hooks.installApp).not.toHaveBeenCalled();
  });

  it('sibling deeplink branches behave as before and never install', async () => {
    render(<App />);
    await waitFor(() => {
      expect((window as unknown as Record<string, unknown>)['dispatchYeZiDeepLink']).toBeTypeOf('function');
    });

    hooks.handleDeepLinkImpl.mockResolvedValueOnce({
      action: 'app_detail',
      payload: { app_id: 'testowner/testrepo' },
    });
    await act(async () => {
      dispatchDeepLink('yezi://app/testowner/testrepo');
    });
    await waitFor(() => {
      expect(hooks.getAppDetailsImpl).toHaveBeenCalledWith('testowner/testrepo', false);
    });
    expect(screen.queryByRole('dialog', { name: /确认安装/ })).toBeNull();

    hooks.handleDeepLinkImpl.mockResolvedValueOnce({
      action: 'search',
      payload: { query: 'editor' },
    });
    await act(async () => {
      dispatchDeepLink('yezi://search?query=editor');
    });
    await waitFor(() => {
      expect(hooks.searchApps).toHaveBeenCalledWith('editor');
    });

    hooks.handleDeepLinkImpl.mockResolvedValueOnce({
      action: 'developer_profile',
      payload: { owner: 'testowner' },
    });
    await act(async () => {
      dispatchDeepLink('yezi://developer/testowner');
    });
    await act(async () => { await vi.dynamicImportSettled(); });
    await waitFor(() => {
      expect(screen.getByLabelText('关闭开发者详情')).toBeTruthy();
    });

    hooks.handleDeepLinkImpl.mockResolvedValueOnce({
      action: 'open_view',
      payload: { view: 'settings' },
    });
    await act(async () => {
      dispatchDeepLink('yezi://view/settings');
    });
    // 设置页整树挂载较重，全量并行跑时可能超过 waitFor 默认 1s。
    await waitFor(
      () => {
        expect(document.getElementById('settings-account')).toBeTruthy();
      },
      { timeout: 3000 },
    );

    expect(hooks.installApp).not.toHaveBeenCalled();
  });
});

describe('collection install guard (real App and modal)', () => {
  const token = 'a'.repeat(64);
  const filename = 'backend-selected-工具-x64.zip';
  const first = ['acme/old-a', 'acme/old-b'];
  const next = ['acme/new-a', 'acme/new-b'];

  function denyAsset() {
    hooks.installApp.mockRejectedValueOnce(
      'unverified-asset-required: fixture\ninstall-asset:' + JSON.stringify(filename) +
        '\ninstall-approval:' + token,
    );
  }

  async function open(title: string, app_ids: string[]) {
    hooks.handleDeepLinkImpl.mockResolvedValueOnce({ action: 'collection', payload: { title, app_ids } });
    await act(async () => { dispatchDeepLink('yezi://collection/' + title); });
    const dialog = await screen.findByRole('dialog', { name: (label) => label.startsWith(title) }, { timeout: 3000 });
    await within(dialog).findByText(app_ids[0]);
    return within(dialog).findByRole('button', { name: '安装选中项' });
  }

  it('displays the resolved file, never the token, and retries that item with the original auto selector', async () => {
    render(<App />);
    const start = await open('First collection', first);
    denyAsset();
    fireEvent.click(start);
    const dialog = await screen.findByRole('dialog', { name: '确认安装' });
    expect(within(dialog).getByText(filename)).toBeTruthy();
    expect(dialog.textContent).not.toContain(token);
    expect(document.body.textContent).not.toContain(token);
    expect(dialog.textContent).not.toContain('install-approval');
    expect(hooks.installApp.mock.calls).toEqual([[first[0], { quickInstall: true, allowUnverified: false, mode: 'install' }]]);
    fireEvent.click(within(dialog).getByRole('button', { name: '确认安装' }));
    await waitFor(() => expect(hooks.installApp).toHaveBeenCalledTimes(3));
    expect(hooks.installApp.mock.calls).toEqual([
      [first[0], { quickInstall: true, allowUnverified: false, mode: 'install' }],
      [first[0], { quickInstall: true, allowUnverified: true, mode: 'install', approval: token }],
      [first[1], { quickInstall: true, allowUnverified: false, mode: 'install' }],
    ]);
  });

  it('replacing the collection while waiting dismisses its confirmation and cannot dispatch the remaining old item', async () => {
    render(<App />);
    const start = await open('First collection', first);
    denyAsset();
    fireEvent.click(start);
    const dialog = await screen.findByRole('dialog', { name: '确认安装' });
    const oldConfirm = within(dialog).getByRole('button', { name: '确认安装' });

    const replacement = await open('Next collection', next);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '确认安装' })).toBeNull());
    fireEvent.click(oldConfirm);
    expect(hooks.installApp).toHaveBeenCalledTimes(1);

    fireEvent.click(replacement);
    await waitFor(() => expect(hooks.installApp).toHaveBeenCalledTimes(3));
    expect(hooks.installApp.mock.calls.map(([id]) => id)).toEqual([first[0], ...next]);
  });

  it('replacing during a previously started install does not abort that install or launch the old next item', async () => {
    render(<App />);
    const start = await open('First collection', first);
    let finish!: (app: InstalledApp) => void;
    hooks.installApp.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    fireEvent.click(start);
    await waitFor(() => expect(hooks.installApp).toHaveBeenCalledTimes(1));
    await open('Next collection', next);
    await act(async () => {
      finish(await hooks.installApp.getMockImplementation()!(first[0]));
    });
    expect(hooks.installApp.mock.calls.map(([id]) => id)).toEqual([first[0]]);
    expect(screen.queryByRole('dialog', { name: '确认安装' })).toBeNull();
  });
});
