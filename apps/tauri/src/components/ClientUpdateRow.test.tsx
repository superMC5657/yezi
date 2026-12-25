import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from '@testing-library/react';
import '../i18n';

vi.hoisted(() => {
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
});

const core = vi.hoisted(() => ({
  checkClientUpdate: vi.fn(),
  downloadClientUpdate: vi.fn(),
  cancelClientUpdate: vi.fn(),
  restartClientUpdate: vi.fn(),
}));

vi.mock('../services/clientUpdate', () => core);

const closeWindow = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    close: closeWindow,
    onCloseRequested: async () => () => {},
  }),
}));

vi.mock('@tauri-apps/plugin-updater', () => ({
  // 拒绝逻辑作为原始实现传入:vi.restoreAllMocks / mockReset 后仍保持
  check: vi.fn(async () => {
    throw new Error('updater check failed');
  }),
}));

import { ClientUpdateRow } from './ClientUpdateRow';
import { getAppRepo } from '../config/projectConfig';
import { watchWindowClosing } from '../services/desktop';
import { tauriApi } from '../services/api';
import { useAppSettings } from '../useAppSettings';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

beforeEach(() => {
  for (const mock of Object.values(core)) mock.mockReset();
  closeWindow.mockReset().mockResolvedValue(undefined);
  core.checkClientUpdate.mockResolvedValue({ kind: 'legacy' });
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
});

describe('ClientUpdateRow fallback download link', () => {
  it('renders error message and releases page link without issuing fetch when check fails', async () => {
    const fetchSpy = vi.fn();
    vi.stubGlobal('fetch', fetchSpy);

    render(<ClientUpdateRow />);
    const checkBtn = screen.getByRole('button', { name: /检查更新|Check for Updates/ });
    fireEvent.click(checkBtn);

    const link = await waitFor(() => screen.getByRole('link', { name: '前往发布页下载' }));
    expect(link).toBeTruthy();
    expect(link.getAttribute('href')).toBe(`https://github.com/${getAppRepo()}/releases/latest`);
    expect(screen.getByText(/检查客户端更新失败/)).toBeTruthy();
    expect(fetchSpy).not.toHaveBeenCalled();
  });
});

