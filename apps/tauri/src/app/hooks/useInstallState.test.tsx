import { DownloadTaskRow } from '../../views/InstalledView/DownloadTaskRow';
import i18n from '../../i18n';
/** 测试 `useInstallState` 的安装/卸载、无校验资产确认门禁与加载错误状态。 */
import { LocalCatalogDetail } from '../../components/AppDetailModal/CatalogDetail';
import { ModalShell } from '../../components/ModalShell';
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DownloadAssetResult, DownloadProgressPayload, InstalledApp } from '../../types';
import { DOWNLOAD_CANCELLED_MARKER, UNVERIFIED_ASSET_MARKER } from '../../services/api';

function openOverlay(place: string, app: string) {
  return place === 'covered' ? render(<ModalShell layer="confirm">Cover</ModalShell>)
    : place === 'catalog' ? render(<LocalCatalogDetail item={{ id: app, name: 'Tool', description: 'Public',
      release_repo: app, license: 'MIT', latest_version: null, platforms: null }} back={vi.fn()} />) : null;
}

const assetFileName = 'backend-selected-x64.zip';
const token = 'a'.repeat(64);
const gateError = `${UNVERIFIED_ASSET_MARKER} fixture\ninstall-asset:${JSON.stringify(assetFileName)}\ninstall-approval:${token}`;

const mocks = vi.hoisted(() => ({
  installApp: vi.fn(),
  downloadAsset: vi.fn(),
  cancelDownload: vi.fn(async () => true),
  onDownloadProgress: vi.fn(async (cb: (p: DownloadProgressPayload) => void) => {
    mocks.progressCb = cb;
    return () => {
      mocks.progressCb = undefined;
    };
  }),
  progressCb: undefined as ((p: DownloadProgressPayload) => void) | undefined,
  launchApp: vi.fn(async () => {}),
  uninstallApp: vi.fn(async (): Promise<import('../../services/api/installer').UninstallOutcome> => ({ kind: 'done' as const, candidates: [], items: [], warning: null, token: '' })),
  revokeReview: vi.fn(async () => true),
  previewFileConsent: vi.fn(async (): Promise<import('../../services/api/installer').ActionPreview | null> => null),
  previewUninstall: vi.fn(async (id: string, purge = false) => ({
    kind: 'confirm' as const, app_id: id, name: 'Atlas', source: 'deb', version: '1',
    target: '/opt/atlas', package: 'atlas:amd64', purge, token: purge ? 'purge' : id,
  })),
  unmanageApp: vi.fn(async () => {}),
  reconciledInstallAttempts: vi.fn(async () => new Map<string, number>()),
  getInstalledApps: vi.fn(async (): Promise<InstalledApp[]> => []),
  probeAppVersion: vi.fn(async (): Promise<string> => '1.2.3'),
  setAppVersion: vi.fn(async (_id: string, version: string): Promise<string> => version.trim()),
}));

vi.mock('../../services/api', async () => {
  const actual = await vi.importActual<typeof import('../../services/api')>('../../services/api');
  return {
    ...actual,
    tauriApi: new Proxy(actual.tauriApi, {
      get: (target, prop) => {
        if (prop === 'installApp') return mocks.installApp;
        if (prop === 'downloadAsset') return mocks.downloadAsset;
        if (prop === 'cancelDownload') return mocks.cancelDownload;
        if (prop === 'onDownloadProgress') return mocks.onDownloadProgress;
        if (prop === 'launchApp') return mocks.launchApp;
        if (prop === 'previewFileConsent') return mocks.previewFileConsent;
        if (prop === 'previewUninstall') return mocks.previewUninstall;
        if (prop === 'revokeReview') return mocks.revokeReview;
        if (prop === 'uninstallApp') return mocks.uninstallApp;
        if (prop === 'unmanageApp') return mocks.unmanageApp;
        if (prop === 'reconciledInstallAttempts') return mocks.reconciledInstallAttempts;
        if (prop === 'getInstalledApps') return mocks.getInstalledApps;
        if (prop === 'probeAppVersion') return mocks.probeAppVersion;
        if (prop === 'setAppVersion') return mocks.setAppVersion;
        return (target as Record<string | symbol, unknown>)[prop];
      },
    }),
  };
});

import { useInstallState } from './useInstallState';

function makeInstalled(id: string, over: Partial<InstalledApp> = {}): InstalledApp {
  return {
    app_id: id,
    app_name: `${id} App`,
    version: '1.0.0',
    installed_at: 1700000000,
    install_method: 'installer',
    install_path: 'C:\\test',
    asset_name: 'setup.exe',
    asset_sha256: 'ab'.repeat(32),
    ...over,
  };
}

function renderInstall(currentView = 'home') {
  // spies 与 hook 入参对象分离：断言面恒为 vi.fn（无联合类型）。
  const spies = {
    showToast: vi.fn(),
    onAppRemoved: vi.fn(),
  };
  const rendered = renderHook(
    (props: { currentView: string }) =>
      useInstallState({
        currentView: props.currentView,
        apps: [],
        showToast: spies.showToast,
        onAppRemoved: spies.onAppRemoved,
        t: ((key: string, opts?: Record<string, unknown>) =>
          `${key}${opts ? ` ${JSON.stringify(opts)}` : ''}`) as never,
      } as Parameters<typeof useInstallState>[0]),
    { initialProps: { currentView } },
  );
  return { rendered, deps: spies };
}

afterEach(cleanup);

beforeEach(() => {
  vi.clearAllMocks();
  mocks.getInstalledApps.mockResolvedValue([]);
});

