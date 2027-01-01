// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { App } from '../src/App';
import { installAndroid } from './platforms';
import type { ManagedApp } from '../src/useInstalls';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const app = { id: 'test/source', name: 'Sample', description: '', source: 'remote' };
const managed: ManagedApp = {
  app_id: app.id, app_name: app.name, release_repo: 'test/releases', package_name: 'test.sample',
  id: 'association', origin: 'manual', visibility: 'confirmed', version_name: '2.0',
  version_code: '9007199254740993', signer_sha256: ['a'.repeat(64)],
};
const release = { version: 'v3', release_repo: managed.release_repo } as const;
const update: ManagedApp = { ...managed, update: { ...release, status: 'found' } };
const action = vi.fn<() => Promise<void>>();
const check = vi.fn<() => Promise<void>>();
const preview = vi.fn<() => Promise<ManagedApp>>();
const snapshot = (revision: number, ...installed: ManagedApp[]) => ({ enabled: true, revision, installed, installs: [] });
const read = vi.fn<() => Promise<ReturnType<typeof snapshot>>>();
const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => fireEvent.click(button(name));
const resume = () => act(async () => { document.dispatchEvent(new Event('visibilitychange')); });
const dismissed = () => waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

beforeEach(() => {
  vi.resetAllMocks();
  history.replaceState({ tab: 'mine' }, '');
  read.mockResolvedValue(snapshot(1, managed));
  preview.mockResolvedValue(managed);
  action.mockResolvedValue();
  check.mockResolvedValue();
  vi.mocked(invoke).mockImplementation(async name => {
    switch (name) {
      case 'get_startup_snapshot': return { capabilities: installAndroid, generation: 1, apps: [app] };
      case 'device_info': return null;
      case 'refresh_catalog': return;
      case 'favorite_apps': return [app];
      case 'apk_downloads': return { revision: 0, tasks: [] };
      case 'apk_installs': return read();
      case 'manage_apk': return action();
      case 'preview_apk_link': return preview();
      case 'check_apk_updates': return check();
      case 'browse_detail': return {
        app_id: app.id, release_repo: managed.release_repo, status: 'available', version: release.version,
        cached_at: 1, is_stale: false, has_apk: true, apk: {
          revision: 'new', system_version: '16', abis: ['x86_64'], recommended: 'file',
          package_name: managed.package_name, package_source: 'official',
          candidates: [{ key: 'file', name: 'sample.apk', abi: 'x86_64' }], excluded: [], incomplete: false,
        },
      };
      default: throw Error(name);
    }
  });
});

afterEach(cleanup);

it('queries only on demand and links only the explicitly reviewed project and package', async () => {
  read.mockResolvedValue(snapshot(1));
  render(<App />);
  fireEvent.click(await screen.findByRole('button', { name: '查看 Sample 详情' }));
  await screen.findByText('关联已装应用');
  expect(preview).not.toHaveBeenCalled();
  click('关联已装应用');
  await screen.findByText('确认关联');
  expect(invoke).toHaveBeenCalledWith('preview_apk_link', { appId: app.id });
  const info = within(screen.getByRole('dialog'));
  for (const text of [app.id, managed.release_repo, managed.package_name, managed.signer_sha256[0], '2.0 #9007199254740993']) {
    expect(info.getByText(text)).toBeTruthy();
  }
  click('取消');
  await dismissed();
  expect(action).not.toHaveBeenCalled();
  preview.mockResolvedValue({ ...managed, id: 'latest' });
  click('关联已装应用');
  read.mockResolvedValue(snapshot(2, { ...managed, id: 'latest' }));
  fireEvent.click(await screen.findByText('确认关联'));
  await dismissed();
  expect(invoke).toHaveBeenCalledWith('manage_apk', { request: { appId: app.id, action: 'link', id: 'latest' } });
  expect(screen.queryByText('关联已装应用')).toBeNull();
  click('返回');
  await screen.findByRole('button', { name: '管理 Sample' });
  expect(check).not.toHaveBeenCalled();
});

it('rejects a conflicting association and cannot revive a delayed preview after Android back', async () => {
  history.replaceState({ tab: 'mine', app }, '');
  let finish!: (value: ManagedApp) => void;
  preview.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; })).mockRejectedValue('conflict');
  read.mockResolvedValue(snapshot(1));
  render(<App />);
  fireEvent.click(await screen.findByText('关联已装应用'));
  click('关闭');
  await dismissed();
  click('关联已装应用');
  await screen.findByText(/对应关系不明确/);
  await act(async () => finish(managed));
  expect(screen.queryByText('确认关联')).toBeNull();
  expect(action).not.toHaveBeenCalled();
});

