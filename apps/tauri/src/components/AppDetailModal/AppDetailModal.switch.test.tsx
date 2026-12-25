/** 测试 AppDetailModal 原地切换应用时的状态重置与过期异步结果丢弃。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { createHash, webcrypto } from 'node:crypto';
import originWire from '../../../../../tests/fixtures/download_source_token.json';
import type { AppDetailViewModel, ReleaseAsset, DownloadTaskItem } from '../../types';
import '../../i18n';

vi.hoisted(() => {
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
});

const hooks = vi.hoisted(() => ({
  fetchStarredStatus: vi.fn(async (_id: string) => false),
  selectFolder: vi.fn(),
  previewInstallDir: vi.fn(),
  downloadAsset: vi.fn(),
  cycleAppIcon: vi.fn(),
  restoreOrFetchIconCycle: vi.fn(async () => null),
  getSimilarApps: vi.fn(async () => ({ items: [], target_alternatives: [] })),
}));

vi.mock('../../services/api', async () => {
  const actual = await vi.importActual<typeof import('../../services/api')>('../../services/api');
  const tauriApi = new Proxy(
    {},
    {
      get(_t, prop: string) {
        if (prop === 'then') return undefined;
        if (prop === 'fetchStarredStatus') return (id: string) => hooks.fetchStarredStatus(id);
        if (prop === 'selectFolder') return hooks.selectFolder;
        if (prop === 'previewInstallDir') return hooks.previewInstallDir;
        if (prop === 'downloadAsset') return (...args: unknown[]) => hooks.downloadAsset(...args);
        if (prop === 'cycleAppIcon') return (...args: unknown[]) => hooks.cycleAppIcon(...args);
        if (prop === 'restoreOrFetchIconCycle') return () => hooks.restoreOrFetchIconCycle();
        if (prop === 'getSimilarApps') return () => hooks.getSimilarApps();
        if (prop === 'openUrl') return async () => undefined;
        if (prop.startsWith('on')) return async () => () => {};
        return async () => undefined;
      },
    },
  );
  return {
    tauriApi,
    DOWNLOAD_CANCELLED_MARKER: actual.DOWNLOAD_CANCELLED_MARKER,
    isCancelledDownloadError: actual.isCancelledDownloadError,
  };
});

import { AppDetailModal } from './index';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

// jsdom 默认 UA 携带宿主机平台信息，固定为 Windows 宿主以保证跨平台 CI 行为一致。
const HOST_UA = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko)';
let userAgentSpy: ReturnType<typeof vi.spyOn> | undefined;

beforeEach(() => {
  hooks.previewInstallDir.mockReset().mockImplementation(async (id: string, placement: string, dir?: string) => {
    const path = placement === 'shared' ? dir ?? 'C:/bin' : `${dir ?? 'C:/apps'}/${id.toLowerCase().replace('/', '-')}`;
    return { path, short: path.replace('C:/', '~/') };
  });
  userAgentSpy = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(HOST_UA);
});

afterEach(() => {
  cleanup();
  userAgentSpy?.mockRestore();
  vi.clearAllMocks();
});

function makeAsset(overrides: Partial<ReleaseAsset> = {}): ReleaseAsset {
  return {
    name: 'demo-win-x64.exe',
    download_url: 'https://example.com/demo-win-x64.exe',
    size_bytes: 1024 * 1024,
    os: 'windows',
    arch: 'x86_64',
    kind: 'setup_exe',
    ...overrides,
  };
}

function makeApp(id: string, name: string, releases: ReleaseAsset[]): AppDetailViewModel {
  const [owner, repo] = id.split('/');
  return {
    id,
    name,
    owner,
    repo,
    icon: '',
    icon_bg: 'linear-gradient(135deg, #475569, #334155)',
    description: `${name} desc`,
    stars: 100,
    forks: 10,
    license: 'MIT',
    latest_version: '1.0.0',
    changelog: '',
    is_verified: false,
    is_cataloged: false,
    readme_markdown: `# ${name}`,
    releases,
    category: 'system',
    category_name: '系统',
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: ['windows'],
    isLoading: false,
  };
}

describe('AppDetailModal in-place app switch', () => {
  it('updates only an explicitly selected MSIX from the current instance and release', async () => {
    const update = vi.fn(async () => {});
    const launch = vi.fn();
    const install = vi.fn(async () => {});
    const asset = (n: number): ReleaseAsset => makeAsset({ name:'tool-x64.msixbundle', kind:'setup_exe',
      actions: {install:'requires_inspection', update:'requires_inspection', download:'available',
        uninstall:'requires_windows_app_installer', observed_package_choice:Array(32).fill(n)}});
    const jsx = (n: number, id = 'Org/Tool') => <AppDetailModal
       app={makeApp(id, 'Tool', [asset(n)])} isInstalled isManaged platformLoading={false} onClose={() => {}}
       onInstall={install} onLaunch={launch} onObservedPackageUpdate={update}/>;
    const view = render(jsx(1));
    const main = () => view.container.querySelector('.install-action-buttons .btn-primary')!;
    const pick = () => fireEvent.click(view.container.querySelector('.asset-list-scroll .settings-row button')!);
    fireEvent.click(main());
    expect(launch).toHaveBeenCalledWith('Org/Tool');
    expect(update).not.toHaveBeenCalled();
    fireEvent.click(view.container.querySelector('.install-action-buttons button')!);
    pick();
    expect(screen.getByRole('button', {name:/更新所选包|Update selected package/i})).toBeTruthy();
    view.rerender(jsx(2));
    fireEvent.click(main());
    expect(update).not.toHaveBeenCalled();
    pick();
    await act(async () => fireEvent.click(main()));
    expect(update).toHaveBeenCalledExactlyOnceWith('Org/Tool', asset(2).name, 'appx-choice:' + '02'.repeat(32));
    expect(install).not.toHaveBeenCalled();
    view.rerender(jsx(2, 'Other/Tool'));
    expect(screen.queryByRole('button', {name:/更新所选包|Update selected package/i})).toBeNull();
  });

  it('dispatches explicit format switching update for an ordinary installed app when user picks another host asset', async () => {
    const updateAsset = vi.fn(async () => {});
    const launch = vi.fn();
    const actions: ReleaseAsset['actions'] = {
      install: 'available',
      update: 'requires_inspection',
      download: 'available',
      uninstall: 'requires_inspection',
    };
    const msi = makeAsset({ name: 'tool-2.0-x64.msi', kind: 'msi', actions: { ...actions, default_selected: true } });
    const exe = makeAsset({ name: 'tool-2.0-setup.exe', kind: 'setup_exe', actions: { ...actions, default_selected: false } });
    const dmg = makeAsset({
      name: 'tool-2.0.dmg',
      os: 'macos',
      kind: 'dmg',
      actions: { install: 'wrong_platform', update: 'wrong_platform', download: 'available', uninstall: 'requires_inspection', default_selected: false },
    });
    const view = render(
      <AppDetailModal
        app={makeApp('Org/Tool', 'Tool', [msi, exe, dmg])}
        isInstalled
        isManaged
        platformLoading={false}
        onClose={() => {}}
        onInstall={vi.fn(async () => {})}
        onUpdateAsset={updateAsset}
        onLaunch={launch}
      />,
    );
    const main = () => view.container.querySelector('.install-action-buttons .btn-primary')!;
    // Initially (no explicit user pick), primary action launches the installed app.
    fireEvent.click(main());
    expect(launch).toHaveBeenCalledWith('Org/Tool');
    expect(updateAsset).not.toHaveBeenCalled();

    // Open asset drawer and pick an ordinary compatible Setup EXE.
    fireEvent.click(view.container.querySelector('.install-action-buttons button')!);
    const pick = (name: string) => {
      const row = [...view.container.querySelectorAll('.asset-list-scroll .settings-row')].find(r => r.textContent?.includes(name));
      expect(row).toBeTruthy();
      fireEvent.click(row!.querySelector('button')!);
    };
    pick(exe.name);
    expect(screen.getByRole('button', { name: /更新所选包|Update selected package/i })).toBeTruthy();
    await act(async () => fireEvent.click(main()));
    expect(updateAsset).toHaveBeenCalledExactlyOnceWith('Org/Tool', exe.name);

    // Selecting a foreign-OS asset must NOT expose an update button.
    pick(dmg.name);
    expect(screen.queryByRole('button', { name: /更新所选包|Update selected package/i })).toBeNull();
  });

  it('defaults to the first runnable asset and requires a new choice after the chosen file disappears', async () => {
    const onInstall = vi.fn(async () => {});
    const actions: ReleaseAsset['actions'] = { install: 'available', update: 'available', download: 'available', uninstall: 'requires_inspection' };
    const a = makeAsset({ name: 'demo-alpha-setup.exe', actions });
    const b = makeAsset({ name: 'demo-beta-setup.exe', actions });
    const dialog = (assets: ReleaseAsset[]) => <AppDetailModal app={makeApp('Org/Tool', 'Tool', assets)}
      isInstalled={false} platformLoading={false} onClose={() => {}} onInstall={onInstall} onLaunch={() => {}} />;
    const view = render(dialog([b, a]));
    const choose = () => screen.getByRole('button', { name: /请选择文件|Select a file/i }) as HTMLButtonElement;
    // No unique recommendation: the first runnable asset in host order is the default.
    expect(view.container.querySelector('.install-asset-name')?.textContent).toBe(b.name);
    expect(screen.queryByRole('button', { name: /请选择文件|Select a file/i })).toBeNull();
    fireEvent.click(view.container.querySelector('.install-action-buttons button')!);
    const pick = (name: string) => {
      const row = [...view.container.querySelectorAll('.asset-list-scroll .settings-row')].find(r => r.textContent?.includes(name));
      expect(row).toBeTruthy();
      fireEvent.click(row!.querySelector('button')!);
    };
    pick(a.name);
    await act(async () => fireEvent.click(screen.getByRole('button', { name: /^安装$|^Install$/i })));
    expect(onInstall).toHaveBeenLastCalledWith('Org/Tool', a.name, undefined);
    view.rerender(dialog([{ ...b, recommended: true }]));
    expect(choose().disabled).toBe(true);
    expect(onInstall).toHaveBeenCalledTimes(1);
    // Just one other package remains; it can still be explicitly selected.
    pick(b.name);
    await act(async () => fireEvent.click(screen.getByRole('button', { name: /^安装$|^Install$/i })));
    expect(onInstall).toHaveBeenLastCalledWith('Org/Tool', b.name, undefined);
  });

  it('does not publish a completed download from the previous choice in the same app', async () => {
    let complete!: (result: { file_path:string; file_name:string; dir:string; sha256:string; verified:boolean }) => void;
    const download = vi.fn(() => new Promise<Parameters<typeof complete>[0]>(resolve => { complete = resolve; }));
    const foreign = (name:string) => makeAsset({ name, os:'macos', kind:'other',
      actions:{install:'wrong_platform',update:'wrong_platform',download:'available',uninstall:'requires_inspection'} });
    const renderFile = (name:string) => <AppDetailModal app={makeApp('Org/Tool', 'Tool', [foreign(name)])}
      isInstalled={false} platformLoading={false} onClose={() => {}} onInstall={vi.fn()} onLaunch={vi.fn()} onDownloadAsset={download} />;
    const view = render(renderFile('old.rar'));
    fireEvent.click(view.container.querySelector('.install-action-buttons .btn-primary')!);
    expect(download).toHaveBeenCalledWith('Org/Tool','old.rar');
    view.rerender(renderFile('new.rar'));
    await act(async () => complete({ file_path:'/tmp/old.rar', file_name:'old.rar', dir:'/tmp',sha256:'a',verified:false }));
    expect(screen.queryByRole('button',{name:/^(目录|Folder)$/i})).toBeNull();
    expect(view.container.querySelector('.install-asset-name')?.textContent).toBe('new.rar');
  });

  it('keeps a completed unsigned callback without source evidence out of the current chooser', async () => {
    const name = 'tool.rar';
    const asset = makeAsset({name, os:'macos', kind:'other', sha256:undefined,
      actions:{install:'wrong_platform',update:'wrong_platform',download:'available',uninstall:'requires_inspection'}});
    const result = {file_name:name,file_path:'/tmp/tool.rar',dir:'/tmp',sha256:'ab'.repeat(32),verified:false};
    const download = vi.fn(async () => result);
    const view = render(<AppDetailModal app={makeApp('Org/Tool','Tool',[asset])} isInstalled={false}
      platformLoading={false} onInstall={vi.fn()} onClose={()=>{}} onLaunch={()=>{}} onDownloadAsset={download} />);
    await act(async () => fireEvent.click(view.container.querySelector('.install-action-buttons .btn-primary')!));
    expect(download).toHaveBeenCalledWith('Org/Tool', name);
    expect(screen.queryByRole('button',{name:/^(目录|Folder)$/i})).toBeNull();
    expect(view.container.querySelector('.install-action-buttons .btn-primary')).not.toBeNull();
  });

  it('reopens only the completed task whose digest and source generation still belong to this release', async () => {
    expect(createHash('sha256').update(JSON.stringify(originWire.fields)).digest('hex')).toBe(originWire.sha256);
    const crypto = vi.spyOn(globalThis,'crypto','get').mockReturnValue(webcrypto as unknown as Crypto);
    try {
      for (const signed of [true,false]) {
        const name='tool-same.rar', tag='1.0', stamp=1740012345;
        const asset = makeAsset({name,upstream_id:'9007199254740997',os:'macos',kind:'other',sha256:signed?'ad'.repeat(32):undefined,
          actions:{install:'wrong_platform',update:'wrong_platform',download:'available',uninstall:'requires_inspection'} });
        const source = createHash('sha256').update(JSON.stringify([tag,asset.upstream_id,name,asset.download_url,String(asset.size_bytes),asset.sha256 ?? ''])).digest('hex');
        const task:DownloadTaskItem={appId:'org/tool',rawAppId:'Org/Tool',appName:'Tool',assetName:name,requestedAsset:name,
          startedAt:1,downloadedBytes:13,totalBytes:13,speedBytesPerSec:0,mode:'download_only',status:'completed',
          downloadResult:{file_name:'tool-same.rar',file_path:'/tmp/tool-same.rar',dir:'/tmp',sha256:'ad'.repeat(32),verified:signed,source_token:source}};
        const show=(item:ReleaseAsset,cache=stamp,receipt=task)=><AppDetailModal app={{...makeApp('Org/Tool','Tool',[item]),latest_version:tag,cached_at:cache}}
          activeDownloadTask={receipt} isInstalled={false} platformLoading={false} onInstall={vi.fn()} onClose={()=>{}} onLaunch={()=>{}}/>;
        const opened=()=>screen.queryByRole('button',{name:/^(目录|Folder)$/i});
        const view=render(show(asset));
        await waitFor(()=>expect(opened()).not.toBeNull());
        view.rerender(show({...asset,download_url:asset.download_url+'?new'}));
        await waitFor(()=>expect(Boolean(opened())).toBe(signed));
        view.rerender(show(asset,stamp+1)); // successful 304 touches local cache age only.
        await waitFor(()=>expect(opened()).not.toBeNull());
        view.rerender(show({...asset,upstream_id:'9007199254740998',size_bytes:asset.size_bytes+1}));
        await waitFor(()=>expect(Boolean(opened())).toBe(signed));
        if(signed) {
          view.rerender(show({...asset,sha256:'bc'.repeat(32)}));
          expect(opened()).toBeNull();
        } else {
          view.rerender(show(asset,stamp,{...task,downloadResult:{...task.downloadResult!,source_token:undefined}}));
          expect(opened()).toBeNull();
        }
        view.unmount();
        const reopened=render(show(asset)); await waitFor(()=>expect(opened()).not.toBeNull()); reopened.unmount();
      }
    } finally {crypto.mockRestore();}
  });

  it('installs a setup executable directly without a location button', async () => {
    const onInstall = vi.fn();
    const app = makeApp('Org/Tool', 'Tool', [makeAsset()]);
    render(<AppDetailModal app={app} isInstalled={false} platformLoading={false}
      onClose={() => {}} onInstall={onInstall} onLaunch={() => {}} />);
    expect(screen.queryByRole('button', { name: /安装位置|Install location/i })).toBeNull();
    await act(async () => fireEvent.click(screen.getByRole('button', { name: /^安装$|^Install$/i })));
    expect(onInstall).toHaveBeenCalledWith('Org/Tool', undefined, undefined);
  });

  it('installs a specified portable archive into the managed folder by default', async () => {
    const onInstall = vi.fn();
    const app = makeApp('Org/Tool', 'Tool', [makeAsset({ name: 'tool.zip', kind: 'portable_zip' })]);
    render(<AppDetailModal app={app} isInstalled={false} platformLoading={false}
      onClose={() => {}} onInstall={onInstall} onLaunch={() => {}} />);
    fireEvent.click(screen.getByRole('button', { name: /^安装$|^Install$/i }));
    await screen.findByText('~/apps/org-tool');
    fireEvent.click(screen.getByText(/确认安装|Confirm install/i));
    expect(onInstall).toHaveBeenCalledWith('Org/Tool', undefined, undefined, undefined, 'C:/apps/org-tool');
  });

  it('retires an open location review when the same package name points at a new release asset', async () => {
    const install=vi.fn(), source=makeAsset({name:'tool.zip',kind:'portable_zip',upstream_id:'123'});
    const show=(asset:ReleaseAsset)=><AppDetailModal app={makeApp('Org/Tool','Tool',[asset])} isInstalled={false}
      platformLoading={false} onClose={()=>{}} onInstall={install} onLaunch={()=>{}}/>;
    const view=render(show(source));
    fireEvent.click(screen.getByRole('button',{name:/^安装$|^Install$/i}));
    expect(await screen.findByText(/确认安装|Confirm install/i)).toBeTruthy();
    view.rerender(show({...source,upstream_id:'124',download_url:source.download_url+'?replacement'}));
    expect(screen.queryByText(/确认安装|Confirm install/i)).toBeNull();
    expect(install).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button',{name:/^安装$|^Install$/i}));
    await screen.findByText('~/apps/org-tool');
    fireEvent.click(screen.getByText(/确认安装|Confirm install/i));
    expect(install).toHaveBeenCalledTimes(1);
  });

  const openLocation = async (onInstall: (...args: unknown[]) => void) => {
    const app = makeApp('Org/Tool', 'Tool', [makeAsset({ name: 'tool.zip', kind: 'portable_zip' })]);
    render(<AppDetailModal app={app} isInstalled={false} platformLoading={false}
      onClose={() => {}} onInstall={onInstall as never} onLaunch={() => {}} />);
    fireEvent.click(screen.getByRole('button', { name: /^安装$|^Install$/i }));
    expect(await screen.findByRole('radiogroup', { name: /安装位置|Install location/i })).toBeTruthy();
    return () => screen.getByText(/确认安装|Confirm install/i) as HTMLButtonElement;
  };
  const change = (option: RegExp) => screen.getByRole('button', { name: option });

  it('shows where both choices go and installs into a changed portable folder', async () => {
    const onInstall = vi.fn();
    hooks.selectFolder.mockResolvedValueOnce(null).mockResolvedValueOnce('D:/Apps');
    const confirm = await openLocation(onInstall);
    expect(await screen.findByText('~/apps/org-tool')).toBeTruthy();
    expect(await screen.findByText('~/bin')).toBeTruthy();
    // 完整路径只在悬停时给出
    expect(screen.getByTitle('C:/apps/org-tool')).toBeTruthy();
    expect(screen.queryByRole('textbox')).toBeNull();
    const portable = change(/^(选择便携版目录|Select portable directory)$/);
    await act(async () => fireEvent.click(portable));
    expect(screen.getByText('~/apps/org-tool')).toBeTruthy();
    fireEvent.click(portable);
    expect(await screen.findByText('D:/Apps/org-tool')).toBeTruthy();
    fireEvent.click(confirm());
    expect(onInstall).toHaveBeenCalledWith('Org/Tool', 'tool.zip', 'D:/Apps', undefined, 'D:/Apps/org-tool');
  });

  it('installs into the configured shared directory without asking for a name', async () => {
    const onInstall = vi.fn();
    const confirm = await openLocation(onInstall);
    fireEvent.click(await screen.findByLabelText(/共享目录|Shared directory/i, { selector: 'input' }));
    fireEvent.click(confirm());
    expect(onInstall).toHaveBeenCalledWith('Org/Tool', 'tool.zip', undefined, 'shared', 'C:/bin');
  });

  it('requires a successful preview before dispatching an installation', async () => {
    const onInstall = vi.fn();
    let finish!: (path: { path: string; short: string }) => void;
    hooks.previewInstallDir.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    const confirm = await openLocation(onInstall);
    expect(confirm().disabled).toBe(true);
    fireEvent.click(confirm());
    expect(onInstall).not.toHaveBeenCalled();
    await act(async () => finish({ path: 'C:/apps/org-tool', short: '~/apps/org-tool' }));
    expect(confirm().disabled).toBe(false);
  });

  it('keeps a pending shared destination disabled until its refusal is visible', async () => {
    const onInstall = vi.fn();
    let refuse!: (error: Error) => void;
    hooks.previewInstallDir.mockResolvedValueOnce({ path: 'C:/apps/org-tool', short: '~/apps/org-tool' })
      .mockImplementationOnce(() => new Promise((_resolve, reject) => { refuse = reject; }));
    const confirm = await openLocation(onInstall);
    fireEvent.click(screen.getByLabelText(/共享目录|Shared directory/i, { selector: 'input' }));
    expect(confirm().disabled).toBe(true);
    fireEvent.click(confirm());
    await act(async () => refuse(new Error('Invalid shared directory')));
    expect(screen.getByRole('alert').textContent).toContain('Invalid shared directory');
    expect(confirm().disabled).toBe(true);
    expect(onInstall).not.toHaveBeenCalled();
  });

  it('shows only the Core-provided parent folder for a macOS application bundle', async () => {
    userAgentSpy?.mockReturnValue('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)');
    const onInstall = vi.fn();
    const asset = { name: 'Tool.app.zip', kind: 'portable_zip', os: 'macos' };
    const app = makeApp('Org/Tool', 'Tool', [makeAsset(asset)]);
    hooks.previewInstallDir.mockImplementation(async (_id, placement, dir) => {
      if (placement === 'shared') return null;
      const path = dir ?? '/Applications';
      return { path, short: path };
    });
    render(<AppDetailModal app={app} isInstalled={false} platformLoading={false}
      onClose={() => {}} onInstall={onInstall} onLaunch={() => {}} />);
    fireEvent.click(screen.getByRole('button', { name: /^安装$|^Install$/i }));
    expect(await screen.findByText('/Applications')).toBeTruthy();
    expect(screen.getAllByRole('radio')).toHaveLength(1);
    expect(hooks.previewInstallDir).toHaveBeenCalledWith('Org/Tool', 'portable', undefined, asset);
    hooks.selectFolder.mockResolvedValueOnce('/Users/test/Applications');
    fireEvent.click(change(/选择应用程序目录|Select applications folder/i));
    expect(await screen.findByText('/Users/test/Applications')).toBeTruthy();
    fireEvent.click(screen.getByText(/确认安装|Confirm install/i));
    expect(onInstall).toHaveBeenCalledWith('Org/Tool', asset.name, '/Users/test/Applications', undefined, '/Users/test/Applications');
  });

  it('blocks a shared directory the backend refuses and ignores a late earlier preview', async () => {
    const onInstall = vi.fn();
    const confirm = await openLocation(onInstall);
    await screen.findByText('~/bin');
    let finishFirst!: (dir: { path: string; short: string }) => void;
    hooks.selectFolder.mockResolvedValueOnce('D:/scoop/shims').mockResolvedValueOnce('D:/slow').mockResolvedValueOnce('D:/tools');
    hooks.previewInstallDir
      .mockRejectedValueOnce(new Error('managed by scoop'))
      .mockImplementationOnce(() => new Promise<{ path: string; short: string }>((resolve) => { finishFirst = resolve; }));
    const shared = change(/^(选择共享目录|Select shared directory)$/);
    // 点文件夹图标同时选中这一项
    fireEvent.click(shared);
    expect((await screen.findByRole('alert')).textContent).toContain('managed by scoop');
    expect(confirm().disabled).toBe(true);
    fireEvent.click(screen.getByLabelText(/便携版|Portable/i, { selector: 'input' }));
    expect(confirm().disabled).toBe(false);
    await act(async () => fireEvent.click(shared));
    expect(screen.getByText('D:/slow')).toBeTruthy();
    expect(confirm().disabled).toBe(true);
    fireEvent.click(confirm());
    expect(onInstall).not.toHaveBeenCalled();
    fireEvent.click(shared);
    expect(await screen.findByText('D:/tools')).toBeTruthy();
    await act(async () => finishFirst({ path: 'D:/slow', short: 'D:/slow' }));
    expect(screen.queryByText('D:/slow')).toBeNull();
    fireEvent.click(confirm());
    expect(onInstall).toHaveBeenCalledWith('Org/Tool', 'tool.zip', 'D:/tools', 'shared', 'D:/tools');
  });

  it('resets showAllAssets and isInstalling on app.id change and discards stale install error', async () => {
    let rejectInstallA!: (err: Error) => void;
    const onInstall = vi.fn(
      () =>
        new Promise<void>((_resolve, reject) => {
          rejectInstallA = reject;
        }),
    );

    const appA = makeApp('Org/AppA', 'App Alpha', [
      makeAsset({ name: 'alpha-x64.exe' }),
      makeAsset({ name: 'alpha-arm64.exe', arch: 'aarch64' }),
    ]);
    const appB = makeApp('Org/AppB', 'App Beta', [
      makeAsset({ name: 'beta-x64.exe' }),
      makeAsset({ name: 'beta-arm64.exe', arch: 'aarch64' }),
    ]);

    const { rerender, container } = render(
      <AppDetailModal
        app={appA}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={onInstall}
        onLaunch={() => {}}
      />,
    );

    // Expand asset list on App A
    const toggleBtn = screen.getByRole('button', { name: /资产|Assets/i });
    fireEvent.click(toggleBtn);
    expect(container.querySelector('.asset-list-scroll')).toBeTruthy();

    // Start installing App A
    const installBtn = screen.getByRole('button', { name: /^安装$|^Install$/i });
    fireEvent.click(installBtn);
    expect(onInstall).toHaveBeenCalledWith('Org/AppA', undefined, undefined);

    // Switch in-place to App B before App A install finishes
    rerender(
      <AppDetailModal
        app={appB}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={onInstall}
        onLaunch={() => {}}
      />,
    );

    // showAllAssets and isInstalling must both reset for App B
    expect(container.querySelector('.asset-list-scroll')).toBeNull();
    const installBtnB = screen.getByRole('button', { name: /^安装$|^Install$/i }) as HTMLButtonElement;
    expect(installBtnB.disabled).toBe(false);

    // Reject App A's install after switch — App B must NOT display App A's error
    await act(async () => {
      rejectInstallA(new Error('App A boom'));
      await Promise.resolve();
    });
    expect(screen.queryByText(/App A boom/)).toBeNull();
  });

  it('uses the refreshed host capability and ignores the old app refresh completion', async () => {
    let finishOld!: () => void;
    const onRefresh = vi.fn(() => new Promise<void>(resolve => { finishOld = resolve; }));
    const onInstall = vi.fn();
    const blocked = makeAsset({ actions: { install: 'missing_package_tool', update: 'missing_package_tool', download: 'available', uninstall: 'requires_inspection' } });
    const ready = makeAsset({ actions: { ...blocked.actions!, install: 'available', update: 'requires_inspection' } });
    const appA = makeApp('org/old-capability', 'Old capability', [blocked]);
    const appB = makeApp('org/live-capability', 'Current capability', [blocked]);
    const modal = (app: ReturnType<typeof makeApp>) => <AppDetailModal
      app={app} isInstalled={false} platformLoading={false}
      onClose={() => {}} onRefresh={onRefresh} onInstall={onInstall} onLaunch={() => {}} />;
    const { rerender, container } = render(modal(appA));
    expect(screen.queryByRole('button', { name: /^安装$|^Install$/i })).toBeNull();
    fireEvent.click(container.querySelector('.modal-actions-header button') as HTMLButtonElement);
    await waitFor(() => expect(onRefresh).toHaveBeenCalledWith(appA.id));
    rerender(modal(appB));
    expect(screen.queryByRole('button', { name: /^安装$|^Install$/i })).toBeNull();
    rerender(modal({ ...appB, releases: [ready] }));
    await act(async () => finishOld());
    await act(async () => fireEvent.click(screen.getByRole('button', { name: /^安装$|^Install$/i })));
    expect(onInstall).toHaveBeenCalledTimes(1);
    expect(onInstall).toHaveBeenCalledWith(appB.id, undefined, undefined);
  });

  it('discards stale downloadAsset result and refresh notice after switching apps', async () => {
    let resolveDownloadA!: (v: { file_path: string; file_name: string }) => void;
    hooks.downloadAsset.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveDownloadA = resolve;
        }),
    );

    let resolveRefreshA!: () => void;
    const onRefresh = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveRefreshA = resolve;
        }),
    );

    const appA = makeApp('org/apk-a', 'APK Alpha', [
      makeAsset({ name: 'alpha.apk', os: 'android', arch: 'universal', kind: 'apk' }),
    ]);
    const appB = makeApp('org/apk-b', 'APK Beta', [
      makeAsset({ name: 'beta.apk', os: 'android', arch: 'universal', kind: 'apk' }),
    ]);

    const { rerender, container } = render(
      <AppDetailModal
        app={appA}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
        onRefresh={onRefresh}
      />,
    );

    // Trigger download-only and refresh on App A
    const downloadBtnA = screen.getByRole('button', { name: /下载|Download/i });
    fireEvent.click(downloadBtnA);
    const refreshBtnA = container.querySelector('.modal-actions-header button') as HTMLButtonElement;
    fireEvent.click(refreshBtnA);

    await waitFor(() => {
      expect(hooks.downloadAsset).toHaveBeenCalledWith('org/apk-a', 'alpha.apk');
      expect(onRefresh).toHaveBeenCalledWith('org/apk-a');
    });

    // Switch in-place to App B before either settles
    rerender(
      <AppDetailModal
        app={appB}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
        onRefresh={onRefresh}
      />,
    );

    await act(async () => {
      resolveDownloadA({ file_path: 'C:/Downloads/alpha.apk', file_name: 'alpha.apk' });
      resolveRefreshA();
      await Promise.resolve();
    });

    // App B must NOT show App A's "Open folder" button or refresh success notice
    expect(screen.queryByRole('button', { name: /目录|Folder/i })).toBeNull();
    expect(container.querySelector('.modal-tag-success')).toBeNull();
  });

  it('shows Cancel Download button during active download (install & download-only) and hides it during installing', () => {
    const onCancelDownload = vi.fn();
    const installAppModel = makeApp('eugeny/tabby', 'Tabby', [makeAsset({ name: 'tabby-setup.exe' })]);
    const { rerender } = render(
      <AppDetailModal
        app={installAppModel}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
        onCancelDownload={onCancelDownload}
        activeDownloadTask={{
          appId: 'eugeny/tabby',
          rawAppId: 'eugeny/tabby',
          appName: 'Tabby',
          assetName: 'tabby-setup.exe',
          mode: 'install',
          status: 'downloading',
          downloadedBytes: 512 * 1024,
          totalBytes: 1024 * 1024,
          speedBytesPerSec: 2 * 1024 * 1024,
          startedAt: 1000,
        }}
      />,
    );

    expect(screen.getByText(/2\.0 MB\/s/)).toBeTruthy();
    const cancelBtn = screen.getByRole('button', { name: '取消' }) as HTMLButtonElement;
    expect(cancelBtn.disabled).toBe(false);
    fireEvent.click(cancelBtn);
    expect(onCancelDownload).toHaveBeenCalledWith('eugeny/tabby');

    // 取消中置灰
    rerender(
      <AppDetailModal
        app={installAppModel}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
        onCancelDownload={onCancelDownload}
        activeDownloadTask={{
          appId: 'eugeny/tabby',
          rawAppId: 'eugeny/tabby',
          appName: 'Tabby',
          assetName: 'tabby-setup.exe',
          mode: 'install',
          status: 'downloading',
          downloadedBytes: 512 * 1024,
          totalBytes: 1024 * 1024,
          speedBytesPerSec: 0,
          isCancelling: true,
          startedAt: 1000,
        }}
      />,
    );
    const cancellingBtn = screen.getByRole('button', { name: '取消中' }) as HTMLButtonElement;
    expect(cancellingBtn.disabled).toBe(true);

    // 进入安装阶段隐藏取消下载按钮
    rerender(
      <AppDetailModal
        app={installAppModel}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
        onCancelDownload={onCancelDownload}
        activeDownloadTask={{
          appId: 'eugeny/tabby',
          rawAppId: 'eugeny/tabby',
          appName: 'Tabby',
          assetName: 'tabby-setup.exe',
          mode: 'install',
          status: 'installing',
          downloadedBytes: 1024 * 1024,
          totalBytes: 1024 * 1024,
          speedBytesPerSec: 0,
          startedAt: 1000,
        }}
      />,
    );
    expect(screen.queryByRole('button', { name: /^取消$|^取消中$/ })).toBeNull();

    // 仅下载模式同样支持取消下载
    const apkApp = makeApp('acme/apk', 'APK', [
      makeAsset({ name: 'acme.apk', os: 'android', arch: 'universal', kind: 'apk' }),
    ]);
    rerender(
      <AppDetailModal
        app={apkApp}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
        onCancelDownload={onCancelDownload}
        activeDownloadTask={{
          appId: 'acme/apk',
          rawAppId: 'acme/apk',
          appName: 'APK',
          assetName: 'acme.apk',
          mode: 'download_only',
          status: 'downloading',
          downloadedBytes: 100,
          totalBytes: 1000,
          speedBytesPerSec: 100,
          startedAt: 1000,
        }}
      />,
    );
    expect(screen.getByRole('button', { name: '取消' })).toBeTruthy();

    // 已安装应用的更新下载同样显示取消下载按钮
    const installedApp = makeApp('eugeny/tabby', 'Tabby', [makeAsset({ name: 'tabby-setup.exe' })]);
    rerender(
      <AppDetailModal
        app={installedApp}
        isInstalled={true}
        isManaged={true}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
        onCancelDownload={onCancelDownload}
        activeDownloadTask={{
          appId: 'eugeny/tabby',
          rawAppId: 'eugeny/tabby',
          appName: 'Tabby',
          assetName: 'tabby-setup.exe',
          mode: 'update',
          status: 'downloading',
          downloadedBytes: 200,
          totalBytes: 1000,
          speedBytesPerSec: 100,
          startedAt: 1000,
        }}
      />,
    );
    const updateCancelBtn = screen.getByRole('button', { name: '取消' });
    fireEvent.click(updateCancelBtn);
    expect(onCancelDownload).toHaveBeenLastCalledWith('eugeny/tabby');
  });

  it('does not surface error banner when install/download rejects with Error(download-cancelled:...)', async () => {
    const onInstall = vi.fn(async () => {
      throw new Error('download-cancelled: aborted');
    });
    const app = makeApp('Org/Cancel', 'Cancel App', [makeAsset({ name: 'cancel.exe' })]);
    render(
      <AppDetailModal
        app={app}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={onInstall}
        onLaunch={() => {}}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /^安装$|^Install$/i }));
    await waitFor(() => {
      expect(onInstall).toHaveBeenCalled();
    });
    expect(screen.queryByText(/download-cancelled:/)).toBeNull();
  });
});