describe('useInstallState：安装流', () => {
  it('失败只在当前详情中提示，切换应用后到达的失败仍发通知', async () => {
    const { rendered, deps } = renderInstall();
    const detail = render(<ModalShell detailAppId="ACME/Tool">Tool</ModalShell>);
    mocks.installApp.mockRejectedValueOnce('setup failed');
    await act(async () => {
      await expect(rendered.result.current.handleInstallApp('acme/tool')).rejects.toBe('setup failed');
    });
    expect(rendered.result.current.downloadTasksStore.getTask('acme/tool')?.message).toBe('setup failed');
    expect(deps.showToast).not.toHaveBeenCalled();

    let reject!: (reason: string) => void;
    mocks.installApp.mockImplementationOnce(() => new Promise((_, fail) => { reject = fail; }));
    let retry!: Promise<void>;
    act(() => { retry = rendered.result.current.handleInstallApp('acme/tool'); });
    detail.rerender(<ModalShell detailAppId="acme/other">Other</ModalShell>);
    await act(async () => {
      reject('late failure');
      await expect(retry).rejects.toBe('late failure');
    });
    expect(deps.showToast).toHaveBeenCalledExactlyOnceWith(expect.stringContaining('late failure'), 'error');
  });

  it('详情被遮盖或关闭时，后台仅下载失败仍提示一次，重开后由详情提示', async () => {
    const { rendered, deps } = renderInstall();
    const detail = render(<ModalShell detailAppId="acme/tool">Tool</ModalShell>);
    const overlay = render(<ModalShell>Developer</ModalShell>);
    const fail = async () => {
      mocks.downloadAsset.mockRejectedValueOnce('connection lost');
      await act(async () => {
        await expect(rendered.result.current.handleDownloadAsset('acme/tool')).rejects.toBe('connection lost');
      });
    };
    await fail();
    expect(deps.showToast).toHaveBeenCalledExactlyOnceWith(expect.stringContaining('connection lost'), 'error');
    overlay.unmount();
    await fail();
    expect(deps.showToast).toHaveBeenCalledTimes(1);
    expect(rendered.result.current.downloadTasksStore.getTasks()[0].message).toBe('connection lost');
    detail.unmount();
    await fail();
    expect(deps.showToast).toHaveBeenCalledTimes(2);
  });

  it.each([true, false])('确认层遮挡详情，挂载顺序为 confirmFirst=%s 时只通知一次', async (confirmFirst) => {
    const { rendered, deps } = renderInstall();
    const confirm = () => render(<ModalShell layer="confirm">Confirm</ModalShell>);
    const detail = () => render(<ModalShell detailAppId="org/tool">Tool</ModalShell>);
    if (confirmFirst) { confirm(); detail(); } else { detail(); confirm(); }
    const cancelled = { kind: 'cancelled', stage: 'installer' };
    mocks.installApp.mockRejectedValueOnce(cancelled);
    await act(async () => {
      await expect(rendered.result.current.handleInstallApp('org/tool')).rejects.toBe(cancelled);
    });
    expect(deps.showToast).toHaveBeenCalledTimes(1);
    expect(rendered.result.current.downloadTasksStore.getTasks()[0].status).toBe('cancelled');
  });

  it.each([
    ['download', 'download', 'toast.download_cancelled'],
    ['install', 'authorization', 'toast.authorization_cancelled'],
    ['update', 'installer', 'toast.install_cancelled'],
  ] as const)('%s routes the %s cancellation once at the actual visible details', async (mode, stage, key) => {
    for (const place of ['inline', 'covered', 'closed', 'other', 'catalog'] as const) {
      const { rendered, deps } = renderInstall();
      const app = 'org/tool';
      const detail = render(<ModalShell detailAppId={app}>Tool</ModalShell>);
      const cancelled = { kind: 'cancelled', stage };
      let finish!: (e: unknown) => void;
      (mode === 'download' ? mocks.downloadAsset : mocks.installApp).mockImplementationOnce(
        () => new Promise((_resolve, fail) => { finish = fail; }));
      let command!: Promise<unknown>;
      act(() => { command = mode === 'download' ? rendered.result.current.handleDownloadAsset(app)
        : mode === 'install' ? rendered.result.current.handleInstallApp(app) : rendered.result.current.handleUpdateApp(app); });
      await waitFor(() => expect(finish).toEqual(expect.any(Function)));
      const over = openOverlay(place, app);
      if (place === 'closed') detail.unmount();
      if (place === 'other') detail.rerender(<ModalShell detailAppId="org/other">Other</ModalShell>);
      await act(async () => { finish(cancelled); await command.catch(() => undefined); });
      if (place === 'inline') expect(deps.showToast).not.toHaveBeenCalled();
      else expect(deps.showToast).toHaveBeenCalledExactlyOnceWith(key, 'info');
      expect(rendered.result.current.downloadTasksStore.getTask(app)).toMatchObject({status: 'cancelled', cancellationStage: stage});
      over?.unmount();
      if (place !== 'closed') detail.unmount();
      rendered.unmount();
    }
  });

  it('后台页中已挂载的详情不能吞掉迟到的操作结果', async () => {
    const { rendered, deps } = renderInstall();
    const detail = render(<ModalShell detailAppId="org/tool">Tool</ModalShell>);
    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
    try {
      mocks.installApp.mockRejectedValueOnce('background failure');
      await act(async () => {
        await expect(rendered.result.current.handleInstallApp('org/tool')).rejects.toBe('background failure');
      });
      expect(deps.showToast).toHaveBeenCalledTimes(1);
      expect(rendered.result.current.downloadTasksStore.getTasks()[0].message).toBe('background failure');
      visibility.mockReturnValue('visible');
      detail.unmount();
      render(<ModalShell detailAppId="org/tool">Tool</ModalShell>);
      expect(deps.showToast).toHaveBeenCalledTimes(1);
    } finally {
      visibility.mockRestore();
    }
  });

  it.each(['download', 'install', 'update'] as const)('%s refusal keeps its operation and hides bridge fields in task and notification', async mode => {
    const {rendered, deps} = renderInstall();
    const id = 'org/tool', reason = 'vendor authorization denied (1602)';
    const privateLine = '\ninstall-approval:' + token;
    const dto = {kind:'package_command', operation:mode, stage:'system_handoff', reason_code:'authorization_or_start',
      tool:'pkexec', exit_code:127, diagnostic:reason + privateLine, message:reason + privateLine};
    (mode === 'download' ? mocks.downloadAsset : mocks.installApp).mockRejectedValueOnce(dto);
    await act(async () => {
      const run = mode === 'download' ? rendered.result.current.handleDownloadAsset(id)
        : mode === 'update' ? rendered.result.current.handleUpdateApp(id) : rendered.result.current.handleInstallApp(id);
      await run.catch(() => undefined);
    });
    const task = rendered.result.current.downloadTasksStore.getTask(id)!;
    expect(task).toMatchObject({status:'error', message:reason, packageFailure:{operation:mode,
      reason_code:'authorization_or_start', message:reason, diagnostic:reason}});
    expect(JSON.stringify(task)).not.toContain(token);
    const toast = deps.showToast.mock.calls;
    expect(toast).toHaveLength(1);
    const key = {download:'toast.asset_download_failed',install:'toast.install_failed',update:'toast.update_failed'}[mode];
    expect(toast[0][0]).toContain(key);
    expect(toast[0][1]).toBe('error');
    expect(JSON.stringify(toast)).not.toContain(token);
  });

  it.each(['download', 'install', 'update'] as const)('%s non-cancelled results respect current visibility and do not replay', async mode => {
    for (const succeeds of [true, false]) for (const place of ['inline', 'covered', 'closed', 'other', 'catalog']) {
      const { rendered, deps } = renderInstall();
      const app = 'org/tool';
      const detail = render(<ModalShell detailAppId={app}>Tool</ModalShell>);
      let settle!: () => void;
      const failure = { kind:'package_command',stage:'system_handoff',reason_code:'process_exit',operation:mode,
        tool:'dpkg',exit_code:2,diagnostic:'vendor dependency missing (1602)',message:'dpkg: vendor dependency missing (1602)' };
      (mode === 'download' ? mocks.downloadAsset : mocks.installApp).mockImplementationOnce(() =>
        new Promise((resolve, reject) => { settle = () => succeeds ? resolve(mode === 'download' ?
          {file_path:'/tmp/tool',file_name:'tool',dir:'/tmp',sha256:'',verified:false} : makeInstalled(app)) : reject(failure); }));
      let pending!: Promise<unknown>;
      act(() => { pending = mode === 'download' ? rendered.result.current.handleDownloadAsset(app)
        : mode === 'install' ? rendered.result.current.handleInstallApp(app) : rendered.result.current.handleUpdateApp(app); });
      await waitFor(() => expect(settle).toEqual(expect.any(Function)));
      const cover = openOverlay(place, app);
      if (place === 'closed') detail.unmount();
      if (place === 'other') detail.rerender(<ModalShell detailAppId="org/other">Other</ModalShell>);
      await act(async () => { settle(); await pending.catch(() => undefined); });
      const count = Number(place !== 'inline');
      expect(deps.showToast).toHaveBeenCalledTimes(count);
      if (count) expect(deps.showToast).toHaveBeenCalledExactlyOnceWith(
        succeeds ? expect.any(String) : expect.stringContaining(failure.message), succeeds ? 'success' : 'error');
      if (!succeeds) expect(rendered.result.current.downloadTasksStore.getTask(app)?.message).toBe(failure.message);
      cover?.unmount();
      if (place !== 'closed') detail.unmount();
      const reopened = render(<ModalShell detailAppId={app}>Tool again</ModalShell>);
      act(() => { mocks.progressCb?.({task_id:app,state:'error',downloaded_bytes:0,total_bytes:0,speed_bytes_per_sec:0}); });
      expect(deps.showToast).toHaveBeenCalledTimes(count);
      reopened.unmount();
      rendered.unmount();
    }
  });

  it.each(['download', 'install'] as const)('%s 迟到响应头超时保持原因，下一次正确下载清掉旧失败', async (mode) => {
    const { rendered, deps } = renderInstall();
    const reason = '等待响应头超时';
    if (mode === 'download') mocks.downloadAsset.mockRejectedValueOnce(reason);
    else mocks.installApp.mockRejectedValueOnce(reason);
    await act(async () => { await expect(mode === 'download'
      ? rendered.result.current.handleDownloadAsset('org/tool')
      : rendered.result.current.handleInstallApp('org/tool')).rejects.toBe(reason); });
    expect(rendered.result.current.downloadTasksStore.getTask('org/tool')).toMatchObject({ status: 'error', message: reason });
    expect(deps.showToast).toHaveBeenCalledExactlyOnceWith(expect.stringContaining(reason), 'error');
    mocks.downloadAsset.mockResolvedValueOnce({ file_path: '/cache/tool', file_name: 'tool', dir: '/cache', sha256: 'a'.repeat(64), verified: true });
    await act(async () => { await rendered.result.current.handleDownloadAsset('org/tool'); });
    const next = rendered.result.current.downloadTasksStore.getTask('org/tool');
    expect(next).toMatchObject({status: 'completed', downloadResult: { verified: true }, filePath: '/cache/tool'});
    expect(next?.message).not.toBe(reason);
  });

  it.each([
    ['download', 'toast.asset_download_failed'],
    ['install', 'toast.install_failed'],
    ['update', 'toast.update_failed'],
    ['batch', null],
  ] as const)('%s retains the real package cause and exactly one operation heading', async (action, summary) => {
    const { rendered, deps } = renderInstall();
    const operation = action === 'batch' ? 'update' : action;
    const failure = { kind: 'package_command', stage: 'system_handoff', reason_code: 'process_exit',
      operation, tool: 'dpkg', exit_code: 2, diagnostic: 'dependency missing (vendor 1602，配置中止)',
      message: 'dpkg (exit 2): dependency missing (vendor 1602，配置中止)' };
    (action === 'download' ? mocks.downloadAsset : mocks.installApp).mockRejectedValueOnce(failure);
    await act(async () => {
      const call = action === 'download' ? rendered.result.current.handleDownloadAsset('org/tool')
        : action === 'install' ? rendered.result.current.handleInstallApp('org/tool')
        : action === 'update' ? rendered.result.current.handleUpdateApp('org/tool')
        : rendered.result.current.handleBatchUpdateApp('org/tool');
      await call.catch(() => undefined);
    });
    expect(rendered.result.current.downloadTasksStore.getTask('org/tool')).toMatchObject({status: 'error', packageFailure: failure, message: failure.message});
    if (!summary) expect(deps.showToast).not.toHaveBeenCalled();
    else {
      expect(deps.showToast).toHaveBeenCalledExactlyOnceWith(expect.stringContaining(summary), 'error');
      expect(deps.showToast.mock.calls[0][0].split('dependency missing')).toHaveLength(2);
      expect(deps.showToast.mock.calls[0][0].split(summary)).toHaveLength(2);
    }
  });

  it.each(['inline', 'background', 'batch'] as const)('retains a failed update preflight in %s without starting the transfer', async where => {
    const { rendered, deps } = renderInstall();
    if (where === 'inline') render(<ModalShell detailAppId="acme/tool">Tool</ModalShell>);
    mocks.previewFileConsent.mockRejectedValueOnce(new Error('Cannot inspect existing file'));
    await act(async () => {
      const run = where === 'batch' ? rendered.result.current.handleBatchUpdateApp : rendered.result.current.handleUpdateApp;
      if (where === 'batch') await expect(run('acme/tool')).rejects.toThrow('Cannot inspect existing file');
      else await run('acme/tool');
    });
    expect(mocks.installApp).not.toHaveBeenCalled();
    expect(rendered.result.current.downloadTasksStore.getTask('acme/tool')).toMatchObject({
      status: 'error', mode: 'update', message: 'Cannot inspect existing file',
    });
    expect(deps.showToast).toHaveBeenCalledTimes(where === 'background' ? 1 : 0);
  });

  it.each([
    ['pkg-gui', '/Applications/Fixture.app/Contents/MacOS/Fixture', 'pkg'],
    ['pkg-cli', '/usr/local/bin/fixture', 'pkg'],
    ['msi-user', 'C:/Users/Test/AppData/Local/Programs/Fixture/Fixture.exe', 'msi'],
    ['msi-machine', 'C:/Program Files/Fixture/Fixture.exe', 'msi'],
  ])('keeps old system installer %s until the exact late installation receipt', async (variant, path, method) => {
    const { rendered } = renderInstall();
    const id = 'sample/' + variant;
    const first = makeInstalled(id, { version: '1.0', install_method: method, install_path: path, asset_name: 'Fixture.' + method });
    mocks.getInstalledApps.mockResolvedValue([first]);
    await act(async () => { await rendered.result.current.loadInstalledApps(true); });
    for (const [error, status] of [
      [{ kind: 'cancelled', stage: 'authorization' }, 'cancelled'],
      [new Error('无法拉起系统安装程序'), 'error'],
      [Object.assign(new Error('安装器已结束，仍待核对'), { kind: 'install_needs_verification', attemptId: 77 }), 'install_needs_verification'],
    ] as const) {
      mocks.installApp.mockRejectedValueOnce(error);
      await act(async () => { await rendered.result.current.handleUpdateApp(id, first.asset_name); });
      expect(rendered.result.current.downloadTasksStore.getTask(id)?.status).toBe(status);
      expect(rendered.result.current.installedApps.find(row => row.app_id === id)?.version).toBe('1.0');
    }
    // A native invoke returns a fresh deserialized list even when its rows are unchanged.
    const reads = mocks.reconciledInstallAttempts.mock.calls.length;
    mocks.getInstalledApps.mockResolvedValueOnce([{ ...first }]);
    mocks.reconciledInstallAttempts.mockResolvedValueOnce(new Map([[id, 76]]));
    await act(async () => { await rendered.result.current.loadInstalledApps(true); });
    expect(mocks.reconciledInstallAttempts).toHaveBeenCalledTimes(reads + 1);
    expect(rendered.result.current.downloadTasksStore.getTask(id)?.status).toBe('install_needs_verification');
    mocks.reconciledInstallAttempts.mockResolvedValueOnce(new Map([[id, 77]]));
    mocks.getInstalledApps.mockResolvedValueOnce([{ ...first, version: '2.0' }]);
    await act(async () => { await rendered.result.current.loadInstalledApps(true); });
    expect(rendered.result.current.downloadTasksStore.getTask(id)).toBeUndefined();
    expect(rendered.result.current.installedApps.find(row => row.app_id === id)).toMatchObject({
      version: '2.0', install_method: method, install_path: path,
    });
    expect(mocks.installApp).toHaveBeenCalledTimes(3);
  });

  it.each(['restart_required', 'install_needs_verification'])('inventory only clears the exact committed %s attempt', async kind => {
    const { rendered } = renderInstall();
    const id = 'acme/reboot';
    mocks.installApp.mockRejectedValueOnce(Object.assign(new Error('pending'), { kind, attemptId: 77 }));
    mocks.reconciledInstallAttempts.mockResolvedValueOnce(new Map([[id, 76]]));
    await act(async () => { await rendered.result.current.handleUpdateApp(id); });
    expect(rendered.result.current.downloadTasksStore.getTask(id)?.status).toBe(kind);
    // Existing file/version, absent proof and a stale attempt do not resolve the receipt.
    mocks.getInstalledApps.mockResolvedValue([makeInstalled(id)]);
    await act(async () => { await rendered.result.current.loadInstalledApps(true); });
    expect(rendered.result.current.downloadTasksStore.getTask(id)?.status).toBe(kind);
    mocks.reconciledInstallAttempts.mockResolvedValueOnce(new Map([[id, 77]]));
    mocks.getInstalledApps.mockResolvedValueOnce([makeInstalled(id, {version: '2.0'})]);
    await act(async () => { await rendered.result.current.loadInstalledApps(true); });
    expect(rendered.result.current.downloadTasksStore.getTask(id)).toBeUndefined();
    expect(mocks.installApp).toHaveBeenCalledTimes(1);
  });

  it('授权取消只在详情显示，包含取消字样的安装错误仍计入批量失败', async () => {
    const { rendered, deps } = renderInstall();
    render(<ModalShell detailAppId="acme/tool">Tool</ModalShell>);
    const cancelled = { kind: 'cancelled', stage: 'authorization' };
    mocks.installApp.mockRejectedValueOnce(cancelled);
    await act(async () => {
      await expect(rendered.result.current.handleInstallApp('acme/tool')).rejects.toBe(cancelled);
    });
    expect(rendered.result.current.downloadTasksStore.getTasks()[0]).toMatchObject({
      status: 'cancelled', cancellationStage: 'authorization', message: undefined,
    });
    const failure = '无法核实安装结果，请取消纳管后重试；厂商返回 1602，处理已中止';
    mocks.installApp.mockRejectedValueOnce(failure).mockRejectedValueOnce(cancelled);
    await act(async () => {
      await expect(rendered.result.current.handleBatchInstallApp('acme/tool')).rejects.toBe(failure);
      await expect(rendered.result.current.handleBatchInstallApp('acme/other')).resolves.toBe('cancelled');
    });
    expect(rendered.result.current.downloadTasksStore.getTask('acme/tool')).toMatchObject({ status: 'error', message: failure });
    expect(deps.showToast).not.toHaveBeenCalled();
  });

  it('共享目录重试校验确认时保留原目标文件名', async () => {
    const { rendered } = renderInstall();
    mocks.installApp.mockRejectedValueOnce(new Error(gateError)).mockResolvedValueOnce(makeInstalled('acme/tool'));
    await act(async () => rendered.result.current.handleInstallApp('acme/tool', 'tool.zip', '/bin', 'shared'));
    act(() => rendered.result.current.confirmUnverifiedInstall());
    await waitFor(() => expect(mocks.installApp).toHaveBeenLastCalledWith('acme/tool', { assetName: 'tool.zip', customInstallDir: '/bin', allowUnverified: true, mode: 'install', approval: token, placement: 'shared' }));
  });

  it('成功：列表大小写不敏感去重替换 + success toast', async () => {
    const { rendered, deps } = renderInstall();
    rendered.result.current.setInstalledApps([makeInstalled('ACME/Atlas', { app_name: 'Old Atlas' })]);
    mocks.installApp.mockResolvedValue(makeInstalled('acme/atlas', { app_name: 'Atlas' }));

    await act(async () => {
      await rendered.result.current.handleInstallApp('acme/atlas');
    });

    expect(mocks.installApp).toHaveBeenCalledWith('acme/atlas', { quickInstall: true, mode: 'install' });

    expect(rendered.result.current.installedApps).toHaveLength(1);
    expect(rendered.result.current.installedApps[0].app_name).toBe('Atlas');
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('toast.install_success'), 'success');
    expect(rendered.result.current.installingAppIds.size).toBe(0);
  });

  it('在途去重：同 id 第二次调用直接忽略', async () => {
    const { rendered } = renderInstall();
    let release: ((v: InstalledApp) => void) | undefined;
    mocks.installApp.mockImplementation(
      () => new Promise<InstalledApp>((resolve) => { release = resolve; }),
    );

    let first!: Promise<void>;
    act(() => {
      first = rendered.result.current.handleInstallApp('acme/atlas');
    });
    await act(async () => {
      await rendered.result.current.handleInstallApp('acme/atlas');
    });

    expect(mocks.installApp).toHaveBeenCalledWith('acme/atlas', { quickInstall: true, mode: 'install' });
    expect(mocks.installApp).toHaveBeenCalledTimes(1);

    await act(async () => {
      release?.(makeInstalled('acme/atlas'));
      await first;
    });
  });

  it(`D3 门禁：${UNVERIFIED_ASSET_MARKER} 前缀 → 挂起待确认，非失败态`, async () => {
    const { rendered, deps } = renderInstall();
    mocks.installApp.mockRejectedValue(gateError);

    await act(async () => {
      await expect(
        rendered.result.current.handleInstallApp('acme/atlas', 'setup.exe', 'C:\\dir'),
      ).resolves.toBeUndefined();
    });

    expect(deps.showToast).not.toHaveBeenCalled();
    expect(rendered.result.current.unverifiedInstallPrompt).toEqual({
      id: 'acme/atlas',
      assetName: 'setup.exe',
      assetFileName,
      customInstallDir: 'C:\\dir',
    });
    expect(rendered.result.current.installingAppIds.size).toBe(0);

    act(() => {
      rendered.result.current.dismissUnverifiedInstall();
    });
    expect(rendered.result.current.unverifiedInstallPrompt).toBeNull();
  });

  it('安装器明确取消：info 提示；其余失败 error 提示并 rethrow', async () => {
    const { rendered, deps } = renderInstall();
    const cancelled = { kind: 'cancelled', stage: 'installer' };
    mocks.installApp.mockRejectedValueOnce(cancelled);
    await act(async () => {
      await expect(rendered.result.current.handleInstallApp('acme/atlas')).rejects.toBe(cancelled);
    });
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('toast.install_cancelled'), 'info');

    deps.showToast.mockClear();
    mocks.installApp.mockRejectedValueOnce(new Error('disk full'));
    await act(async () => {
      await expect(rendered.result.current.handleInstallApp('acme/atlas')).rejects.toBeInstanceOf(Error);
    });
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('toast.install_failed'), 'error');
  });
});