it('keeps previous results until the latest committed partial batch and only refreshes on explicit update', async () => {
  let finish!: () => void;
  check.mockImplementation(() => new Promise(resolve => { finish = resolve; }));
  render(<App />);
  const trigger = await screen.findByRole('button', { name: '检查更新' });
  expect(check).not.toHaveBeenCalled();
  fireEvent.click(trigger);
  fireEvent.click(trigger);
  expect(check).toHaveBeenCalledTimes(1);
  expect(invoke).toHaveBeenCalledWith('check_apk_updates', undefined);
  expect(screen.getByText('检查中…')).toBeTruthy();
  const partial = snapshot(3, update, { ...managed, id: 'two', app_id: 'test/two', package_name: 'test.other',
    app_name: 'Other', update: { ...release, version: 'v1', status: 'failed' } });
  read.mockResolvedValueOnce(partial).mockResolvedValue(snapshot(2, managed));
  await resume();
  expect(button('更新').hasAttribute('disabled')).toBe(true);
  await act(async () => finish());
  expect(screen.getByText('发现新版本，待核对')).toBeTruthy();
  expect(screen.getByText(/检查失败/).textContent).toContain('v1');
  expect(button('更新').hasAttribute('disabled')).toBe(false);
  expect(vi.mocked(invoke).mock.calls.some(([name]) => name === 'browse_detail')).toBe(false);
  click('更新');
  await screen.findByText('下载并核验');
  expect(invoke).toHaveBeenCalledWith('browse_detail', { appId: app.id, mode: 'refresh' });
  expect(vi.mocked(invoke).mock.calls.some(([name]) => name === 'start_apk_download')).toBe(false);
  click('返回');
  await screen.findByRole('button', { name: '检查更新' });
  expect(check).toHaveBeenCalledTimes(1);
});

it.each(['source_changed', 'no_candidate', 'failed'] as const)('does not present an old release as actionable for %s', async status => {
  read.mockResolvedValue(snapshot(1, { ...managed, update: { ...release, status } }));
  check.mockRejectedValue('unavailable');
  render(<App />);
  fireEvent.click(await screen.findByRole('button', { name: '检查更新' }));
  await screen.findByText(/检查更新失败/);
  expect(screen.getByText(/上次为/).textContent).toContain('v3');
  expect(screen.queryByText('更新')).toBeNull();
  expect(screen.queryByText(/→/)).toBeNull();
  if (status === 'source_changed') {
    click('核对');
    await screen.findByText('下载并核验');
    expect(invoke).toHaveBeenCalledWith('browse_detail', { appId: app.id, mode: 'refresh' });
  }
});

it.each(['restricted', 'conflict', 'removed'] as const)('keeps the last confirmed version for %s and can only unlink', async visibility => {
  read.mockResolvedValue(snapshot(1, { ...update, visibility }));
  render(<App />);
  const row = await screen.findByRole('button', { name: '查看安装记录 Sample 详情' });
  expect(row.textContent).toContain('2.0 #9007199254740993');
  expect(screen.queryByText('更新')).toBeNull();
  click('管理 Sample');
  expect(screen.queryByText('卸载应用')).toBeNull();
  expect(screen.queryByText('打开应用')).toBeNull();
  click('取消关联');
  expect(action).not.toHaveBeenCalled();
  read.mockResolvedValue(snapshot(2));
  click('确认取消关联');
  await dismissed();
  expect(invoke).toHaveBeenCalledWith('manage_apk', { request: { appId: app.id, id: managed.id, action: 'unlink' } });
  expect(button('查看 Sample 详情')).toBeTruthy();
  expect(vi.mocked(invoke).mock.calls.some(([name]) => name === 'toggle_favorite')).toBe(false);
});

