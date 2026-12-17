/** 测试 `AppDetailModal` 各子组件在中英文切换下的文案与无障碍属性渲染。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { act } from 'react';
import i18n from '../../i18n';
import type { AppDetailViewModel, DownloadTaskItem, ReleaseAsset } from '../../types';

const hooks = vi.hoisted(() => ({
  cycleAppIcon: vi.fn(async (_id: string) => ({
    url: '',
    remote_url: '',
    level: 2,
    source: 'simple-icons',
    is_fallback: false,
    total_levels: 5,
    is_cataloged: false,
  })),
  fetchStarredStatus: vi.fn(async (_id: string) => false),
}));

vi.mock('../../services/api', () => {
  const tauriApi = new Proxy(
    {},
    {
      get(_t, prop: string) {
        if (prop === 'then') return undefined;
        if (prop === 'cycleAppIcon') return (...a: unknown[]) => hooks.cycleAppIcon(...(a as [string]));
        if (prop === 'fetchStarredStatus') return (id: string) => hooks.fetchStarredStatus(id);
        if (prop.startsWith('on')) return async () => () => {};
        return async () => undefined;
      },
    },
  );
  return { tauriApi };
});

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

const FIXTURE_APP: AppDetailViewModel = {
  id: 'test/demo-app',
  name: 'Demo App',
  owner: 'test',
  repo: 'demo-app',
  icon: 'https://cdn.example.com/icon.png',
  icon_bg: '#333333',
  description: 'A test demo app',
  stars: 10,
  forks: 1,
  license: 'MIT',
  latest_version: '1.2.0',
  changelog: '',
  is_verified: false,
  readme_markdown: '',
  releases: [],
  category: 'dev',
  category_name: '开发工具',
  forge: 'github',
  forge_host: 'github.com',
  homepage: null,
  platforms: ['windows'],
  isLoading: false,
  is_stale: true,
};

const FIXTURE_ASSETS: ReleaseAsset[] = [
  {
    name: 'demo-app-1.2.0-windows.zip',
    download_url: 'https://github.com/test/demo-app/releases/download/1.2.0/demo.zip',
    size_bytes: 1024 * 1024 * 24,
    sha256: 'abc123def4567890abc123def4567890abc123def4567890abc123def4567890',
    os: 'windows',
    arch: 'x64',
    kind: 'zip',
  },
  {
    name: 'demo-app-1.2.0-macos.dmg',
    download_url: 'https://github.com/test/demo-app/releases/download/1.2.0/demo.dmg',
    size_bytes: 1024 * 1024 * 48,
    os: 'darwin',
    arch: 'arm64',
    kind: 'dmg',
  },
];

type HeaderModule = typeof import('./Header');
let Header: HeaderModule['Header'];
let AppDetailModal: typeof import('./index').AppDetailModal;
let AssetList: typeof import('./AssetList').AssetList;
let InstallActions: typeof import('./InstallActions').InstallActions;
let ReadmeSection: typeof import('./ReadmeSection').ReadmeSection;

beforeEach(async () => {
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
  vi.resetModules();
  const [headerMod, assetMod, installMod, readmeMod, modalMod] = await Promise.all([
    import('./Header'),
    import('./AssetList'),
    import('./InstallActions'),
    import('./ReadmeSection'),
    import('./index'),
  ]);
  Header = headerMod.Header;
  AppDetailModal = modalMod.AppDetailModal;
  AssetList = assetMod.AssetList;
  InstallActions = installMod.InstallActions;
  ReadmeSection = readmeMod.ReadmeSection;
});

afterEach(async () => {
  cleanup();
  vi.clearAllMocks();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  await i18n.changeLanguage('zh-CN');
});

describe('AppDetailModal components i18n (zh-CN <-> en-US)', () => {
  it('switches Header action buttons, titles, and aria-labels between Chinese and English', async () => {
    await i18n.changeLanguage('zh-CN');
    const { unmount } = render(
      <Header
        app={FIXTURE_APP}
        displayName="Demo App"
        displayDesc="A test demo app"
        displayCategory="开发工具"
        platformLoading={false}
        onClose={() => {}}
        onRefresh={async () => {}}
        onToggleFavorite={() => {}}
        onToggleWatch={() => {}}
      />,
    );

    expect(screen.getByTitle('强制从远端刷新 (穿透本地缓存)')).toBeTruthy();
    expect(screen.getByTitle('加入收藏')).toBeTruthy();
    expect(screen.getByTitle('关注更新')).toBeTruthy();
    expect(screen.getByLabelText('GitHub 标星 (Star)')).toBeTruthy();
    expect(screen.getByLabelText('关闭详情弹窗')).toBeTruthy();
    expect(screen.getByLabelText('强制从远端刷新应用信息与最新发布')).toBeTruthy();
    expect(screen.getByText('最新发布 1.2.0')).toBeTruthy();
    expect(screen.getByText('问题反馈')).toBeTruthy();
    expect(screen.getByTitle('在浏览器中查看开源仓库')).toBeTruthy();
    expect(screen.getByTitle('网络受限，正在展示本地缓存')).toBeTruthy();
    expect(screen.getByText('离线缓存')).toBeTruthy();
    // IconLevelBadge 承载：iconCycle=null 时下一档 L2（品牌库）
    expect(screen.getByTitle(/下一档：L2品牌库 \(2\/5\)/)).toBeTruthy();
    unmount();

    await i18n.changeLanguage('en-US');
    render(
      <Header
        app={FIXTURE_APP}
        displayName="Demo App"
        displayDesc="A test demo app"
        displayCategory="Development"
        platformLoading={false}
        onClose={() => {}}
        onRefresh={async () => {}}
        onToggleFavorite={() => {}}
        onToggleWatch={() => {}}
      />,
    );

    expect(screen.getByTitle('Force refresh from remote (bypasses local cache)')).toBeTruthy();
    expect(screen.getByTitle('Add to favorites')).toBeTruthy();
    expect(
      screen.getByTitle('Watch updates'),
    ).toBeTruthy();
    expect(screen.getByLabelText('Star on GitHub (Star)')).toBeTruthy();
    expect(screen.getByLabelText('Close detail dialog')).toBeTruthy();
    expect(screen.getByLabelText('Force refresh app info and latest release from remote')).toBeTruthy();
    expect(screen.getByText('Latest release 1.2.0')).toBeTruthy();
    expect(screen.getByText('Report an Issue')).toBeTruthy();
    expect(screen.getByTitle('View the open-source repo in your browser')).toBeTruthy();
    expect(screen.getByTitle('Offline: showing local cached data')).toBeTruthy();
    expect(screen.getByText('Offline cache')).toBeTruthy();
    expect(screen.getByTitle(/Next level: L2Brand Asset \(2\/5\)/)).toBeTruthy();
  });

  it('switches the official homepage entry between Chinese and English', async () => {
    const url = 'https://demo.example.org/docs?ref=yezi';
    const renderWith = (app: AppDetailViewModel) =>
      render(
        <Header
          app={app}
          displayName="Demo App"
          displayDesc="A test demo app"
          displayCategory="开发工具"
          platformLoading={false}
          onClose={() => {}}
        />,
      );

    await i18n.changeLanguage('zh-CN');
    let view = renderWith({ ...FIXTURE_APP, homepage: url });
    expect(screen.getByLabelText('官方主页 demo.example.org/docs')).toBeTruthy();
    expect(screen.getByTitle(`访问官方主页: ${url}`)).toBeTruthy();
    view.unmount();
    view = renderWith(FIXTURE_APP);
    expect(screen.queryByTestId('detail-homepage-link')).toBeNull();
    view.unmount();

    await i18n.changeLanguage('en-US');
    view = renderWith({ ...FIXTURE_APP, homepage: url });
    expect(screen.getByLabelText('Homepage demo.example.org/docs')).toBeTruthy();
    expect(screen.getByTitle(`Open official homepage: ${url}`)).toBeTruthy();
    view.unmount();
    renderWith(FIXTURE_APP);
    expect(screen.queryByTestId('detail-homepage-link')).toBeNull();
  });

  it('switches the icon-cycle success toast between Chinese and English', async () => {
    const toastTexts: string[] = [];
    const listener = (e: Event): void => {
      toastTexts.push((e as CustomEvent<{ text: string }>).detail.text);
    };
    window.addEventListener('yezi:toast', listener);

    await i18n.changeLanguage('zh-CN');
    const { unmount } = render(
      <Header
        app={FIXTURE_APP}
        displayName="Demo App"
        displayDesc="A test demo app"
        displayCategory="开发工具"
        platformLoading={false}
        onClose={() => {}}
      />,
    );
    await act(async () => {
      fireEvent.click(await screen.findByTitle(/下一档/));
    });
    await waitFor(() => {
      expect(toastTexts).toContain('图标已切换为 L2品牌库 (2/5)');
    });
    unmount();

    await i18n.changeLanguage('en-US');
    render(
      <Header
        app={FIXTURE_APP}
        displayName="Demo App"
        displayDesc="A test demo app"
        displayCategory="Development"
        platformLoading={false}
        onClose={() => {}}
      />,
    );
    await act(async () => {
      fireEvent.click(await screen.findByTitle(/Next level/));
    });
    await waitFor(() => {
      expect(toastTexts).toContain('Icon switched to L2Brand Asset (2/5)');
    });
    window.removeEventListener('yezi:toast', listener);
  });

  it('switches refresh status tags between Chinese and English', async () => {
    await i18n.changeLanguage('zh-CN');
    const { unmount } = render(
      <Header
        app={FIXTURE_APP}
        displayName="Demo App"
        displayDesc="A test demo app"
        displayCategory="开发工具"
        platformLoading={false}
        onClose={() => {}}
        onRefresh={async () => {}}
      />,
    );
    await act(async () => {
      fireEvent.click(screen.getByTitle('强制从远端刷新 (穿透本地缓存)'));
    });
    expect(await screen.findByText('已同步最新数据')).toBeTruthy();
    expect(screen.getByTitle('已成功同步最新版本与文档数据')).toBeTruthy();
    unmount();

    await i18n.changeLanguage('en-US');
    render(
      <Header
        app={FIXTURE_APP}
        displayName="Demo App"
        displayDesc="A test demo app"
        displayCategory="Development"
        platformLoading={false}
        onClose={() => {}}
        onRefresh={async () => {}}
      />,
    );
    await act(async () => {
      fireEvent.click(screen.getByTitle('Force refresh from remote (bypasses local cache)'));
    });
    expect(await screen.findByText('Latest data synced')).toBeTruthy();
    expect(screen.getByTitle('Successfully synced the latest release and readme data')).toBeTruthy();
  });

  it('shows why this machine cannot install while keeping download and removal separate on the asset row', async () => {
    const asset: ReleaseAsset = { ...FIXTURE_ASSETS[0],actions:{install:'missing_package_tool',update:'missing_package_tool',download:'available',uninstall:'missing_removal_helper'} };
    const props={showAllAssets:true,releases:[asset],primaryAsset:asset,currentOs:'linux',currentArch:'x64',effectiveIsBusy:false,onSelectAsset:vi.fn(),onOpenExternal:vi.fn()};
    await i18n.changeLanguage('en-US');
    const view=render(<AssetList {...props}/>);
    expect(screen.getByText(/Required system package tool not found/)).toBeTruthy();
    expect(screen.getByText(/Removal requires the system package manager/)).toBeTruthy();
    await act(async()=>{await i18n.changeLanguage('zh-CN');});
    expect(screen.getByText(/缺少所需的系统包管理工具/)).toBeTruthy();
    const ok:ReleaseAsset={...asset,actions:{...asset.actions!,install:'available'}};
    view.rerender(<AssetList {...props} releases={[ok]} primaryAsset={ok}/>);
    expect(screen.queryByText(/缺少所需的系统包管理工具/)).toBeNull();
    expect(screen.getByText(/卸载需使用系统包管理器/)).toBeTruthy();
  });

  it('switches AssetList titles, badges, and actions between Chinese and English', async () => {
    const commonProps = {
      showAllAssets: true,
      releases: FIXTURE_ASSETS,
      primaryAsset: FIXTURE_ASSETS[0],
      currentOs: 'windows',
      currentArch: 'x64',
      effectiveIsBusy: false,
      onSelectAsset: () => {},
      onOpenExternal: () => {},
    };

    await i18n.changeLanguage('zh-CN');
    const { unmount } = render(<AssetList {...commonProps} />);
    expect(screen.getByText('构建产物')).toBeTruthy();
    expect(screen.getByText('宿主环境匹配: windows (x64)')).toBeTruthy();
    expect(screen.getByText('当前目标')).toBeTruthy();
    expect(screen.getByText(/目标平台: windows \(x64\) · 类型: zip · 体积: /)).toBeTruthy();
    expect(screen.getByTitle(/官方校验值: abc123def4567890/)).toBeTruthy();
    expect(screen.getByText('已选')).toBeTruthy();
    expect(screen.getByText('选用')).toBeTruthy();
    expect(screen.getAllByText('直链').length).toBe(2);
    expect(screen.getAllByTitle('在浏览器中直接下载').length).toBe(2);
    unmount();

    await i18n.changeLanguage('en-US');
    render(<AssetList {...commonProps} />);
    expect(screen.getByText('Build Artifacts')).toBeTruthy();
    expect(screen.getByText('Host environment match: windows (x64)')).toBeTruthy();
    expect(screen.getByText('Current target')).toBeTruthy();
    expect(screen.getByText(/Target platform: windows \(x64\) · Type: zip · Size: /)).toBeTruthy();
    expect(screen.getByTitle(/Official checksum: abc123def4567890/)).toBeTruthy();
    expect(screen.getByText('Selected')).toBeTruthy();
    expect(screen.getByText('Select')).toBeTruthy();
    expect(screen.getAllByText('Direct').length).toBe(2);
    expect(screen.getAllByTitle('Download directly in your browser').length).toBe(2);
  });

  const baseInstallProps = {
    app: FIXTURE_APP,
    displayName: 'Demo App',
    releases: FIXTURE_ASSETS,
    primaryAsset: FIXTURE_ASSETS[0],
    hasNoReleases: false,
    isAuthExpired: false,
    canInstallPrimary: true,
    currentOs: 'windows',
    currentArch: 'x64',
    selectedAssetName: null,
    showSkeleton: false,
    downloadProgress: null,
    installError: null,
    showAllAssets: false,
    onToggleShowAllAssets: () => {},
    isInstalled: false,
    isExploreMode: false,
    isManaged: null,
    isUninstallingGlobal: false,
    downloadedFile: null,
    isRevealingFolder: false,
    isDownloadingOnly: false,
    effectiveIsInstalling: false,
    effectiveIsBusy: false,
    onLaunch: () => {},
    onPreviewUninstall: vi.fn(),
    onOpenAccountSettings: () => {},
    onClose: () => {},
    onRevealDownload: () => {},
    onDownloadPrimary: () => {},
    onAction: () => {},
  };

  it('tracks actual bytes and renders a single failure without a progress bar', async () => {
    await i18n.changeLanguage('zh-CN');
    const progress = {
      task_id: 'test/demo-app',
      state: 'downloading' as const,
      downloaded_bytes: 0,
      total_bytes: 0,
      speed_bytes_per_sec: 0,
    };
    const view = render(<InstallActions {...baseInstallProps} downloadProgress={progress} />);
    const bar = () => view.container.querySelector<HTMLElement>('.install-progress-bar');
    expect(bar()?.style.width).toBe('0%');
    expect(screen.getByRole('progressbar').getAttribute('aria-valuenow')).toBeNull();
    expect(screen.getByText('正在连接下载服务器...')).toBeTruthy();
    expect(screen.queryByText('0.0 MB/s')).toBeNull();
    view.rerender(<InstallActions {...baseInstallProps} downloadProgress={{ ...progress, state: 'verifying' }} />);
    expect(bar()?.style.width).toBe('0%');
    expect(screen.getByRole('progressbar').getAttribute('aria-valuenow')).toBeNull();
    view.rerender(<InstallActions {...baseInstallProps} downloadProgress={{ ...progress, downloaded_bytes: 2048 }} />);
    expect(bar()?.style.width).toBe('0%');
    expect(screen.getByText(/2\.0 KB/)).toBeTruthy();
    view.rerender(<InstallActions {...baseInstallProps} downloadProgress={{ ...progress, downloaded_bytes: 25, total_bytes: 100 }} />);
    expect(bar()?.style.width).toBe('25%');
    expect(screen.getByRole('progressbar').getAttribute('aria-valuenow')).toBe('25');
    view.rerender(<InstallActions {...baseInstallProps} downloadProgress={{ ...progress, state: 'installing' }} />);
    expect(bar()?.style.width).toBe('100%');
    const message = '软件包安装失败';
    view.rerender(<InstallActions {...baseInstallProps} installError={message} downloadProgress={{ ...progress, state: 'error', message }} />);
    expect(screen.getAllByText(message)).toHaveLength(1);
    expect(screen.getByRole('alert').textContent).toContain(message);
    expect(bar()).toBeNull();
    view.rerender(<InstallActions {...baseInstallProps} downloadProgress={{ ...progress, state: 'tampered', message: 'SHA-256 mismatch' }} />);
    expect(screen.getByRole('alert').textContent).toBe('SHA-256 mismatch');
    expect(bar()).toBeNull();
    view.rerender(<InstallActions {...baseInstallProps} downloadProgress={{ ...progress, state: 'cancelled', message: '已取消安装授权' }} />);
    expect(screen.getAllByText('已取消安装授权')).toHaveLength(1);
    expect(screen.queryByRole('alert')).toBeNull();
    expect(bar()).toBeNull();
  });

  it('retranslates the same live detail task when running, cancelled, and reopened', async () => {
    await i18n.changeLanguage('zh-CN');
    const task: DownloadTaskItem = {
      appId: FIXTURE_APP.id, rawAppId: FIXTURE_APP.id, appName: FIXTURE_APP.name, assetName: 'demo.zip',
      startedAt: 1, downloadedBytes: 0, totalBytes: 0, speedBytesPerSec: 0,
      status: 'downloading', mode: 'install',
    };
    const detail = (activeDownloadTask: DownloadTaskItem) => <AppDetailModal
      app={{ ...FIXTURE_APP, releases: FIXTURE_ASSETS }} platformLoading={false}
      isInstalled={false} onInstall={async () => {}} onLaunch={() => {}} onClose={() => {}}
      activeDownloadTask={activeDownloadTask} />;
    const view = render(detail(task));
    const zhProgress = screen.getByRole('progressbar').getAttribute('aria-label');
    await act(async () => { await i18n.changeLanguage('en-US'); });
    expect(screen.getByRole('progressbar').getAttribute('aria-label')).not.toBe(zhProgress);
    const cancelled: DownloadTaskItem = { ...task, status: 'cancelled', cancellationStage: 'authorization' };
    view.rerender(detail(cancelled));
    const english = i18n.t('toast.authorization_cancelled');
    expect(screen.getByText(english)).toBeTruthy();
    await act(async () => { await i18n.changeLanguage('zh-CN'); });
    expect(screen.queryByText(english)).toBeNull();
    const chinese = i18n.t('toast.authorization_cancelled');
    expect(screen.getByText(chinese)).toBeTruthy();
    view.unmount();
    const reopen = render(detail(cancelled));
    expect(screen.getByText(chinese)).toBeTruthy();
    const diagnostic = 'vendor: ' + '/unbroken_path'.repeat(80);
    reopen.rerender(detail({ ...task, status: 'error', message: diagnostic }));
    await act(async () => { await i18n.changeLanguage('en-US'); });
    expect(screen.getByRole('alert').textContent).toBe(diagnostic);
    const alert = screen.getByRole('alert');
    expect(alert.tabIndex).toBe(0);
    expect(alert.style.userSelect).toBe('all');
    alert.focus();
    expect(fireEvent.keyDown(alert, { key: 'c', ctrlKey: true })).toBe(true);
    expect(document.getSelection()?.toString()).toBe(diagnostic);
    alert.blur();
    expect(document.getSelection()?.toString()).toBe('');

  });

  it('switches InstallActions buttons, labels, and dialog titles between Chinese and English', async () => {
    // 1. zh-CN: not installed state
    await i18n.changeLanguage('zh-CN');
    const { unmount: unmount1 } = render(<InstallActions {...baseInstallProps} />);
    expect(screen.getByText('推荐版本 · Windows x64')).toBeTruthy();
    expect(screen.getByRole('button', { name: '资产 2' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '安装' })).toBeTruthy();
    unmount1();

    // 2. en-US: not installed state
    await i18n.changeLanguage('en-US');
    const { unmount: unmount2 } = render(<InstallActions {...baseInstallProps} />);
    expect(screen.getByText('Recommended · Windows x64')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Assets 2' })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Install' })).toBeTruthy();
    unmount2();

    // 3. zh-CN: installed & managed state (detail modal shows uninstall and launch)
    await i18n.changeLanguage('zh-CN');
    const { unmount: unmount3 } = render(
      <InstallActions
        {...baseInstallProps}
        isInstalled={true}
        isManaged={true}
      />,
    );
    expect(screen.getByText('已安装就绪')).toBeTruthy();
    expect(screen.queryByText('取消管理')).toBeNull();
    expect(screen.queryByRole('button', { name: '终端与工具选项' })).toBeNull();
    expect(screen.getByText('卸载')).toBeTruthy();
    fireEvent.click(screen.getByText('卸载'));
    expect(baseInstallProps.onPreviewUninstall).toHaveBeenCalledWith(baseInstallProps.app.id);
    expect(screen.getByText('启动')).toBeTruthy();
    unmount3();

    const busy = render(<InstallActions {...baseInstallProps} isInstalled isManaged effectiveIsBusy effectiveIsInstalling />);
    const uninstall = screen.getByRole('button', { name: '卸载' }) as HTMLButtonElement;
    expect(uninstall.disabled).toBe(true);
    fireEvent.click(uninstall);
    expect(baseInstallProps.onPreviewUninstall).toHaveBeenCalledTimes(1);
    busy.unmount();

    // 4. en-US: installed & managed state
    await i18n.changeLanguage('en-US');
    const { unmount: unmount4 } = render(
      <InstallActions
        {...baseInstallProps}
        isInstalled={true}
        isManaged={true}
      />,
    );
    expect(screen.getByText('Installed and ready')).toBeTruthy();
    expect(screen.queryByText('Unmanage')).toBeNull();
    expect(screen.getByText('Uninstall')).toBeTruthy();
    expect(screen.getByText('Launch')).toBeTruthy();
    unmount4();

    // 5. Progress display in zh-CN and en-US
    await i18n.changeLanguage('zh-CN');
    const { unmount: unmount5 } = render(
      <InstallActions
        {...baseInstallProps}
        downloadProgress={{
          task_id: 'test/demo-app',
          state: 'downloading',
          message: '',
          downloaded_bytes: 50,
          total_bytes: 100,
          speed_bytes_per_sec: 1024 * 1024 * 2.5,
        }}
      />,
    );
    expect(screen.getByText('正在下载...')).toBeTruthy();
    expect(screen.getByText('2.5 MB/s')).toBeTruthy();
    unmount5();

    await i18n.changeLanguage('en-US');
    render(
      <InstallActions
        {...baseInstallProps}
        downloadProgress={{
          task_id: 'test/demo-app',
          state: 'downloading',
          message: '',
          downloaded_bytes: 50,
          total_bytes: 100,
          speed_bytes_per_sec: 1024 * 1024 * 2.5,
        }}
      />,
    );
    expect(screen.getByText('Downloading...')).toBeTruthy();
    expect(screen.getByText('2.5 MB/s')).toBeTruthy();
  });

  it('labels a fallback download with the platform of the package itself, not the host', async () => {
    const macDmg: ReleaseAsset = {
      name: 'Demo-3.4.4.dmg',
      download_url: 'https://github.com/test/demo-app/releases/download/3.4.4/Demo-3.4.4.dmg',
      size_bytes: 1024 * 1024 * 48,
      os: 'macos',
      arch: 'x86_64',
      kind: 'dmg',
    };
    const props = {
      app: FIXTURE_APP,
      displayName: 'Demo App',
      releases: [macDmg],
      primaryAsset: macDmg,
      hasNoReleases: false,
      isAuthExpired: false,
      canInstallPrimary: false,
      currentOs: 'windows',
      currentArch: 'x86_64',
      selectedAssetName: null,
      showSkeleton: false,
      downloadProgress: null,
      installError: null,
      showAllAssets: false,
      onToggleShowAllAssets: () => {},
      isInstalled: false,
      isExploreMode: false,
      isManaged: null,
      isUninstallingGlobal: false,
      downloadedFile: null,
      isRevealingFolder: false,
      isDownloadingOnly: false,
      effectiveIsInstalling: false,
      effectiveIsBusy: false,
      onLaunch: () => {},
      onClose: () => {},
      onRevealDownload: () => {},
      onDownloadPrimary: () => {},
      onAction: () => {},
    };

    await i18n.changeLanguage('zh-CN');
    const { unmount } = render(<InstallActions {...props} />);
    expect(screen.getByText('下载版本 · macOS x86_64')).toBeTruthy();
    unmount();

    await i18n.changeLanguage('en-US');
    const { unmount: unmountAll } = render(
      <InstallActions {...props} primaryAsset={{ ...macDmg, os: 'all', arch: 'universal' }} />,
    );
    expect(screen.getByText('Download · All platforms universal')).toBeTruthy();
    unmountAll();
  });

  it('switches ReadmeSection error and loading states between Chinese and English', async () => {
    // 1. Error state in zh-CN
    await i18n.changeLanguage('zh-CN');
    const { unmount: unmount1 } = render(
      <ReadmeSection
        app={{ ...FIXTURE_APP, loadError: 'Network 503' }}
        displayDesc="A test demo app"
        showSkeleton={false}
        onRetry={() => {}}
      />,
    );
    expect(screen.getByText('获取详情失败: Network 503')).toBeTruthy();
    expect(screen.getByText('重试')).toBeTruthy();
    unmount1();

    // 2. Error state in en-US
    await i18n.changeLanguage('en-US');
    const { unmount: unmount2 } = render(
      <ReadmeSection
        app={{ ...FIXTURE_APP, loadError: 'Network 503' }}
        displayDesc="A test demo app"
        showSkeleton={false}
        onRetry={() => {}}
      />,
    );
    expect(screen.getByText('Failed to get details: Network 503')).toBeTruthy();
    expect(screen.getByText('Retry')).toBeTruthy();
    unmount2();

    // 3. Loading skeleton state in zh-CN
    await i18n.changeLanguage('zh-CN');
    const { unmount: unmount3 } = render(
      <ReadmeSection
        app={{ ...FIXTURE_APP, isLoading: true, readme_markdown: '' }}
        displayDesc="A test demo app"
        showSkeleton={true}
      />,
    );
    expect(screen.getByText('正在加载完整文档...')).toBeTruthy();
    unmount3();

    // 4. Loading skeleton state in en-US
    await i18n.changeLanguage('en-US');
    render(
      <ReadmeSection
        app={{ ...FIXTURE_APP, isLoading: true, readme_markdown: '' }}
        displayDesc="A test demo app"
        showSkeleton={true}
      />,
    );
    expect(
      screen.getByText('Loading full documentation...'),
    ).toBeTruthy();
  });

  it('resolves install-confirm dialog keys from App.tsx in both languages', async () => {
    await i18n.changeLanguage('zh-CN');
    expect(i18n.t('install_confirm.deeplink_intro')).toBe('外部链接请求安装以下应用，请确认后再继续：');
    expect(i18n.t('install_confirm.unknown_source')).toBe('未知来源');
    expect(i18n.t('install_confirm.unverified_intro')).toContain('SHA-256 校验清单');
    expect(i18n.t('install_confirm.unverified_source')).toBe('未校验资产（Release 未附带 checksums 清单）');

    await i18n.changeLanguage('en-US');
    expect(i18n.t('install_confirm.deeplink_intro')).toBe(
      'An external link requests installing the following app, please review before continuing:',
    );
    expect(i18n.t('install_confirm.unknown_source')).toBe('Unknown source');
    expect(i18n.t('install_confirm.unverified_intro')).toContain('SHA-256 checksum list');
    expect(i18n.t('install_confirm.unverified_source')).toBe('Unverified asset (Release has no checksums list)');
  });

  it('opens ShareBadgeModal at confirm layer from Header share button', async () => {
    await i18n.changeLanguage('zh-CN');
    render(
      <Header
        app={FIXTURE_APP}
        displayName="Demo App"
        displayDesc="A test demo app"
        displayCategory="开发工具"
        platformLoading={false}
        onClose={() => {}}
      />,
    );

    fireEvent.click(screen.getByTestId('detail-share-badge-btn'));
    const dialog = await screen.findByRole('dialog');
    expect(dialog.className).toContain('share-badge-modal');
    expect(dialog.closest('.modal-backdrop')?.className).toContain('modal-layer-confirm');
    expect(screen.getByTestId('share-code-deeplink').textContent).toBe('yezi://app/test/demo-app');

    fireEvent.keyDown(window, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});