describe('useInstallState：卸载 / 启动 / 管理 / 刷新', () => {
  it('同一应用只预览一次，取消即撤销；关闭时回收全部未提交预览', async () => {
    const { rendered } = renderInstall();
    await act(async () => {
      await Promise.all(['acme/a', 'ACME/A', 'acme/b'].map(id => rendered.result.current.requestUninstallPreview(id)));
    });
    expect(mocks.previewUninstall).toHaveBeenCalledTimes(2);
    expect(mocks.uninstallApp).not.toHaveBeenCalled();
    expect(rendered.result.current.uninstallReview?.outcome).toMatchObject({ token: 'acme/a' });
    act(() => rendered.result.current.dismissReview());
    expect(mocks.revokeReview).toHaveBeenCalledWith('acme/a');
    act(() => { window.dispatchEvent(new Event('pagehide')); });
    expect(mocks.revokeReview).toHaveBeenCalledWith('acme/b');
  });

  it('keeps the targeted Windows instance when the official uninstall is unfinished', async () => {
    const target = makeInstalled('sample/user', {app_name:'Fixture', install_method:'msi', install_path:'C:/Users/Test/AppData/Local/Programs/Fixture/Fixture.exe'});
    const other = makeInstalled('sample/machine', {app_name:'Fixture', install_method:'msi', install_path:'C:/Program Files/Fixture/Fixture.exe'});
    const {rendered, deps} = renderInstall();
    mocks.getInstalledApps.mockResolvedValue([target, other]);
    await act(async () => { await rendered.result.current.loadInstalledApps(true); });
    const token = 'official-user-instance';
    mocks.previewUninstall.mockResolvedValueOnce({kind:'confirm', app_id:target.app_id, name:target.app_name,
      source:'windows', version:target.version, package:'', purge:false, token, target:target.install_path});
    await act(async () => { await rendered.result.current.requestUninstallPreview(target.app_id); });
    expect(rendered.result.current.uninstallReview?.outcome).toMatchObject({target:target.install_path, token});
    expect(mocks.uninstallApp).not.toHaveBeenCalled();
    mocks.uninstallApp.mockRejectedValueOnce(new Error('The original registration still exists'));
    await act(async () => { await rendered.result.current.confirmUninstall(); });
    expect(mocks.uninstallApp).toHaveBeenCalledExactlyOnceWith(target.app_id, token, false);
    expect(deps.onAppRemoved).not.toHaveBeenCalled();
    expect(rendered.result.current.installedApps).toEqual([target, other]);
  });

  it('deb 预览不移除应用，确认后仍等待实际卸载结果', async () => {
    const { rendered, deps } = renderInstall();
    act(() => rendered.result.current.setInstalledApps([makeInstalled('acme/atlas')]));
    await act(async () => rendered.result.current.requestUninstallPreview('acme/atlas'));
    expect(rendered.result.current.uninstallReview?.outcome).toMatchObject({ package: 'atlas:amd64' });
    expect(deps.onAppRemoved).not.toHaveBeenCalled();
    await act(async () => rendered.result.current.changePurge(true));
    expect(mocks.revokeReview).toHaveBeenCalledWith('acme/atlas');
    expect(mocks.previewUninstall).toHaveBeenLastCalledWith('acme/atlas', true);
    expect(mocks.uninstallApp).not.toHaveBeenCalled();
    mocks.uninstallApp.mockRejectedValueOnce(new Error('dpkg failed'));
    await act(async () => rendered.result.current.confirmUninstall());
    expect(mocks.uninstallApp).toHaveBeenLastCalledWith('acme/atlas', 'purge', true);
    expect(rendered.result.current.installedApps).toHaveLength(1);
    // The failure stays on screen with its reason and the next steps.
    expect(rendered.result.current.uninstallReview).toMatchObject({
      id: 'acme/atlas', outcome: { kind: 'needs_review', message: expect.stringContaining('dpkg failed') },
    });
  });

  it('预览被拒时显示原因与可执行的下一步，而不是只弹出提示', async () => {
    const { rendered, deps } = renderInstall();
    act(() => rendered.result.current.setInstalledApps([makeInstalled('acme/atlas')]));
    mocks.previewUninstall.mockRejectedValueOnce(new Error('没有官方卸载程序'));
    await act(async () => rendered.result.current.requestUninstallPreview('acme/atlas'));
    expect(rendered.result.current.uninstallReview).toMatchObject({
      id: 'acme/atlas', blocked: true,
      outcome: { kind: 'needs_review', message: expect.stringContaining('没有官方卸载程序') },
    });
    expect(deps.showToast).not.toHaveBeenCalledWith(expect.stringContaining('toast.uninstall_failed'), 'error');
  });

  it('延迟的卸载预览按返回顺序排队，保留各自应用和令牌', async () => {
    const { rendered } = renderInstall();
    let release!: () => void;
    const createPlan = mocks.previewUninstall.getMockImplementation()!;
    mocks.previewUninstall.mockImplementationOnce(id => new Promise(resolve => {
      release = () => resolve(createPlan(id));
    }));
    let slow!: Promise<void>;
    act(() => { slow = rendered.result.current.requestUninstallPreview('acme/a'); });
    await act(async () => rendered.result.current.requestUninstallPreview('acme/b'));
    await act(async () => { release(); await slow; });
    expect(rendered.result.current.uninstallReview).toMatchObject({ id: 'acme/b', outcome: { token: 'acme/b' } });
    act(() => rendered.result.current.dismissReview());
    expect(rendered.result.current.uninstallReview).toMatchObject({ id: 'acme/a', outcome: { token: 'acme/a' } });
  });

  it('卸载成功：列表精准移除 + success；明确取消 → info', async () => {
    const { rendered, deps } = renderInstall();
    act(() => rendered.result.current.setInstalledApps([makeInstalled('acme/atlas'), makeInstalled('beta/bravo')]));
    mocks.uninstallApp.mockResolvedValueOnce({ kind: 'done' as const, candidates: [], items: [], warning: null, token: '' });
    mocks.getInstalledApps.mockResolvedValueOnce([makeInstalled('beta/bravo')]);

    await act(async () => {
      await rendered.result.current.requestUninstallPreview('ACME/ATLAS');
    });
    await act(async () => rendered.result.current.confirmUninstall());
    expect(
      rendered.result.current.installedApps.map((a) => a.app_id),
    ).toEqual(['beta/bravo']);
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('toast.uninstall_success'), 'success');

    deps.showToast.mockClear();
    mocks.uninstallApp.mockResolvedValueOnce({kind:'cancelled'});
    await act(async () => {
      await rendered.result.current.requestUninstallPreview('beta/bravo');
    });
    await act(async () => rendered.result.current.confirmUninstall());
    expect(deps.showToast).toHaveBeenCalledWith(expect.any(String), 'info');
  });

  it('确认期间盘点替换同实例的对象，卸载完成后仍重新读取并去掉该行', async () => {
    const { rendered, deps } = renderInstall();
    const app = makeInstalled('acme/atlas');
    const other = makeInstalled('beta/bravo');
    act(() => rendered.result.current.setInstalledApps([app, other]));
    await act(async () => rendered.result.current.requestUninstallPreview(app.app_id));
    mocks.getInstalledApps.mockResolvedValueOnce([{ ...app }, other]);
    await act(async () => rendered.result.current.loadInstalledApps(true));
    expect(rendered.result.current.installedApps[0]).not.toBe(app);

    mocks.getInstalledApps.mockResolvedValueOnce([other]);
    await act(async () => rendered.result.current.confirmUninstall());
    expect(mocks.getInstalledApps).toHaveBeenCalledTimes(2);
    expect(rendered.result.current.installedApps).toEqual([other]);
    expect(deps.onAppRemoved).toHaveBeenCalledWith(app.app_id);
  });

  it('卸载已生效但登记失败：刷新库存并保留警告，不发成功或失败提示', async () => {
    const { rendered, deps } = renderInstall();
    const app = makeInstalled('acme/atlas');
    act(() => rendered.result.current.setInstalledApps([app]));
    await act(async () => rendered.result.current.requestUninstallPreview(app.app_id));
    mocks.uninstallApp.mockResolvedValueOnce({
      kind: 'done', token: '', candidates: [], items: [], warning: 'Shortcut cleanup pending',
    });
    await act(async () => rendered.result.current.confirmUninstall());
    expect(mocks.getInstalledApps).toHaveBeenCalledTimes(1);
    expect(rendered.result.current.installedApps).toEqual([]);
    expect(rendered.result.current.uninstallReview).toMatchObject({ outcome: { warning: 'Shortcut cleanup pending' } });
    expect(deps.showToast).not.toHaveBeenCalled();
  });

  it('卸载成功后的刷新失败不改写回执、不丢弃旧行、不重复卸载', async () => {
    const { rendered, deps } = renderInstall();
    const app = makeInstalled('acme/atlas');
    act(() => rendered.result.current.setInstalledApps([app]));
    await act(async () => rendered.result.current.requestUninstallPreview(app.app_id));
    mocks.uninstallApp.mockResolvedValueOnce({ kind: 'done', token: '', candidates: [], items: [], warning: null });
    mocks.getInstalledApps.mockRejectedValueOnce(new Error('inventory unavailable'));
    await act(async () => rendered.result.current.confirmUninstall());
    expect(rendered.result.current.uninstallReview).toMatchObject({
      outcome: { kind: 'done' }, inventoryRefreshFailed: true,
    });
    expect(deps.showToast).not.toHaveBeenCalled();
    expect(rendered.result.current.installedApps).toEqual([app]);
    await act(async () => rendered.result.current.confirmUninstall());
    expect(mocks.uninstallApp).toHaveBeenCalledTimes(1);
  });

  it('卸载效果待核对：刷新但不猜测结果，保留消息与独立刷新错误且不重发', async () => {
    const { rendered, deps } = renderInstall();
    const app = makeInstalled('acme/atlas');
    act(() => rendered.result.current.setInstalledApps([app]));
    await act(async () => rendered.result.current.requestUninstallPreview(app.app_id));
    mocks.uninstallApp.mockResolvedValueOnce({
      kind: 'needs_review', message: 'Package state changed',
    });
    mocks.getInstalledApps.mockRejectedValueOnce(new Error('inventory unavailable'));
    await act(async () => rendered.result.current.confirmUninstall());
    expect(rendered.result.current.uninstallReview).toMatchObject({
      outcome: { kind: 'needs_review', message: 'Package state changed' }, inventoryRefreshFailed: true,
    });
    expect(rendered.result.current.installedApps).toEqual([app]);
    expect(rendered.result.current.installLoadError).toContain('inventory unavailable');
    await act(async () => rendered.result.current.confirmUninstall());
    expect(mocks.uninstallApp).toHaveBeenCalledTimes(1);
    expect(deps.showToast).not.toHaveBeenCalled();
  });

  it('旧安装的迟到成功不删除重装的同名同版本记录', async () => {
    const { rendered, deps } = renderInstall();
    const app = makeInstalled('acme/atlas');
    act(() => rendered.result.current.setInstalledApps([app]));
    await act(async () => rendered.result.current.requestUninstallPreview(app.app_id));
    let done!: () => void;
    mocks.uninstallApp.mockImplementationOnce(() => new Promise(resolve => {
      done = () => resolve({ kind: 'done', token: '', warning: null, candidates: [], items: [] });
    }));
    let pending!: Promise<void>;
    act(() => { pending = rendered.result.current.confirmUninstall(); });
    const replacement = { ...app };
    act(() => rendered.result.current.setInstalledApps([replacement]));
    mocks.getInstalledApps.mockResolvedValueOnce([replacement]);
    await act(async () => { done(); await pending; });
    expect(rendered.result.current.installedApps[0]).toBe(replacement);
    expect(deps.onAppRemoved).not.toHaveBeenCalled();
  });

  it('启动成功不弹 Toast，失败弹 error', async () => {
    const { rendered, deps } = renderInstall();
    rendered.result.current.setInstalledApps([makeInstalled('acme/atlas')]);
    mocks.launchApp.mockResolvedValueOnce(undefined);
    await act(async () => {
      await rendered.result.current.handleLaunchApp('acme/atlas');
    });
    expect(deps.showToast).not.toHaveBeenCalled();

    mocks.launchApp.mockRejectedValueOnce(new Error('missing exe'));
    await act(async () => {
      await rendered.result.current.handleLaunchApp('acme/atlas');
    });
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('toast.launch_failed'), 'error');
  });

  it('探测版本成功：写回该行版本、通知调用方并弹 success；失败弹 error 且不改列表', async () => {
    const onVersionDetected = vi.fn();
    const showToast = vi.fn();
    const rendered = renderHook(() =>
      useInstallState({
        currentView: 'home',
        apps: [],
        showToast,
        onVersionDetected,
        t: ((key: string, opts?: Record<string, unknown>) =>
          `${key}${opts ? ` ${JSON.stringify(opts)}` : ''}`) as never,
      } as Parameters<typeof useInstallState>[0]),
    );
    rendered.result.current.setInstalledApps([
      makeInstalled('acme/atlas', { version: '' }),
      makeInstalled('beta/bravo', { version: '' }),
    ]);

    let ok = false;
    await act(async () => {
      ok = await rendered.result.current.handleProbeVersion('Acme/Atlas');
    });
    expect(ok).toBe(true);
    expect(mocks.probeAppVersion).toHaveBeenCalledWith('Acme/Atlas');
    const versions = rendered.result.current.installedApps.map((a) => [a.app_id, a.version]);
    expect(versions).toEqual([
      ['acme/atlas', '1.2.3'],
      ['beta/bravo', ''],
    ]);
    expect(rendered.result.current.installedApps[0].version_source).toBe('probed');
    expect(onVersionDetected).toHaveBeenCalledWith('Acme/Atlas');
    expect(showToast).toHaveBeenCalledWith(expect.stringContaining('toast.probe_version_success'), 'success');

    mocks.probeAppVersion.mockRejectedValueOnce(new Error('输出中没有识别到版本号'));
    await act(async () => {
      ok = await rendered.result.current.handleProbeVersion('beta/bravo');
    });
    expect(ok).toBe(false);
    expect(rendered.result.current.installedApps[1].version).toBe('');
    expect(onVersionDetected).toHaveBeenCalledTimes(1);
    expect(showToast).toHaveBeenLastCalledWith(expect.stringContaining('toast.probe_version_failed'), 'error');
  });

  it('手动设置版本：成功写回 manual 版本并通知调用方；清空恢复未知；失败弹 error', async () => {
    const onVersionDetected = vi.fn();
    const showToast = vi.fn();
    const rendered = renderHook(() =>
      useInstallState({
        currentView: 'home',
        apps: [],
        showToast,
        onVersionDetected,
        t: ((key: string, opts?: Record<string, unknown>) =>
          `${key}${opts ? ` ${JSON.stringify(opts)}` : ''}`) as never,
      } as Parameters<typeof useInstallState>[0]),
    );
    rendered.result.current.setInstalledApps([
      makeInstalled('xfangfang/macast', { version: '192.168.1.20', version_source: 'probed' }),
    ]);

    let ok = false;
    await act(async () => {
      ok = await rendered.result.current.handleSetVersion('xfangfang/Macast', '0.7.0');
    });
    expect(ok).toBe(true);
    expect(mocks.setAppVersion).toHaveBeenCalledWith('xfangfang/Macast', '0.7.0');
    expect(rendered.result.current.installedApps[0]).toMatchObject({
      version: '0.7.0',
      version_source: 'manual',
    });
    expect(onVersionDetected).toHaveBeenCalledWith('xfangfang/Macast');
    expect(showToast).toHaveBeenLastCalledWith(expect.stringContaining('toast.set_version_success'), 'success');

    await act(async () => {
      ok = await rendered.result.current.handleSetVersion('xfangfang/macast', '');
    });
    expect(ok).toBe(true);
    expect(rendered.result.current.installedApps[0].version).toBe('');
    expect(showToast).toHaveBeenLastCalledWith(expect.stringContaining('toast.clear_version_success'), 'success');

    mocks.setAppVersion.mockRejectedValueOnce(new Error('该应用由系统或安装器自动识别版本'));
    await act(async () => {
      ok = await rendered.result.current.handleSetVersion('xfangfang/macast', 'bad');
    });
    expect(ok).toBe(false);
    expect(showToast).toHaveBeenLastCalledWith(expect.stringContaining('toast.set_version_failed'), 'error');
  });

  it('取消管理迟到的回执不清除重新纳管的同一应用', async () => {
    const { rendered, deps } = renderInstall();
    act(() => rendered.result.current.setInstalledApps([makeInstalled('acme/atlas')]));
    let finish!: () => void;
    mocks.unmanageApp.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    let pending!: Promise<void>;
    act(() => { pending = rendered.result.current.handleUnmanageApp('acme/atlas'); });
    const replacement = makeInstalled('acme/atlas');
    act(() => rendered.result.current.setInstalledApps([replacement]));
    await act(async () => { finish(); await pending; });
    expect(rendered.result.current.installedApps[0]).toBe(replacement);
    expect(deps.onAppRemoved).not.toHaveBeenCalled();
  });

  it('取消管理：移出列表 + info，本地文件不动', async () => {
    const { rendered, deps } = renderInstall();
    act(() => rendered.result.current.setInstalledApps([makeInstalled('acme/atlas')]));
    mocks.unmanageApp.mockResolvedValueOnce(undefined);
    await act(async () => {
      await rendered.result.current.handleUnmanageApp('acme/atlas');
    });
    expect(mocks.unmanageApp).toHaveBeenCalledWith('acme/atlas');
    expect(rendered.result.current.installedApps).toEqual([]);
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('toast.unmanage_success'), 'info');
  });
});

