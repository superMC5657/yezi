// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { App } from '../src/App';
import { browseAndroid } from './platforms';
import { mergeSnapshot } from '../src/useStartup';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const row = { id: 'localsend/localsend', name: 'LocalSend', description: '文件传输', source: 'remote' };
const first = { capabilities: browseAndroid, generation: 1, apps: [row], host_quotas: [{ host: 'example.test' }] };
const startup = vi.fn<() => Promise<unknown>>();
const refresh = vi.fn<(args: unknown) => Promise<void>>();
const device = vi.fn<() => Promise<unknown>>();
const call = vi.mocked(invoke);
const never = () => new Promise<never>(() => {});

beforeEach(() => {
  vi.resetAllMocks();
  history.replaceState(null, '');
  startup.mockResolvedValue(first);
  refresh.mockResolvedValue(undefined);
  device.mockResolvedValue({ system_version: '16', abis: ['arm64-v8a', 'armeabi-v7a'] });
  let preview = first.apps;
  call.mockImplementation(async (name, args) => {
    switch (name) {
      case 'get_startup_snapshot': {
        const result = await startup() as typeof first;
        if (result.apps) preview = result.apps;
        return result;
      }
      case 'refresh_catalog': return refresh(args);
      case 'device_info': return device();
      case 'browse_home': return { featured: preview, recent: [], fallback: true };
      case 'favorite_apps': return [];
      case 'apk_installs': return { enabled: false, revision: 0, installs: [], installed: [] };
      case 'apk_downloads': return { revision: 0, tasks: [] };
      default: throw Error(name);
    }
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

function notify() {
  window.dispatchEvent(new Event('yezi://catalog-changed'));
}

it('keeps loading through an offline event until the first local snapshot arrives', async () => {
  const online = vi.spyOn(window.navigator, 'onLine', 'get').mockReturnValue(true);
  let finish!: (value: unknown) => void;
  startup.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  render(<App />);
  online.mockReturnValue(false);
  fireEvent(window, new Event('offline'));
  expect(screen.getByText(/正在读取本地目录/)).toBeTruthy();
  expect(screen.queryByRole('button', { name: '重试' })).toBeNull();
  await act(async () => { finish(first); });
  expect(screen.getByText('LocalSend')).toBeTruthy();
  expect(screen.getByText(/当前离线/)).toBeTruthy();
  expect(refresh).not.toHaveBeenCalled();
});

it('recovers a failed offline retry on reconnect, even if the reply arrives late', async () => {
  const online = vi.spyOn(window.navigator, 'onLine', 'get').mockReturnValue(false);
  let fail!: () => void;
  refresh.mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
  render(<App />);
  await screen.findByText(/当前离线/);
  fireEvent.click(screen.getByRole('button', { name: '重试' }));
  online.mockReturnValue(true);
  fireEvent(window, new Event('online'));
  expect(refresh).toHaveBeenCalledTimes(1);
  await act(async () => { fail(); });
  expect(screen.getByText(/已同步/)).toBeTruthy();
  expect(refresh).toHaveBeenCalledTimes(2);
  expect(refresh).toHaveBeenLastCalledWith({ reason: 'reconnect' });
});

it('never reuses a completed offline failure when connectivity returns', async () => {
  const online = vi.spyOn(window.navigator, 'onLine', 'get').mockReturnValue(false);
  refresh.mockRejectedValueOnce('offline');
  render(<App />);
  await screen.findByText(/当前离线/);
  await act(async () => { fireEvent.click(screen.getByRole('button', { name: '重试' })); });
  expect(screen.getByText(/当前离线/)).toBeTruthy();
  online.mockReturnValue(true);
  fireEvent(window, new Event('online'));
  await screen.findByText(/已同步/);
  expect(refresh).toHaveBeenCalledTimes(2);
  expect(refresh).toHaveBeenLastCalledWith({ reason: 'reconnect' });
});

it('remembers reconnect during a restored document’s delayed local read', async () => {
  const online = vi.spyOn(window.navigator, 'onLine', 'get').mockReturnValue(false);
  refresh.mockRejectedValueOnce('offline');
  render(<App />);
  await screen.findByText(/当前离线/);
  await act(async () => { fireEvent.click(screen.getByRole('button', { name: '重试' })); });
  fireEvent(window, new Event('pagehide'));
  let finish!: (value: unknown) => void;
  startup.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  fireEvent(window, new Event('pageshow'));
  online.mockReturnValue(true);
  fireEvent(window, new Event('online'));
  expect(refresh).toHaveBeenCalledTimes(1);
  await act(async () => { finish({ ...first, generation: 2 }); });
  expect(refresh).toHaveBeenLastCalledWith({ reason: 'reconnect' });
  expect(screen.getByText(/已同步/)).toBeTruthy();
});

it('shows offline immediately while a refresh is pending and retains it after late success', async () => {
  const online = vi.spyOn(window.navigator, 'onLine', 'get').mockReturnValue(true);
  let finish!: () => void;
  refresh.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  render(<App />);
  await screen.findByText(/正在刷新/);
  online.mockReturnValue(false);
  fireEvent(window, new Event('offline'));
  expect(screen.getByText(/当前离线/)).toBeTruthy();
  await act(async () => { fireEvent.click(screen.getByRole('button', { name: '重试' })); });
  expect(refresh).toHaveBeenCalledTimes(1);
  await act(async () => { finish(); });
  expect(screen.getByText(/当前离线/)).toBeTruthy();
  expect(screen.getByText('LocalSend')).toBeTruthy();
});

it('uses the shared initials and status tags only for local and unknown origins', async () => {
  startup.mockResolvedValueOnce({ ...first, apps: [
    row, { ...row, name: 'VS Code', id: 'a/b', source: 'local' },
    { ...row, name: '---', id: 'c/d', source: 'unknown' },
  ] });
  render(<App />);
  await screen.findByText('LocalSend');
  expect(screen.getByText('LS')).toBeTruthy();
  expect(screen.getByText('VC')).toBeTruthy();
  expect(screen.getByText('本地收录').className).toBe('status-tag');
  expect(screen.getByText('来源未知').className).toBe('status-tag');
  expect(screen.getAllByRole('listitem')[0].querySelector('.status-tag')).toBeNull();
});

it('keeps unavailable values and accepts authoritative empty lists', () => {
  expect(mergeSnapshot(first, { capabilities: browseAndroid, generation: 2, apps: null })).toEqual({ ...first, generation: 2 });
  const empty = { capabilities: browseAndroid, generation: 3, apps: [], host_quotas: [] };
  expect(mergeSnapshot(first, empty)).toEqual(empty);
});

it('recovers after private directory errors and starts network work only after a local snapshot', async () => {
  startup.mockRejectedValueOnce('private_storage_unavailable');
  render(<App />);
  expect(screen.getByText(/正在读取本地目录/)).toBeTruthy();
  await screen.findByText(/无法打开本地目录/);
  expect(refresh).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText('重试'));
  await screen.findByText('LocalSend');
  expect(call).toHaveBeenCalledWith('refresh_catalog', { reason: 'startup' });
});

it('never blocks the seed on an unknown device or a stalled refresh and ignores a late failure', async () => {
  vi.useFakeTimers();
  device.mockImplementationOnce(never);
  let fail!: () => void;
  refresh.mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
  await act(async () => { render(<App />); });
  expect(screen.getByText('LocalSend')).toBeTruthy();
  await act(() => vi.advanceTimersByTimeAsync(18_001));
  fireEvent.click(screen.getByRole('button', { name: '设备' }));
  expect(screen.getByText(/无法读取设备信息/)).toBeTruthy();
  await act(async () => { fireEvent.click(screen.getByRole('button', { name: '重试' })); });
  expect(screen.getByText('arm64-v8a、armeabi-v7a')).toBeTruthy();
  await act(() => {
    history.back();
    return vi.advanceTimersByTimeAsync(20);
  });
  expect(screen.getByText(/刷新失败/)).toBeTruthy();
  await act(async () => { fireEvent.click(screen.getByRole('button', { name: '重试' })); });
  expect(call).toHaveBeenCalledWith('refresh_catalog', { reason: 'manual' });
  await act(async () => { fail(); });
  expect(screen.getByText(/已同步/)).toBeTruthy();
});

it('reads again on foreground, rotation and invalidation, rejecting stale responses', async () => {
  render(<App />);
  await screen.findByText('LocalSend');
  let finish!: (value: unknown) => void;
  startup.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
    .mockResolvedValueOnce({ capabilities: browseAndroid, generation: 3, apps: [{ ...row, name: 'LocalSend 新版' }] })
    .mockResolvedValueOnce({ capabilities: browseAndroid, generation: 4 })
    .mockResolvedValueOnce({ capabilities: browseAndroid, generation: 5, apps: [] });
  window.dispatchEvent(new Event('orientationchange'));
  document.dispatchEvent(new Event('visibilitychange'));
  await screen.findByText('LocalSend 新版');
  await act(async () => { finish({ capabilities: browseAndroid, generation: 2, apps: [] }); });
  await act(async () => { notify(); });
  expect(screen.getByText('LocalSend 新版')).toBeTruthy();
  expect(screen.getByText(/未能重新读取/)).toBeTruthy();
  await act(async () => { notify(); });
  expect(screen.getByText(/暂无 Android 应用/)).toBeTruthy();
  expect(startup).toHaveBeenCalledTimes(5);
  expect(refresh).toHaveBeenCalledTimes(1);
});

it('retires document listeners and keeps the snapshot through page restoration', async () => {
  const view = render(<App />);
  await screen.findByText('LocalSend');
  window.dispatchEvent(new Event('pagehide'));
  notify();
  expect(startup).toHaveBeenCalledTimes(1);
  startup.mockResolvedValue({ capabilities: browseAndroid, generation: 3 });
  await act(async () => {
    window.dispatchEvent(new Event('pageshow'));
    window.dispatchEvent(new Event('pageshow'));
  });
  expect(screen.getByText('LocalSend')).toBeTruthy();
  await act(async () => { notify(); });
  expect(startup).toHaveBeenCalledTimes(3);
  view.unmount();
  notify();
  expect(startup).toHaveBeenCalledTimes(3);
});

it('shows the local catalog offline and retries after connectivity returns', async () => {
  const online = vi.spyOn(window.navigator, 'onLine', 'get').mockReturnValue(false);
  render(<App />);
  await screen.findByText(/当前离线/);
  expect(screen.getByText('LocalSend')).toBeTruthy();
  expect(refresh).not.toHaveBeenCalled();
  online.mockReturnValue(true);
  window.dispatchEvent(new Event('online'));
  await screen.findByText(/已同步/);
});

it('allows browsing when the device bridge rejects a request', async () => {
  device.mockRejectedValueOnce('unavailable');
  const view = render(<App />);
  await screen.findByText('LocalSend');
  fireEvent.click(screen.getByRole('button', { name: '设备' }));
  expect(screen.getByText(/无法读取设备信息/)).toBeTruthy();
  view.unmount();
  expect(startup).toHaveBeenCalledTimes(1);
});