describe('ClientUpdateRow toast only when the row is gone', () => {
  const collectToasts = () => {
    const toasts: { text: string; type: string }[] = [];
    const handler = (e: Event) => toasts.push((e as CustomEvent).detail);
    window.addEventListener('yezi:toast', handler);
    return { toasts, stop: () => window.removeEventListener('yezi:toast', handler) };
  };

  it('check failure while still on Settings stays inline, no toast', async () => {
    const { toasts, stop } = collectToasts();
    try {
      render(<ClientUpdateRow />);
      fireEvent.click(screen.getByRole('button', { name: /检查更新|Check for Updates/ }));
      await waitFor(() => expect(screen.getByText(/检查客户端更新失败/)).toBeTruthy());
      expect(toasts).toEqual([]);
    } finally {
      stop();
    }
  });

  it('check failure after leaving Settings is reported by toast', async () => {
    const { check } = await import('@tauri-apps/plugin-updater');
    let rejectCheck!: (e: Error) => void;
    vi.mocked(check).mockImplementationOnce(
      () => new Promise((_, reject) => { rejectCheck = reject; }),
    );
    const { toasts, stop } = collectToasts();
    try {
      const { unmount } = render(<ClientUpdateRow />);
      fireEvent.click(screen.getByRole('button', { name: /检查更新|Check for Updates/ }));
      await waitFor(() => expect(vi.mocked(check)).toHaveBeenCalled());
      unmount();
      rejectCheck(new Error('offline'));
      await waitFor(() => expect(toasts).toHaveLength(1));
      expect(toasts[0].type).toBe('error');
      expect(toasts[0].text).toMatch(/检查客户端更新失败/);
    } finally {
      stop();
    }
  });

  it('check latest while still on Settings stays inline, after leaving reports success toast', async () => {
    const { check } = await import('@tauri-apps/plugin-updater');
    vi.mocked(check).mockResolvedValueOnce(null);
    const { toasts, stop } = collectToasts();
    try {
      const { unmount } = render(<ClientUpdateRow />);
      fireEvent.click(screen.getByRole('button', { name: /检查更新|Check for Updates/ }));
      await waitFor(() => expect(screen.getByText('已是最新版本')).toBeTruthy());
      expect(toasts).toEqual([]);
      unmount();

      let resolveCheck!: (v: null) => void;
      vi.mocked(check).mockImplementationOnce(
        () => new Promise((resolve) => { resolveCheck = resolve; }),
      );
      const second = render(<ClientUpdateRow />);
      fireEvent.click(screen.getByRole('button', { name: /检查更新|Check for Updates/ }));
      await waitFor(() => expect(vi.mocked(check)).toHaveBeenCalledTimes(2));
      second.unmount();
      resolveCheck(null);
      await waitFor(() => expect(toasts).toHaveLength(1));
      expect(toasts[0].type).toBe('success');
      expect(toasts[0].text).toBe('已是最新版本');
    } finally {
      stop();
    }
  });

  it('check available while still on Settings stays inline, after leaving reports info toast', async () => {
    const { check } = await import('@tauri-apps/plugin-updater');
    const fakeUpdate = {
      version: '0.3.0',
      currentVersion: '0.2.3',
      body: 'Release notes',
      close: vi.fn(async () => undefined),
      download: vi.fn(async () => undefined),
      install: vi.fn(async () => undefined),
    };
    vi.mocked(check).mockResolvedValueOnce(fakeUpdate as unknown as Awaited<ReturnType<typeof check>>);
    const { toasts, stop } = collectToasts();
    try {
      const first = render(<ClientUpdateRow />);
      fireEvent.click(screen.getByRole('button', { name: /检查更新|Check for Updates/ }));
      await waitFor(() => expect(screen.getByText(/发现新版本 0\.3\.0/)).toBeTruthy());
      expect(toasts).toEqual([]);
      first.unmount();

      let resolveCheck!: (v: Awaited<ReturnType<typeof check>>) => void;
      vi.mocked(check).mockImplementationOnce(
        () => new Promise((resolve) => { resolveCheck = resolve; }),
      );
      const second = render(<ClientUpdateRow />);
      fireEvent.click(screen.getByRole('button', { name: /检查更新|Check for Updates/ }));
      await waitFor(() => expect(vi.mocked(check)).toHaveBeenCalledTimes(2));
      second.unmount();
      resolveCheck(fakeUpdate as unknown as Awaited<ReturnType<typeof check>>);
      await waitFor(() => expect(toasts).toHaveLength(1));
      expect(toasts[0].type).toBe('info');
      expect(toasts[0].text).toContain('0.3.0');
    } finally {
      stop();
    }
  });
});