describe('useInstallState：已装列表加载（installed 视图驱动）', () => {
  it('进入 installed 视图自动加载；失败落 installLoadError；重试成功清除', async () => {
    mocks.getInstalledApps.mockRejectedValueOnce(new Error('load boom'));
    const { rendered } = renderInstall('installed');
    await waitFor(() => {
      expect(rendered.result.current.installLoadError).toContain('load boom');
    });

    mocks.getInstalledApps.mockResolvedValueOnce([makeInstalled('acme/atlas')]);
    await act(async () => {
      await rendered.result.current.loadInstalledApps();
    });
    expect(rendered.result.current.installLoadError).toBeNull();
    expect(rendered.result.current.installedApps).toHaveLength(1);
  });

  it('非 installed 视图不触发加载', () => {
    renderInstall('home');
    expect(mocks.getInstalledApps).not.toHaveBeenCalled();
  });
});

describe('useInstallState：移除后清理与大小写归一', () => {
  it('取消管理：大小写不同的已装行被移除，并通知 onAppRemoved 清理更新项', async () => {
    const { rendered, deps } = renderInstall();
    act(() => {
      rendered.result.current.setInstalledApps([makeInstalled('owner/repo'), makeInstalled('beta/bravo')]);
    });
    await act(async () => {
      await rendered.result.current.handleUnmanageApp('Owner/Repo');
    });
    expect(rendered.result.current.installedApps.map((a) => a.app_id)).toEqual(['beta/bravo']);
    expect(deps.showToast).toHaveBeenCalledWith(
      expect.stringContaining('owner/repo App'),
      'info',
    );
    expect(deps.onAppRemoved).toHaveBeenCalledWith('Owner/Repo');
  });

  it('卸载成功通知 onAppRemoved；取消/失败不通知', async () => {
    const { rendered, deps } = renderInstall();
    act(() => {
      rendered.result.current.setInstalledApps([makeInstalled('acme/atlas')]);
    });
    mocks.uninstallApp.mockRejectedValueOnce('用户取消');
    await act(async () => {
      await rendered.result.current.requestUninstallPreview('acme/atlas');
    });
    await act(async () => rendered.result.current.confirmUninstall());
    expect(deps.onAppRemoved).not.toHaveBeenCalled();
    act(() => rendered.result.current.dismissReview());

    mocks.uninstallApp.mockResolvedValueOnce({ kind: 'done' as const, candidates: [], items: [], warning: null, token: '' });
    await act(async () => {
      await rendered.result.current.requestUninstallPreview('acme/atlas');
    });
    await act(async () => rendered.result.current.confirmUninstall());
    expect(deps.onAppRemoved).toHaveBeenCalledWith('acme/atlas');
  });
});