it('launches through the system and keeps records until the system confirms removal', async () => {
  render(<App />);
  fireEvent.click(await screen.findByRole('button', { name: '打开 Sample' }));
  expect(invoke).toHaveBeenCalledWith('manage_apk', { request: { appId: app.id, id: managed.id, action: 'open' } });
  click('管理 Sample');
  click('卸载应用');
  click('取消');
  await dismissed();
  expect(action).toHaveBeenCalledTimes(1);
  click('管理 Sample');
  click('卸载应用');
  click('前往系统卸载');
  await dismissed();
  expect(invoke).toHaveBeenCalledWith('manage_apk', { request: { appId: app.id, id: managed.id, action: 'uninstall' } });
  await resume();
  expect(button('打开 Sample')).toBeTruthy();
  read.mockResolvedValue(snapshot(2, { ...managed, visibility: 'removed', id: 'removed' }));
  await resume();
  expect(screen.getByText('已移除')).toBeTruthy();
  expect(action).toHaveBeenCalledTimes(2);
  expect(button('查看 Sample 详情')).toBeTruthy();
});

it('cannot continue a destructive decision across a replaced association', async () => {
  render(<App />);
  fireEvent.click(await screen.findByRole('button', { name: '管理 Sample' }));
  click('卸载应用');
  read.mockResolvedValue(snapshot(2, { ...managed, id: 'new' }));
  await resume();
  expect(screen.getByText(/应用信息已变更/)).toBeTruthy();
  expect(screen.queryByText('前往系统卸载')).toBeNull();
  expect(action).not.toHaveBeenCalled();
});

it('rereads local results on catalog invalidation without starting a network check or reading after disposal', async () => {
  read.mockResolvedValue(snapshot(1, update));
  const view = render(<App />);
  await screen.findByText('发现新版本，待核对');
  read.mockResolvedValue(snapshot(2, { ...managed, update: {
    status: 'source_changed', version: 'v3', release_repo: 'test/new',
  } }));
  const invalidate = () => act(async () => { window.dispatchEvent(new Event('yezi://catalog-changed')); });
  await invalidate();
  await screen.findByText(/发布仓已变更/);
  expect(screen.queryByRole('button', { name: '更新' })).toBeNull();
  expect(check).not.toHaveBeenCalled();
  view.unmount();
  await invalidate();
  expect(read).toHaveBeenCalledTimes(2);
});

it('identifies update targets and preserves partial results with limits, lock and offline feedback', async () => {
  read.mockResolvedValue(snapshot(3, update,
    { ...managed, id: 'two', app_id: 'test/two', app_name: 'Two', package_name: 'test.two',
      update: { ...release, status: 'rate_limited' } },
    { ...managed, id: 'three', app_id: 'test/three', app_name: 'Three', package_name: 'test.three',
      update: { ...release, status: 'frozen' } }));
  render(<App />);
  await screen.findByText('发现新版本，待核对');
  expect(screen.getByRole('button', { name: '更新', description: /Sample.*v3/ })).toBeTruthy();
  expect(screen.getByRole('button', { name: '查看安装记录 Sample 详情', description: /#9007199254740993.*待核对/ })).toBeTruthy();
  expect(screen.getByRole('img', { name: '已锁定' })).toBeTruthy();
  expect(screen.getByText('未确认').parentElement?.textContent).toContain('未确认 1');
  expect(screen.getByText(/请求受限/)).toBeTruthy();
  await act(async () => { window.dispatchEvent(new Event('offline')); });
  expect(button('更新').hasAttribute('disabled')).toBe(true);
  expect(button('检查更新').hasAttribute('disabled')).toBe(true);
  click('查看安装记录 Sample 详情');
  await screen.findByText(/显示缓存详情/);
  expect(invoke).toHaveBeenCalledWith('browse_detail', { appId: app.id, mode: 'cached' });
  expect(invoke).not.toHaveBeenCalledWith('browse_detail', { appId: app.id, mode: 'refresh' });
  expect(check).not.toHaveBeenCalled();
});

it('can inspect and unlink a visible package independently of uninstall support', async () => {
  vi.mocked(invoke).mockResolvedValueOnce({
    capabilities: { ...installAndroid, uninstall: false }, generation: 1, apps: [app],
  });
  render(<App />);
  fireEvent.click(await screen.findByRole('button', { name: '管理 Sample' }));
  expect(button('打开应用')).toBeTruthy();
  expect(button('取消关联')).toBeTruthy();
  expect(screen.queryByRole('button', { name: '卸载应用' })).toBeNull();
  expect(action).not.toHaveBeenCalled();
  expect(invoke).not.toHaveBeenCalledWith('install_permission', undefined);
});