describe('Core client updater candidate', () => {
  const preview = { kind: 'available', id: 83, version: '0.3.1', current_version: '0.3.0', notes: 'Offline fixture' };
  const check = async () => {
    core.checkClientUpdate.mockResolvedValue({ kind: 'core', result: preview, releases_url: '' });
    render(<ClientUpdateRow />);
    fireEvent.click(screen.getByRole('button', { name: '检查更新' }));
    const download = await screen.findByRole('button', { name: '下载并安装 0.3.1' });
    fireEvent.click(download);
  };

  it.each(['core', 'legacy'])('%s waits for settings changed during download before exiting', async (backend) => {
    const { result } = renderHook(() => useAppSettings());
    let finishDownload!: () => void;
    const download = vi.fn(() => new Promise<void>(resolve => { finishDownload = resolve; }));
    const install = vi.fn(async () => undefined);
    const close = vi.fn(async () => undefined);
    if (backend === 'core') {
      core.downloadClientUpdate.mockImplementationOnce(async () => {
        await download();
        return { kind: 'installer_launched' };
      });
      await check();
    } else {
      const { check: legacyCheck } = await import('@tauri-apps/plugin-updater');
      vi.mocked(legacyCheck).mockResolvedValueOnce({
        version: preview.version, currentVersion: preview.current_version, download, install, close,
        downloadAndInstall: async () => { await download(); await install(); },
      } as unknown as Awaited<ReturnType<typeof legacyCheck>>);
      render(<ClientUpdateRow />);
      fireEvent.click(screen.getByRole('button', { name: '检查更新' }));
      fireEvent.click(await screen.findByRole('button', { name: '下载并安装 0.3.1' }));
    }
    await waitFor(() => expect(download).toHaveBeenCalledOnce());
    let release!: () => void;
    let finish!: () => void;
    const write = vi.spyOn(tauriApi, 'saveSetting')
      .mockImplementationOnce(() => new Promise(resolve => { release = () => resolve(true); }))
      .mockImplementationOnce(() => new Promise(resolve => { finish = () => resolve(true); }));
    act(() => {
      void result.current.handleUpdateSetting('shared_dir', 'D:/one');
      void result.current.handleUpdateSetting('shared_dir', 'D:/two');
    });
    const handoff = backend === 'core' ? closeWindow : install;
    await act(async () => { finishDownload(); });
    expect(handoff).not.toHaveBeenCalled();
    await act(async () => { release(); });
    expect(write).toHaveBeenLastCalledWith('shared_dir', 'D:/two');
    expect(handoff).not.toHaveBeenCalled();
    await act(async () => { finish(); });
    await waitFor(() => expect(handoff).toHaveBeenCalledOnce());
    if (backend === 'legacy') expect(close).toHaveBeenCalledOnce();
    expect(core.restartClientUpdate).not.toHaveBeenCalled();
  });

  it('does not offer a second download if closing after installer launch fails', async () => {
    closeWindow.mockRejectedValueOnce(new Error('close refused'));
    core.downloadClientUpdate.mockResolvedValueOnce({ kind: 'installer_launched' });
    await check();
    expect(await screen.findByText(/close refused/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: '重试下载' })).toBeNull();
  });

  it('waits for settings before the installer handoff and restart', async () => {
    let release!: () => void;
    const flush = vi.fn(() => new Promise<void>(resolve => { release = resolve; }));
    const stop = watchWindowClosing(flush);
    core.downloadClientUpdate.mockResolvedValueOnce({ kind: 'ready' });
    try {
      await check();
      expect(core.downloadClientUpdate).not.toHaveBeenCalled();
      await act(async () => { release(); });
      const restart = await screen.findByRole('button', { name: '重启生效' });
      fireEvent.click(restart);
      expect(core.restartClientUpdate).not.toHaveBeenCalled();
      await act(async () => { release(); });
      expect(core.restartClientUpdate).toHaveBeenCalledTimes(1);
      expect(flush).toHaveBeenCalledTimes(2);
    } finally {
      stop();
    }
  });

  it('keeps the same offer when canceled and handles a manual deb without offering restart', async () => {
    let done!: (result: { kind: 'cancelled' }) => void;
    core.downloadClientUpdate
      .mockImplementationOnce((_id, onProgress) => {
        onProgress({ downloaded: 512, total: 1024 });
        return new Promise(resolve => { done = resolve; });
      })
      .mockResolvedValueOnce({ kind: 'manual', path: '/temporary/YeZi-fixture.deb' });
    core.cancelClientUpdate.mockImplementation(async () => { done({ kind: 'cancelled' }); return true; });

    await check();
    const cancel = await screen.findByRole('button', { name: '取消下载' });
    expect(screen.getByRole('button', { name: '下载中 50%' })).toBeTruthy();
    fireEvent.click(cancel);
    const retry = await screen.findByRole('button', { name: '下载并安装 0.3.1' });
    expect(core.cancelClientUpdate).toHaveBeenCalledWith(83);
    fireEvent.click(retry);
    expect(await screen.findByText(/\/temporary\/YeZi-fixture\.deb/)).toBeTruthy();
    expect(core.downloadClientUpdate.mock.calls.map(([id]) => id)).toEqual([83, 83]);
    expect(screen.queryByRole('button', { name: '重启生效' })).toBeNull();
  });

  it('does not fall back to the old updater after a failed signature and can retry download and restart', async () => {
    core.downloadClientUpdate.mockRejectedValueOnce(new Error('invalid signature')).mockResolvedValueOnce({ kind: 'ready' });
    core.restartClientUpdate.mockRejectedValueOnce(new Error('fixture restart failed')).mockResolvedValueOnce(undefined);
    await check();
    expect(await screen.findByText(/invalid signature/)).toBeTruthy();
    const { check: legacyCheck } = await import('@tauri-apps/plugin-updater');
    expect(legacyCheck).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: '重试下载' }));
    const restart = await screen.findByRole('button', { name: '重启生效' });
    fireEvent.click(restart);
    expect(await screen.findByText(/fixture restart failed/)).toBeTruthy();
    await act(async () => { fireEvent.click(restart); });
    expect(core.restartClientUpdate).toHaveBeenCalledTimes(2);
  });
});