describe('useInstallState：批量安装无校验确认门禁', () => {
  it('命中无校验清单时暂停等待确认，确认后携带 allowUnverified=true 重试并完成', async () => {
    const { rendered } = renderInstall();
    mocks.installApp
      .mockRejectedValueOnce(gateError)
      .mockResolvedValueOnce(makeInstalled('acme/unverified', { app_name: 'Unverified' }));

    let settled = false;
    let outcomePromise!: Promise<string>;
    act(() => {
      outcomePromise = rendered.result.current.handleBatchInstallApp('acme/unverified').then((res) => {
        settled = true;
        return res;
      });
    });

    await waitFor(() => {
      expect(rendered.result.current.unverifiedInstallPrompt).toEqual({ id: 'acme/unverified', assetFileName });
    });
    expect(settled).toBe(false);

    await act(async () => {
      rendered.result.current.confirmUnverifiedInstall();
      await outcomePromise;
    });

    await expect(outcomePromise).resolves.toBe('installed');
    expect(mocks.installApp).toHaveBeenCalledTimes(2);
    expect(mocks.installApp).toHaveBeenNthCalledWith(2, 'acme/unverified', { quickInstall: true, allowUnverified: true, mode: 'install', approval: token });
    expect(rendered.result.current.unverifiedInstallPrompt).toBeNull();
  });

  it('取消无校验弹窗返回 cancelled 且不覆盖队列中下一款应用的确认弹窗', async () => {
    const { rendered } = renderInstall();
    mocks.installApp
      .mockRejectedValueOnce(gateError)
      .mockRejectedValueOnce(gateError)
      .mockResolvedValueOnce(makeInstalled('acme/second', { app_name: 'Second' }));

    const results: string[] = [];
    let firstPromise!: Promise<void>;
    act(() => {
      firstPromise = (async () => {
        results.push(await rendered.result.current.handleBatchInstallApp('acme/first'));
        results.push(await rendered.result.current.handleBatchInstallApp('acme/second'));
      })();
    });

    // 第一款弹窗打开期间，第二款尚未触发（不覆盖单槽位状态）
    await waitFor(() => {
      expect(rendered.result.current.unverifiedInstallPrompt).toEqual({ id: 'acme/first', assetFileName });
    });
    expect(mocks.installApp).toHaveBeenCalledTimes(1);

    await act(async () => {
      rendered.result.current.dismissUnverifiedInstall();
    });

    // 取消第一款后推进到第二款，弹出第二款的确认窗
    await waitFor(() => {
      expect(rendered.result.current.unverifiedInstallPrompt).toEqual({ id: 'acme/second', assetFileName });
    });
    expect(mocks.installApp).toHaveBeenCalledTimes(2);

    await act(async () => {
      rendered.result.current.confirmUnverifiedInstall();
      await firstPromise;
    });

    expect(results).toEqual(['cancelled', 'installed']);
  });
});

describe('useInstallState：大小写归一锁与取消管理错误捕获', () => {
  it('混合大小写安装/卸载共用归一化键，阻断并发重复安装', async () => {
    const { rendered } = renderInstall();
    let release!: (v: InstalledApp) => void;
    mocks.installApp.mockImplementationOnce(
      () => new Promise<InstalledApp>((resolve) => { release = resolve; }),
    );

    let first!: Promise<void>;
    act(() => {
      first = rendered.result.current.handleInstallApp('RustDesk/RustDesk');
    });

    expect(rendered.result.current.installingAppIds.has('rustdesk/rustdesk')).toBe(true);
    await act(async () => {
      // 小写变体并发调用应被全局锁去重拦截
      await rendered.result.current.handleInstallApp('rustdesk/rustdesk');
    });
    expect(mocks.installApp).toHaveBeenCalledTimes(1);

    await act(async () => {
      release(makeInstalled('rustdesk/rustdesk'));
      await first;
    });
    expect(rendered.result.current.installingAppIds.size).toBe(0);
  });

  it('unmanageApp IPC 失败时弹出错误 toast，不抛未捕获异常且保留已装项', async () => {
    const { rendered, deps } = renderInstall();
    act(() => {
      rendered.result.current.setInstalledApps([makeInstalled('acme/atlas')]);
    });
    mocks.unmanageApp.mockRejectedValueOnce(new Error('db locked'));

    await act(async () => {
      await expect(rendered.result.current.handleUnmanageApp('acme/atlas')).resolves.toBeUndefined();
    });

    expect(rendered.result.current.installedApps).toHaveLength(1);
    expect(deps.onAppRemoved).not.toHaveBeenCalled();
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('db locked'), 'error');
  });
});

describe('useInstallState：全局下载任务与协同取消', () => {
  it('进度事件推进 downloading -> installing -> 安装完成自动移除', async () => {
    const { rendered } = renderInstall();
    let release!: (v: InstalledApp) => void;
    mocks.installApp.mockImplementationOnce(
      () => new Promise<InstalledApp>((resolve) => { release = resolve; }),
    );

    let pending!: Promise<void>;
    act(() => {
      pending = rendered.result.current.handleInstallApp('Eugeny/Tabby', 'tabby-setup.exe');
    });

    await waitFor(() => expect(mocks.progressCb).toBeDefined());
    expect(rendered.result.current.downloadTasksStore.getTasks()).toHaveLength(1);
    expect(rendered.result.current.downloadTasksStore.getTasks()[0].status).toBe('downloading');

    act(() => {
      mocks.progressCb?.({
        task_id: 'eugeny/tabby',
        downloaded_bytes: 512,
        total_bytes: 1024,
        speed_bytes_per_sec: 256,
        state: 'downloading',
        file_name: 'tabby-setup.exe',
      });
    });
    act(() => {
      mocks.progressCb?.({
        task_id: 'eugeny/tabby', downloaded_bytes: 128, total_bytes: 1024,
        speed_bytes_per_sec: 128, state: 'downloading',
      });
    });
    expect(rendered.result.current.downloadTasksStore.getTasks()[0].downloadedBytes).toBe(512);
    expect(rendered.result.current.downloadTasksStore.getTasks()[0].speedBytesPerSec).toBe(256);

    act(() => {
      mocks.progressCb?.({
        task_id: 'eugeny/tabby',
        downloaded_bytes: 0,
        total_bytes: 0,
        speed_bytes_per_sec: 0,
        state: 'installing',
      });
    });
    expect(rendered.result.current.downloadTasksStore.getTasks()[0].status).toBe('installing');

    await act(async () => {
      release(makeInstalled('eugeny/tabby'));
      await pending;
    });
    expect(rendered.result.current.downloadTasksStore.getTasks()).toHaveLength(0);
  });

  it.each(['verified', 'completed_unverified'] as const)('resync of %s owns the file phase but never settles the command', async state => {
    const { rendered } = renderInstall();
    let fail!: (reason: string) => void;
    mocks.installApp.mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
    const id = 'acme/fallback';
    let pending!: Promise<void>;
    act(() => { pending = rendered.result.current.handleInstallApp(id); });
    const progress = (downloaded_bytes: number, state: DownloadProgressPayload['state']) =>
      mocks.progressCb?.({ task_id: id, state, downloaded_bytes, total_bytes: 100, speed_bytes_per_sec: 0 });
    act(() => { progress(80, 'downloading'); progress(80, 'error'); progress(10, 'downloading'); });
    expect(rendered.result.current.downloadTasksStore.getTasks()[0].downloadedBytes).toBe(10);
    act(() => { progress(100, state); progress(70, 'downloading'); });
    expect(rendered.result.current.downloadTasksStore.getTasks()[0]).toMatchObject({
      status: 'downloading', fileVerdict: state, downloadedBytes: 100,
    });
    await act(async () => { fail('deployment failed'); await pending.catch(() => {}); });
    expect(rendered.result.current.downloadTasksStore.getTasks()[0]).toMatchObject({ status: 'error', message: 'deployment failed' });
  });

  it('retries the failed selected MSIX from the existing download row once and rejects the previous row', async () => {
    await i18n.changeLanguage('en-US');
    const { rendered } = renderInstall();
    const id = 'acme/observed';
    const asset = 'tool-windows-x64.msix';
    const choice = 'appx-choice:' + 'a1'.repeat(32);
    const releaseTarget = { app_id: id, repo: 'acme/builds', id: 'R2', tag: 'v2', assets: { [asset]: 'asset-id' } };
    let rejectRetry!: (error: string) => void;
    mocks.installApp.mockRejectedValueOnce('Windows refused the first request')
      .mockImplementationOnce(() => new Promise((_, reject) => { rejectRetry = reject; }));
    await act(async () => {
      await expect(rendered.result.current.handleObservedPackageUpdate(id, asset, choice, releaseTarget)).rejects.toBeTruthy();
    });
    const failed = rendered.result.current.downloadTasksStore.getTask(id)!;
    expect(failed).toMatchObject({ status:'error', requestedAsset:asset, observedPackageChoice:choice });
    const onRetry = rendered.result.current.handleRetryDownloadTask;
    const row = render(<DownloadTaskRow task={failed} catalogById={new Map()} onRetry={onRetry}/>);
    const button = screen.getByRole('button', { name:i18n.t('installed.retry_download') });
    act(() => { fireEvent.click(button); fireEvent.click(button); });
    expect(mocks.installApp).toHaveBeenCalledTimes(2);
    expect(mocks.installApp).toHaveBeenLastCalledWith(id, { assetName: asset, mode: 'update', bindingToken: choice, releaseTarget });
    expect(mocks.previewFileConsent).not.toHaveBeenCalled();
    await act(async () => rejectRetry('The observed generation changed; choose again'));
    expect(rendered.result.current.downloadTasksStore.getTask(id)).toMatchObject({status:'error', message:'The observed generation changed; choose again'});
    // A callback from the previous render cannot start another command, even
    // after the replacement attempt has finished and the same token remains.
    fireEvent.click(button);
    expect(mocks.installApp).toHaveBeenCalledTimes(2);
    row.unmount();
  });

  it('shows the exact missing Debian dependency and retries the same archive only on click', async () => {
    const { rendered } = renderInstall();
    const id = 'acme/review-ide';
    const asset = 'review-ide_2.0_all.deb';
    const blocked = '软件包已部分安装，尚未完成配置。缺少依赖：repair-addon。';
    const retryBlocked = blocked + '本次未启动安装器。';
    mocks.installApp.mockRejectedValueOnce(blocked).mockRejectedValueOnce(retryBlocked);
    await act(async () => {
      await expect(rendered.result.current.handleInstallApp(id, asset)).rejects.toBe(blocked);
    });
    const failed = rendered.result.current.downloadTasksStore.getTask(id)!;
    expect(failed).toMatchObject({ status: 'error', message: blocked });
    expect(rendered.result.current.installedApps).toEqual([]);
    expect(mocks.installApp).toHaveBeenCalledTimes(1);
    await act(async () => { await rendered.result.current.handleRetryDownloadTask(failed); });
    expect(mocks.installApp).toHaveBeenCalledTimes(2);
    expect(mocks.installApp).toHaveBeenLastCalledWith(id, { assetName: asset, mode: 'install' });
    expect(rendered.result.current.downloadTasksStore.getTask(id)).toMatchObject({ status: 'error', message: retryBlocked });
    expect(rendered.result.current.installedApps).toEqual([]);
  });

  it('100% and verification are not install receipts; a failed automatic retry keeps the original selector', async () => {
    const { rendered } = renderInstall();
    let reject!: (reason: string) => void;
    mocks.installApp.mockImplementationOnce(() => new Promise((_, fail) => { reject = fail; }));
    let pending!: Promise<void>;
    act(() => { pending = rendered.result.current.handleInstallApp('Acme/Tool'); });
    const frame: DownloadProgressPayload = {
      task_id: 'acme/tool', file_name: 'auto.zip', downloaded_bytes: 100,
      total_bytes: 100, speed_bytes_per_sec: 0, state: 'verifying',
    };
    act(() => { mocks.progressCb?.(frame); });
    expect(rendered.result.current.downloadTasksStore.getTasks()[0].isVerifying).toBe(true);
    act(() => { mocks.progressCb?.({ ...frame, state: 'verified' }); });
    expect(rendered.result.current.installedApps).toEqual([]);
    act(() => { mocks.progressCb?.({ ...frame, state: 'installing' }); });
    expect(rendered.result.current.downloadTasksStore.getTasks()[0].status).toBe('installing');
    await act(async () => {
      reject('installer failed');
      await expect(pending).rejects.toBe('installer failed');
    });
    act(() => { mocks.progressCb?.(frame); });
    const failed = rendered.result.current.downloadTasksStore.getTasks()[0];
    expect(failed.status).toBe('error');
    expect(rendered.result.current.installedApps).toEqual([]);
    mocks.installApp.mockResolvedValueOnce(makeInstalled('acme/tool'));
    await act(async () => { rendered.result.current.handleRetryDownloadTask(failed); });
    expect(mocks.installApp).toHaveBeenLastCalledWith('Acme/Tool', { quickInstall: true, mode: 'install' });
    act(() => { mocks.progressCb?.({ ...frame, state: 'installing' }); });
    expect(rendered.result.current.downloadTasksStore.getTasks()).toEqual([]);
    expect(rendered.result.current.installedApps).toHaveLength(1);
  });

  it('withdraws cancel at the installer boundary and disregards late verification on failure', async () => {
    const { rendered } = renderInstall();
    let reject!: (reason: string) => void;
    mocks.installApp.mockImplementationOnce(() => new Promise((_resolve, fail) => { reject = fail; }));
    mocks.cancelDownload.mockResolvedValueOnce(true);
    let command!: Promise<void>;
    const id = 'acme/boundary';
    act(() => { command = rendered.result.current.handleInstallApp(id); });
    await act(async () => { await rendered.result.current.handleCancelDownload(id); });
    expect(mocks.cancelDownload).toHaveBeenCalledTimes(1);
    const transfer: DownloadProgressPayload = {
      task_id: id, downloaded_bytes: 100, total_bytes: 100, speed_bytes_per_sec: 0, state: 'verifying',
    };
    act(() => {
      mocks.progressCb?.(transfer);
      mocks.progressCb?.({ ...transfer, state: 'installing' });
      mocks.progressCb?.({ ...transfer, state: 'cancelled' });
    });
    expect(rendered.result.current.downloadTasksStore.getTask(id)).toMatchObject({ status: 'installing', isCancelling: false });
    await act(async () => { await rendered.result.current.handleCancelDownload(id); });
    expect(mocks.cancelDownload).toHaveBeenCalledTimes(1);
    await act(async () => {
      reject('package installer stopped with exit 2');
      await command.catch(() => undefined);
      mocks.progressCb?.({ ...transfer, state: 'verified' });
    });
    expect(rendered.result.current.downloadTasksStore.getTask(id)).toMatchObject({ status: 'error', message: 'package installer stopped with exit 2' });
  });

  it('校验失败优先于取消，校验值中的 1602 不是系统安装取消码', async () => {
    const { rendered, deps } = renderInstall();
    let reject!: (reason: string) => void;
    mocks.installApp.mockImplementationOnce(() => new Promise((_, fail) => { reject = fail; }));
    mocks.cancelDownload.mockResolvedValueOnce(true);
    let pending!: Promise<void>;
    act(() => { pending = rendered.result.current.handleInstallApp('acme/tool'); });
    await act(async () => { await rendered.result.current.handleCancelDownload('acme/tool'); });
    const message = 'SHA-256 mismatch: a1602b';
    const frame: DownloadProgressPayload = {
      task_id: 'acme/tool', downloaded_bytes: 100, total_bytes: 100,
      speed_bytes_per_sec: 0, state: 'tampered', message,
    };
    act(() => {
      mocks.progressCb?.(frame);
      mocks.progressCb?.({ ...frame, state: 'cancelled', message: undefined });
    });
    await act(async () => {
      reject(message);
      await expect(pending).rejects.toBe(message);
    });
    expect(rendered.result.current.downloadTasksStore.getTasks()[0]).toMatchObject({
      status: 'error', isTampered: true, isCancelling: false, message,
    });
    expect(rendered.result.current.installedApps).toEqual([]);
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('toast.install_failed'), 'error');
  });

  it.each(['install', 'download'] as const)('%s preserves a same-tick integrity verdict over a later cancellation receipt', async (mode) => {
    const { rendered, deps } = renderInstall();
    const active = mode === 'install' ? mocks.installApp : mocks.downloadAsset;
    let reject!: (e: unknown) => void;
    active.mockImplementationOnce(() => new Promise((_resolve, fail) => { reject = fail; }));
    const first = 'acme/a';
    let pending!: Promise<unknown>;
    act(() => { pending = mode === 'install'
      ? rendered.result.current.handleInstallApp(first)
      : rendered.result.current.handleDownloadAsset(first); });
    const message = 'checksum differs – vendor /a1602b';
    const frame: DownloadProgressPayload = {
      task_id: first, downloaded_bytes: 100, total_bytes: 100, speed_bytes_per_sec: 0,
      state: 'tampered', message,
    };
    await act(async () => {
      mocks.progressCb?.(frame);
      reject({ kind: 'cancelled', stage: 'download' });
      await pending.catch(() => undefined);
      mocks.progressCb?.({ ...frame, state: 'installing', message: undefined });
      mocks.progressCb?.(frame);
    });
    expect(deps.showToast).toHaveBeenCalledExactlyOnceWith(expect.stringContaining(message), 'error');
    expect(rendered.result.current.downloadTasksStore.getTask(first)).toMatchObject({ status: 'error', isTampered: true, message });
    expect(rendered.result.current.installingAppIds.has(first)).toBe(false);
    render(<ModalShell detailAppId={first}>Reopened</ModalShell>);
    expect(deps.showToast).toHaveBeenCalledTimes(1);
  });

  it.each(['install', 'download_only'])('校验失败无需等进度事件，普通重试不会复用异常文件：%s', async (mode) => {
    const { rendered } = renderInstall();
    const message = 'SHA-256 mismatch: observed bytes differ';
    const failure = { kind: 'integrity_mismatch', message };
    const command = mode === 'install' ? mocks.installApp : mocks.downloadAsset;
    const releaseTarget = {app_id: 'acme/tool', repo: 'other/builds', id: 'R1', tag:'v2', default_asset:'tool.exe', assets:{'tool.exe':'token'}};
    command.mockRejectedValueOnce(failure);
    await act(async () => {
      const action = mode === 'install'
        ? rendered.result.current.handleInstallApp('acme/tool', undefined, undefined, undefined, undefined, releaseTarget, true)
        : rendered.result.current.handleDownloadAsset('acme/tool', 'tool.exe', releaseTarget);
      if (mode === 'install') await expect(action).rejects.toThrow(message);
      else await expect(action).rejects.toBe(failure);
    });
    act(() => { mocks.progressCb?.({
      task_id: 'acme/tool', downloaded_bytes: 0, total_bytes: 0,
      speed_bytes_per_sec: 0, state: 'cancelled',
    }); });
    const failed = rendered.result.current.downloadTasksStore.getTasks()[0];
    expect(failed).toMatchObject({ status: 'error', isTampered: true, isCancelling: false, message });
    act(() => { rendered.result.current.handleRetryDownloadTask(failed); });
    expect(command).toHaveBeenCalledTimes(1);
    if (mode === 'install') expect(command).toHaveBeenCalledWith('acme/tool', {mode, releaseTarget});
    else expect(command).toHaveBeenCalledWith('acme/tool', 'tool.exe', releaseTarget);
    expect(rendered.result.current.installedApps).toEqual([]);
  });

  it('download_only 完成后保留 completed 状态与文件路径', async () => {
    const { rendered } = renderInstall();
    const res: DownloadAssetResult = {
      file_path: 'C:\\Downloads\\app.apk',
      file_name: 'app.apk',
      dir: 'C:\\Downloads',
      sha256: 'abc',
      verified: true,
    };
    mocks.downloadAsset.mockResolvedValueOnce(res);

    await act(async () => {
      await rendered.result.current.handleDownloadAsset('acme/apk', 'app.apk');
    });

    expect(rendered.result.current.downloadTasksStore.getTasks()).toHaveLength(1);
    expect(rendered.result.current.installedApps).toEqual([]);
    expect(mocks.installApp).not.toHaveBeenCalled();
    expect(rendered.result.current.downloadTasksStore.getTasks()[0].status).toBe('completed');
    expect(rendered.result.current.downloadTasksStore.getTasks()[0].filePath).toBe('C:\\Downloads\\app.apk');
    expect(rendered.result.current.installingAppIds.size).toBe(0);
  });

  it('取消下载调用 cancelDownload、释放并发锁、弹 info toast 并支持清空', async () => {
    const { rendered, deps } = renderInstall();
    let rejectInstall!: (err: unknown) => void;
    mocks.installApp.mockImplementationOnce(
      () => new Promise<InstalledApp>((_resolve, reject) => { rejectInstall = reject; }),
    );

    let pending!: Promise<void>;
    act(() => {
      pending = rendered.result.current.handleInstallApp('acme/slow', 'slow.exe');
    });

    await act(async () => {
      await rendered.result.current.handleCancelDownload('acme/slow');
    });
    expect(mocks.cancelDownload).toHaveBeenCalledWith('acme/slow');
    expect(rendered.result.current.downloadTasksStore.getTasks()[0].isCancelling).toBe(true);

    await act(async () => {
      rejectInstall(`${DOWNLOAD_CANCELLED_MARKER} 下载已取消`);
      await pending.catch(() => undefined);
    });

    expect(rendered.result.current.downloadTasksStore.getTasks()[0].status).toBe('cancelled');
    expect(rendered.result.current.installingAppIds.size).toBe(0);
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('toast.download_cancelled'), 'info');

    act(() => {
      rendered.result.current.handleClearFinishedDownloads();
    });
    expect(rendered.result.current.downloadTasksStore.getTasks()).toHaveLength(0);
  });

  it('命中 unverified-asset-required 时清理占位下载任务', async () => {
    const { rendered } = renderInstall();
    mocks.installApp.mockRejectedValueOnce(gateError);

    await act(async () => {
      await rendered.result.current.handleInstallApp('acme/unverified');
    });

    expect(rendered.result.current.downloadTasksStore.getTasks()).toHaveLength(0);
    expect(rendered.result.current.unverifiedInstallPrompt).toEqual({
      id: 'acme/unverified',
      assetName: undefined,
      assetFileName,
      customInstallDir: undefined,
    });
  });

  it('识别 Error(download-cancelled: ...) 为主动取消而非错误态', async () => {
    const { rendered, deps } = renderInstall();
    mocks.installApp.mockRejectedValueOnce(new Error(`${DOWNLOAD_CANCELLED_MARKER} aborted`));

    await act(async () => {
      await expect(rendered.result.current.handleInstallApp('acme/err-cancel')).rejects.toBeInstanceOf(Error);
    });

    expect(rendered.result.current.downloadTasksStore.getTasks()[0].status).toBe('cancelled');
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('toast.download_cancelled'), 'info');
  });

  it('安装或更新成功后派发 yezi:detail-cache-invalidate 驱逐对应详情内存缓存', async () => {
    const { rendered } = renderInstall();
    const events: string[][] = [];
    const listener = (e: Event) => {
      const ids = (e as CustomEvent<{ ids?: string[] }>).detail?.ids ?? [];
      events.push(ids);
    };
    window.addEventListener('yezi:detail-cache-invalidate', listener);
    try {
      mocks.installApp.mockResolvedValueOnce(makeInstalled('acme/atlas', { version: 'v0.2.3' }));
      await act(async () => {
        await rendered.result.current.handleUpdateApp('Acme/Atlas');
      });
      expect(mocks.installApp).toHaveBeenCalledWith('Acme/Atlas', { mode: 'update' });
      expect(events).toContainEqual(['Acme/Atlas', 'acme/atlas']);
    } finally {
      window.removeEventListener('yezi:detail-cache-invalidate', listener);
    }
  });
});

describe('单次确认仅绑定当前请求', () => {
  it('显式资产与目录原样重试，不重复确认，重试失败不再询问', async () => {
    const { rendered, deps } = renderInstall();
    mocks.installApp.mockRejectedValueOnce(gateError).mockRejectedValueOnce('asset changed');
    await act(async () => {
      await rendered.result.current.handleInstallApp('acme/atlas', 'a.zip', '/target');
    });
    const confirm = rendered.result.current.confirmUnverifiedInstall;
    await act(async () => {
      confirm();
      confirm();
    });
    expect(mocks.installApp.mock.calls).toEqual([
      ['acme/atlas', { assetName: 'a.zip', customInstallDir: '/target', mode: 'install' }],
      ['acme/atlas', { assetName: 'a.zip', customInstallDir: '/target', allowUnverified: true, mode: 'install', approval: token }],
    ]);
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('asset changed'), 'error');
    expect(rendered.result.current.unverifiedInstallPrompt).toBeNull();
  });

  it('拒绝缺失凭据的旧错误，不把布尔值视为授权', async () => {
    const { rendered } = renderInstall();
    const legacy = UNVERIFIED_ASSET_MARKER + 'fixture';
    mocks.installApp.mockRejectedValueOnce(legacy);
    await act(async () => {
      await expect(rendered.result.current.handleBatchInstallApp('acme/a')).rejects.toThrow('install_confirm.unverified_source');
    });
    expect(mocks.installApp).toHaveBeenCalledTimes(1);
    expect(rendered.result.current.unverifiedInstallPrompt).toBeNull();
  });

  it('合集卸载时解除全局等待，不覆盖待确认项，也不执行任何重试', async () => {
    const { rendered } = renderInstall();
    const batch = new AbortController();
    mocks.installApp.mockRejectedValueOnce(gateError);
    let result!: Promise<string>;
    act(() => { result = rendered.result.current.handleBatchInstallApp('acme/a', batch.signal); });
    await waitFor(() => expect(rendered.result.current.unverifiedInstallPrompt?.id).toBe('acme/a'));
    const confirm = rendered.result.current.confirmUnverifiedInstall;
    await act(async () => {
      await expect(rendered.result.current.handleBatchUpdateApp('acme/b')).resolves.toBe('skipped');
      batch.abort();
      confirm();
      await expect(result).resolves.toBe('cancelled');
    });
    expect(rendered.result.current.unverifiedInstallPrompt).toBeNull();
    expect(mocks.installApp).toHaveBeenCalledTimes(1);
  });
});

describe('外部单文件按需确认', () => {
  const plan = { token: 'file-ticket', detail: 'Tool', target: 'D:/bin/jg.exe' };
  const id = 'acme/tool';

  it('keeps the reviewed destination on both approval and task retry', async () => {
    const { rendered: { result } } = renderInstall();
    mocks.installApp.mockRejectedValueOnce(gateError).mockRejectedValueOnce(new Error('failed')).mockResolvedValueOnce(makeInstalled(id));
    await act(async () => result.current.handleInstallApp(id, 'tool.zip', undefined, 'shared', 'D:/bin'));
    act(() => result.current.confirmUnverifiedInstall());
    await waitFor(() => expect(result.current.downloadTasksStore.getTasks()[0]?.status).toBe('error'));
    const [task] = result.current.downloadTasksStore.getTasks();
    expect(task.expectedInstallDir).toBe('D:/bin');
    act(() => result.current.handleRetryDownloadTask(task));
    await waitFor(() => expect(mocks.installApp).toHaveBeenCalledTimes(3));
    expect(mocks.installApp.mock.calls.map((args) => args[1].expectedInstallDir)).toEqual(['D:/bin', 'D:/bin', 'D:/bin']);
  });

  it('refreshes the local package and skips an already reached target without recording success', async () => {
    const { rendered: { result } } = renderInstall();
    mocks.installApp.mockRejectedValueOnce(Object.assign(new Error('already updated'), {kind: 'already_current'}));
    mocks.getInstalledApps.mockResolvedValueOnce([makeInstalled(id, {install_method: 'npm', version: '3.0.0'})]);
    await act(async () => {
      await expect(result.current.handleBatchUpdateApp(id, '2.0.0')).resolves.toBe('skipped');
    });
    expect(result.current.installedApps[0].version).toBe('3.0.0');
    expect(result.current.downloadTasksStore.getTasks()).toHaveLength(0);
  });

  it('从下载任务重试失败的批量更新仍核对原版本', async () => {
    const { rendered: { result } } = renderInstall();
    mocks.installApp.mockRejectedValueOnce(new Error('version changed')).mockResolvedValueOnce(makeInstalled(id));
    await act(async () => {
      await expect(result.current.handleBatchUpdateApp(id, 'v2')).rejects.toThrow('version changed');
    });
    const [task] = result.current.downloadTasksStore.getTasks();
    expect(task.expectedVersion).toBe('v2');
    act(() => result.current.handleRetryDownloadTask(task));
    await waitFor(() => expect(mocks.installApp).toHaveBeenCalledTimes(2));
    expect(mocks.installApp.mock.calls[1][1].expectedVersion).toBe('v2');
  });

  it('绑定前不下载，确认后仍需独立校验安装包，批量更新只执行一次', async () => {
    const { rendered: { result } } = renderInstall();
    mocks.previewFileConsent.mockResolvedValueOnce(plan);
    mocks.installApp.mockRejectedValueOnce(gateError).mockResolvedValueOnce(makeInstalled(id));
    let pending!: Promise<string>;
    act(() => { pending = result.current.handleBatchUpdateApp(id, 'v2'); });
    await waitFor(() => expect(result.current.uninstallReview?.continueWith).toBe('update'));
    expect(mocks.previewFileConsent).toHaveBeenCalledWith(id, 'bind_file');
    expect(result.current.downloadTasksStore.getTasks()).toHaveLength(0);
    expect(mocks.installApp).not.toHaveBeenCalled();
    const review = result.current.uninstallReview!;
    expect(review.outcome).toMatchObject({ ...plan, action: 'bind_file' });
    await act(async () => {
      expect(result.current.claimReview(review)).toBe(true);
      result.current.dismissReview(true);
      result.current.dismissReview(true);
    });
    await waitFor(() => expect(result.current.unverifiedInstallPrompt?.id).toBe(id));
    expect(mocks.installApp).toHaveBeenCalledTimes(1);
    await act(async () => {
      result.current.confirmUnverifiedInstall();
      await expect(pending).resolves.toBe('installed');
    });
    expect(mocks.previewFileConsent).toHaveBeenCalledTimes(1);
    expect(mocks.installApp).toHaveBeenNthCalledWith(1, id, { allowUnverified: false, mode: 'update', bindingToken: plan.token, expectedVersion: 'v2' });
    expect(mocks.installApp).toHaveBeenLastCalledWith(id, { allowUnverified: true, mode: 'update', approval: token, expectedVersion: 'v2' });
  });

  it('A 的校验弹窗和 B 的迟到绑定按顺序完成，绑定凭据随更新提交一次', async () => {
    const { rendered: { result } } = renderInstall();
    let release!: (value: typeof plan) => void;
    mocks.previewFileConsent.mockImplementationOnce(() => new Promise(done => { release = done; }));
    mocks.installApp.mockRejectedValueOnce(gateError).mockResolvedValueOnce(makeInstalled(id));
    let pending!: Promise<string>;
    act(() => { pending = result.current.handleBatchUpdateApp(id); });
    await act(async () => result.current.handleUpdateApp('acme/a'));
    await act(async () => release(plan));
    expect(result.current.unverifiedInstallPrompt?.id).toBe('acme/a');
    expect(result.current.uninstallReview).toBeUndefined();
    await act(async () => result.current.dismissUnverifiedInstall());
    expect(result.current.uninstallReview?.id).toBe(id);
    await act(async () => {
      expect(result.current.claimReview(result.current.uninstallReview!)).toBe(true);
      result.current.dismissReview(true);
      await expect(pending).resolves.toBe('installed');
    });
    expect(mocks.installApp).toHaveBeenCalledTimes(2);
    expect(mocks.installApp).toHaveBeenLastCalledWith(id, { allowUnverified: false, mode: 'update', bindingToken: plan.token });
    expect(result.current.installingAppIds.size).toBe(0);
  });

  it('pagehide 后即使预检返回无需授权也不再下载', async () => {
    const { rendered: { result } } = renderInstall();
    let release!: () => void;
    mocks.previewFileConsent.mockImplementationOnce(() => new Promise(done => { release = () => done(null); }));
    let pending!: Promise<string>;
    act(() => { pending = result.current.handleBatchUpdateApp(id); });
    await act(async () => {
      window.dispatchEvent(new Event('pagehide'));
      release();
      await expect(pending).resolves.toBe('cancelled');
    });
    expect(mocks.installApp).not.toHaveBeenCalled();
    expect(result.current.downloadTasksStore.getTasks()).toHaveLength(0);
  });

  it('预检等待期间显示忙碌，失败后恢复并避免重复提交', async () => {
    const { rendered: { result } } = renderInstall();
    let reject!: (error: Error) => void;
    mocks.previewFileConsent.mockImplementationOnce(() => new Promise((_, fail) => { reject = fail; }));
    let pending!: Promise<void>;
    act(() => { pending = result.current.requestUninstallPreview(id); });
    expect(result.current.uninstallingAppIds.has(id)).toBe(true);
    await act(async () => {
      await result.current.requestUninstallPreview(id);
      await result.current.handleUpdateApp(id);
      reject(new Error('busy'));
      await pending;
    });
    expect(mocks.previewFileConsent).toHaveBeenCalledTimes(1);
    expect(result.current.uninstallingAppIds.size).toBe(0);
    expect(mocks.installApp).not.toHaveBeenCalled();
  });

  it('取消和页面关闭释放等待中的更新并撤销确认，不启动下载', async () => {
    const { rendered: { result, unmount } } = renderInstall();
    for (const close of [false, true]) {
      mocks.previewFileConsent.mockResolvedValueOnce(plan);
      let pending!: Promise<string>;
      act(() => { pending = result.current.handleBatchUpdateApp(id); });
      await waitFor(() => expect(result.current.uninstallReview?.continueWith).toBe('update'));
      await act(async () => {
        if (close) unmount();
        else result.current.dismissReview();
        await expect(pending).resolves.toBe('cancelled');
      });
    }
    expect(mocks.revokeReview).toHaveBeenCalledTimes(2);
    expect(mocks.installApp).not.toHaveBeenCalled();
  });

  it('授权后只打开新的卸载预览，取消最终确认不执行卸载', async () => {
    const { rendered: { result } } = renderInstall();
    mocks.previewFileConsent.mockResolvedValueOnce(plan);
    await act(async () => result.current.requestUninstallPreview(id));
    expect(mocks.previewFileConsent).toHaveBeenCalledWith(id, 'allow_removal');
    expect(result.current.uninstallReview).toMatchObject({
      continueWith: 'uninstall', outcome: { ...plan, action: 'allow_removal' },
    });
    await act(async () => result.current.confirmUninstall());
    expect(mocks.previewUninstall).not.toHaveBeenCalled();
    await act(async () => {
      expect(result.current.claimReview(result.current.uninstallReview!)).toBe(true);
      result.current.dismissReview(true);
    });
    expect(result.current.uninstallReview?.outcome).toMatchObject({ kind: 'confirm', token: id });
    act(() => result.current.dismissReview());
    expect(mocks.revokeReview).toHaveBeenCalledWith(id);
    expect(mocks.uninstallApp).not.toHaveBeenCalled();
  });

  it('预检失败或应用关闭后到达的确认不会启动任何原操作', async () => {
    const { rendered: { result, unmount }, deps } = renderInstall();
    mocks.previewFileConsent.mockRejectedValueOnce(new Error('proof changed'));
    await act(async () => result.current.handleUpdateApp(id));
    expect(deps.showToast).toHaveBeenCalledWith(expect.stringContaining('proof changed'), 'error');
    expect(mocks.installApp).not.toHaveBeenCalled();
    mocks.previewFileConsent.mockResolvedValueOnce(plan);
    const pending = result.current.requestUninstallPreview(id);
    unmount();
    await pending;
    expect(mocks.revokeReview).toHaveBeenCalledWith(plan.token);
    expect(mocks.previewUninstall).not.toHaveBeenCalled();
  });
});

it('propagates changed targets to the detail and skips them in a batch', async () => {
  const { rendered } = renderInstall();
  const id = 'acme/tool';
  const target = { app_id: id, repo: 'acme/builds', id: 'R1', tag: 'v2' };
  const changed = { kind: 'release_changed', message: 'changed' };
  mocks.installApp.mockRejectedValueOnce(changed).mockRejectedValueOnce(changed);
  await act(async () => {
    await expect(rendered.result.current.handleDetailUpdate(id, 'tool.exe', 'v2', target)).rejects.toBe(changed);
    await expect(rendered.result.current.handleBatchUpdateApp(id, 'v2', target)).resolves.toBe('skipped');
  });
});
