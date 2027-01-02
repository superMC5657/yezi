// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { App } from '../src/App';
import { installAndroid } from './platforms';
import type { DownloadTask } from '../src/useDownloads';
import type { Install, InstallPreview, ManagedApp } from '../src/useInstalls';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

let preview = true;
let capabilities = installAndroid;
const app = { id: 'test/source', name: 'Sample', description: '', source: 'remote' };
const task: DownloadTask = {
  app_id: app.id, release_repo: 'test/releases', version: 'v2', file_name: 'sample.apk', selection_key: 'file',
  package_name: 'test.sample', attempt_id: '1'.repeat(32), received: 1024, total: 1024,
  status: 'verified', reason: null, digest: 'verified', sha256: 'a'.repeat(64),
  facts: { package_name: 'test.sample', version_name: '2.0', version_code: 42, min_sdk: 24,
    signer_sha256: ['b'.repeat(64)], split: false, native_abis: [], device_abis: ['x86_64'], device_sdk: 36,
    system_version: '16' },
};
const unverified: DownloadTask = { ...task, status: 'completed_unverified', digest: 'completed_unverified' };
const row: Install = {
  attempt_id: task.attempt_id, install_id: '2'.repeat(32), app_id: app.id, package_name: task.package_name,
  version: 'v2', version_name: '2.0', version_code: 42, status: 'pending',
};

function snapshot(revision: number, status?: Install['status'], install_id = row.install_id) {
  const installs = status ? [{ ...row, status, install_id }] : [];
  const installed: ManagedApp[] = status === 'installed' ? [{ ...row, id: install_id,
    visibility: 'confirmed', origin: 'yezi', release_repo: task.release_repo, signer_sha256: task.facts!.signer_sha256 }] : [];
  return { enabled: true, global_install_permission: false, revision, installs, installed };
}

const downloads = vi.fn<() => Promise<{revision: number; tasks: DownloadTask[]}>>();
const read = vi.fn<() => Promise<ReturnType<typeof snapshot>>>();
const submit = vi.fn<(args: {request: {installId: string}}) => Promise<ReturnType<typeof snapshot>>>();
const permission = vi.fn<() => Promise<boolean>>();
const previewInstall = vi.fn<() => Promise<InstallPreview>>();
const settings = vi.fn<() => Promise<void>>();
const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => fireEvent.click(button(name));
const signal = (type = 'yezi://downloads-changed', target: Window | Document = window) =>
  act(async () => { target.dispatchEvent(new Event(type)); });
const dismissed = () => waitFor(() => {
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(history.state.overlay).toBeUndefined();
});

beforeEach(() => {
  vi.resetAllMocks();
  preview = true;
  capabilities = installAndroid;
  history.replaceState({ tab: 'mine' }, '');
  history.pushState({ tab: 'mine', downloads: true }, '');
  downloads.mockResolvedValue({ revision: 1, tasks: [task] });
  read.mockResolvedValue(snapshot(1));
  previewInstall.mockResolvedValue({ id: 'preview', previous: null, source_changed: false });
  settings.mockResolvedValue();
  vi.mocked(invoke).mockImplementation(async (name, args) => {
    switch (name) {
      case 'get_startup_snapshot': return { capabilities, generation: 1, apps: preview ? [app] : [] };
      case 'device_info': return null;
      case 'refresh_catalog': return;
      case 'favorite_apps': return [];
      case 'browse_detail': return {
        app_id: app.id, release_repo: task.release_repo, status: 'available', version: task.version,
        cached_at: 1, is_stale: false, has_apk: true, apk: {
          revision: 'release', system_version: '16', abis: ['x86_64'],
          recommended: task.selection_key, package_name: task.package_name, package_source: 'official',
          candidates: [{ key: task.selection_key, name: task.file_name }, { key: 'next', name: 'other.apk' }],
          excluded: [], incomplete: false,
        },
      };
      case 'apk_downloads': return downloads();
      case 'start_apk_download': return { revision: 2, tasks: [{ ...task, attempt_id: 'f'.repeat(32), status: 'downloading' }] };
      case 'apk_installs': return read();
      case 'preview_apk_install': return previewInstall();
      case 'install_apk': return submit(args as Parameters<typeof submit>[0]);
      case 'install_permission': return permission();
      case 'install_settings': return settings();
      default: throw Error(name);
    }
  });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it.each([false, true])('offers a local retry for failed installation support (detail=%s)', async detail => {
  capabilities = { ...installAndroid, query: false, install: 'failed', uninstall: false };
  if (detail) history.replaceState({ tab: 'mine', app }, '');
  render(<App />);
  const page = within(screen.getByRole('main'));
  await page.findByText(/无法确认安装支持/);
  expect(page.queryByRole('button', { name: '安装' })).toBeNull();
  expect(read).not.toHaveBeenCalled();
  capabilities = installAndroid;
  fireEvent.click(page.getByRole('button', { name: '重试' }));
  await page.findByRole('button', { name: '安装' });
  expect(page.queryByText(/无法确认安装支持/)).toBeNull();
  expect(permission).not.toHaveBeenCalled();
});

it.each(['support', 'inventory'])('recovers %s on details without an APK or a task', async failure => {
  history.replaceState({ tab: 'mine', app }, '');
  downloads.mockResolvedValue({ revision: 1, tasks: [] });
  const original = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation((name, args) => name === 'browse_detail'
    ? Promise.resolve({ app_id: app.id, status: 'uncached' }) : original(name, args));
  if (failure === 'support') capabilities = { ...installAndroid, query: false, install: 'failed' };
  else read.mockRejectedValueOnce('unavailable');
  render(<App />);
  const page = within(screen.getByRole('main'));
  await page.findByText(failure === 'support' ? /无法确认安装支持/ : /无法读取最新安装结果/);
  expect(page.queryByText('关联已装应用')).toBeNull();
  capabilities = installAndroid;
  fireEvent.click(page.getByRole('button', { name: '重试' }));
  await page.findByText('关联已装应用');
  expect(page.queryByRole('button', { name: '重试' })).toBeNull();
});

it('does not clear a restored inventory failure with an earlier installation receipt', async () => {
  let finish!: (value: ReturnType<typeof snapshot>) => void;
  submit.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  await prompt();
  click('确认安装');
  read.mockRejectedValue('unavailable');
  await signal('pagehide');
  await signal('pageshow');
  await screen.findByText('无法读取最新安装结果');
  const calls = read.mock.calls.length;
  await act(async () => finish(snapshot(99, 'installed')));
  expect(read).toHaveBeenCalledTimes(calls + 1);
  expect(screen.getByText('无法读取最新安装结果')).toBeTruthy();
  expect(screen.queryByText(/安装成功/)).toBeNull();
});

async function prompt() {
  render(<App />);
  fireEvent.click(await screen.findByRole('button', { name: '安装' }));
  await screen.findByRole('button', { name: '确认安装' });
  return within(screen.getByRole('dialog', { name: '确认安装' }));
}

it('binds the displayed APK, only submits on explicit consent and ignores double clicks and late receipts', async () => {
  let finish!: (value: ReturnType<typeof snapshot>) => void;
  submit.mockImplementation(async () => new Promise(resolve => { finish = resolve; }));
  const dialog = await prompt();
  for (const value of ['Sample', 'test/source', 'test.sample', '2.0', 'test/releases', 'v2', 'sample.apk', 'SHA-256 与官方一致']) {
    expect(dialog.getByText(value)).toBeTruthy();
  }
  expect(permission).not.toHaveBeenCalled();
  expect(submit).not.toHaveBeenCalled();
  const trigger = button('确认安装');
  fireEvent.click(trigger);
  fireEvent.click(trigger);
  expect(submit).toHaveBeenCalledTimes(1);
  expect(submit).toHaveBeenCalledWith({ request: {
    attemptId: task.attempt_id, installId: expect.stringMatching(/^[a-f0-9]{32}$/),
    previousInstallId: null, allowUnverified: false, allowSourceChange: false, previewId: 'preview',
  } });
  const { installId } = submit.mock.calls[0][0].request;
  read.mockResolvedValue(snapshot(4, 'installed', installId));
  await signal();
  await dismissed();
  await act(async () => finish(snapshot(3, 'submitted', installId)));
  expect(screen.getByText(/安装成功/)).toBeTruthy();
  expect(screen.queryByText(/等待系统/)).toBeNull();
  click('返回');
  await screen.findByRole('heading', { name: '我的应用 1' });
  expect(button('查看安装记录 Sample 详情').textContent).toContain('2.0 #42 · test.sample');
});

it('requires separate consent for an absent digest and resets it on dismissal and every permission result', async () => {
  downloads.mockResolvedValue({ revision: 1, tasks: [unverified] });
  submit.mockRejectedValue('permission_required');
  permission.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  await prompt();
  expect(button('确认安装').hasAttribute('disabled')).toBe(true);
  fireEvent.click(screen.getByRole('checkbox'));
  click('取消');
  await dismissed();
  expect(submit).not.toHaveBeenCalled();
  click('安装');
  await screen.findByRole('button', { name: '确认安装' });
  for (let count = 1; count <= 2; count++) {
    expect(button('确认安装').hasAttribute('disabled')).toBe(true);
    fireEvent.click(screen.getByRole('checkbox'));
    click('确认安装');
    await screen.findByText('安装来源授权');
    expect(submit).toHaveBeenLastCalledWith({ request: expect.objectContaining({ allowUnverified: true }) });
    expect(settings).toHaveBeenCalledTimes(count - 1);
    click('打开设置');
    await signal('orientationchange');
    expect(permission).toHaveBeenCalledTimes(count - 1);
    await signal('visibilitychange', document);
    await signal('focus');
    await screen.findByText(count === 1 ? /未获得来源授权/ : /已获得来源授权/);
    expect(permission).toHaveBeenCalledTimes(count);
    expect(settings).toHaveBeenCalledTimes(count);
    expect(submit).toHaveBeenCalledTimes(count);
    expect(button('确认安装').hasAttribute('disabled')).toBe(true);
  }
  expect(downloads.mock.calls.length).toBeGreaterThan(2);
});

it('never replays settings or submits after cancel, failure, or a delayed IPC reply on return', async () => {
  let reject!: () => void;
  submit.mockRejectedValue('permission_required');
  settings.mockRejectedValueOnce('denied')
    .mockImplementationOnce(async () => new Promise((_, fail) => { reject = () => fail('late'); }));
  permission.mockResolvedValue(true);
  await prompt();
  click('确认安装');
  await screen.findByText('安装来源授权');
  click('取消');
  await dismissed();
  expect(settings).not.toHaveBeenCalled();
  click('安装');
  await screen.findByRole('button', { name: '确认安装' });
  click('确认安装');
  fireEvent.click(await screen.findByText('打开设置'));
  await screen.findByText(/无法打开系统设置/);
  click('确认安装');
  fireEvent.click(await screen.findByText('打开设置'));
  await signal('focus');
  await act(async () => reject());
  await screen.findByText(/已获得来源授权/);
  expect(submit).toHaveBeenCalledTimes(3);
  expect(settings).toHaveBeenCalledTimes(2);
});

it('invalidates an open prompt after task replacement on return from settings', async () => {
  submit.mockRejectedValue('permission_required');
  permission.mockResolvedValue(true);
  await prompt();
  click('确认安装');
  fireEvent.click(await screen.findByText('打开设置'));
  downloads.mockResolvedValue({ revision: 2, tasks: [{ ...task, attempt_id: 'f'.repeat(32) }] });
  await signal('visibilitychange', document);
  await dismissed();
  expect(submit).toHaveBeenCalledTimes(1);
  expect(screen.queryByText(/已获得来源授权/)).toBeNull();
});

it('keeps the current task available after switching assets while a system decision is outstanding', async () => {
  history.replaceState({ tab: 'mine', app }, '');
  read.mockResolvedValue(snapshot(1, 'pending'));
  render(<App />);
  fireEvent.click(await screen.findByRole('button', { name: /other.apk/ }));
  expect(screen.getByText(/等待你在系统/)).toBeTruthy();
  expect(screen.queryByText('下载并核验')).toBeNull();
  expect(screen.queryByRole('button', { name: /安装/ })).toBeNull();
  read.mockResolvedValue(snapshot(2, 'cancelled'));
  click('重新查询');
  await screen.findByText('下载并核验');
  fireEvent.click(screen.getByRole('button', { name: /sample.apk/ }));
  click('重试安装');
  await screen.findByRole('button', { name: '确认安装' });
  expect(screen.getByRole('dialog').textContent).toContain(task.file_name);
  expect(submit).not.toHaveBeenCalled();
});

it('cannot replay another source project while the same package is pending', async () => {
  read.mockResolvedValue({ ...snapshot(1), installs: [{ ...row, app_id: 'other/app', attempt_id: 'e'.repeat(32) }] });
  render(<App />);
  const trigger = await screen.findByRole('button', { name: '安装' });
  expect(trigger.hasAttribute('disabled')).toBe(true);
  fireEvent.click(trigger);
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(submit).not.toHaveBeenCalled();
});

it.each([
  ['cancelled', /已取消安装/], ['denied', /系统拒绝安装/], ['no_space', /空间不足/],
  ['conflict', /核对包名和签名/], ['failed', /安装失败/],
] as const)('shows %s without success and retries with a new id bound to the previous receipt', async (status, message) => {
  read.mockResolvedValue(snapshot(4, status));
  submit.mockImplementation(async ({ request }) => snapshot(5, 'pending', request.installId));
  render(<App />);
  await screen.findByText(message);
  click('重试安装');
  await screen.findByRole('button', { name: '确认安装' });
  expect(submit).not.toHaveBeenCalled();
  click('确认安装');
  await dismissed();
  expect(submit.mock.calls[0][0].request.installId).not.toBe(row.install_id);
  expect(submit.mock.calls[0][0].request).toMatchObject({ previousInstallId: row.install_id });
  await signal();
  expect(screen.getByText(/等待你在系统/)).toBeTruthy();
  expect(screen.queryByText(message)).toBeNull();
  expect(screen.queryByText(/安装成功/)).toBeNull();
});

it('restores pending and unknown attempts without automatic submission, replacing neither with a false success', async () => {
  read.mockResolvedValueOnce(snapshot(4, 'pending')).mockResolvedValue(snapshot(5, 'unknown'));
  const view = render(<App />);
  await screen.findByText(/等待你在系统/);
  view.unmount();
  render(<App />);
  await screen.findByText(/安装结果待确认/);
  expect(screen.queryByRole('button', { name: /安装/ })).toBeNull();
  click('重新查询');
  await waitFor(() => expect(read).toHaveBeenCalledTimes(3));
  click('返回');
  await screen.findByRole('heading', { name: '我的应用 0' });
  expect(screen.queryByText(/安装成功/)).toBeNull();
  expect(submit).not.toHaveBeenCalled();
  expect(permission).not.toHaveBeenCalled();
});

it('polls after a lost signal, recovers on resume, and stops polling the terminal state', async () => {
  vi.useFakeTimers();
  read.mockResolvedValueOnce(snapshot(1, 'submitted')).mockResolvedValueOnce(snapshot(2, 'pending'))
    .mockResolvedValue(snapshot(3, 'installed'));
  await act(async () => { render(<App />); });
  expect(screen.getByText(/已提交/)).toBeTruthy();
  await act(() => vi.advanceTimersByTimeAsync(2_001));
  expect(screen.getByText(/等待你在系统/)).toBeTruthy();
  await signal('pagehide');
  await act(() => vi.advanceTimersByTimeAsync(4_000));
  expect(read).toHaveBeenCalledTimes(2);
  await signal('pageshow');
  expect(screen.getByText(/安装成功/)).toBeTruthy();
  await act(() => vi.advanceTimersByTimeAsync(8_000));
  expect(read).toHaveBeenCalledTimes(3);
});

it('allows a late receipt after the session disappears without polling an unknown result forever', async () => {
  vi.useFakeTimers();
  read.mockResolvedValue(snapshot(1, 'unknown'));
  await act(async () => { render(<App />); });
  await act(() => vi.advanceTimersByTimeAsync(20_000));
  expect(read).toHaveBeenCalledTimes(3);
  expect(screen.getByText(/安装结果待确认/)).toBeTruthy();
  read.mockResolvedValue(snapshot(2, 'installed'));
  await signal('visibilitychange', document);
  expect(screen.getByText(/安装成功/)).toBeTruthy();
});

it('handles snapshot failure, then reloads download evidence when native code detects replacement', async () => {
  read.mockRejectedValueOnce('failed').mockResolvedValueOnce(snapshot(1))
    .mockResolvedValue(snapshot(2, 'file_changed'));
  render(<App />);
  await screen.findByText('无法读取最新安装结果');
  expect(screen.queryByRole('button', { name: '安装' })).toBeNull();
  click('重试');
  await screen.findByRole('button', { name: '安装' });
  downloads.mockResolvedValueOnce({ revision: 1, tasks: [task] })
    .mockResolvedValue({ revision: 2, tasks: [{ ...task, status: 'blocked', reason: 'file_changed' }] });
  await signal();
  await screen.findByText('核验未通过');
  expect(screen.getByText(/本地文件已更改/)).toBeTruthy();
  expect(screen.queryByRole('button', { name: /安装/ })).toBeNull();
  expect(screen.queryByText(/与官方一致/)).toBeNull();
  expect(submit).not.toHaveBeenCalled();
});

it.each(['package_mismatch', 'unsupported_abi', 'file_changed'])('does not offer consent for %s', async reason => {
  downloads.mockResolvedValue({ revision: 1, tasks: [{ ...task, status: 'blocked', reason }] });
  render(<App />);
  await screen.findByText('核验未通过');
  expect(screen.queryByRole('button', { name: /安装/ })).toBeNull();
  expect(permission).not.toHaveBeenCalled();
  expect(submit).not.toHaveBeenCalled();
});

it('removes obsolete verification immediately even if the download reread fails', async () => {
  render(<App />);
  await screen.findByRole('button', { name: '安装' });
  downloads.mockRejectedValue('unavailable');
  read.mockResolvedValue(snapshot(2, 'file_changed'));
  await signal();
  await screen.findByText('无法读取最新下载任务');
  expect(screen.queryByText(/与官方一致|包名与设备要求相符/)).toBeNull();
  expect(screen.getByText(/本地文件已更改/)).toBeTruthy();
  expect(screen.queryByRole('button', { name: '安装' })).toBeNull();
});

it('keeps a settings timeout while hidden recoverable and ignores focus on a departed document', async () => {
  let reject!: () => void;
  settings.mockImplementation(() => new Promise((_, fail) => { reject = () => fail('timeout'); }));
  submit.mockRejectedValue('permission_required');
  permission.mockResolvedValue(true);
  await prompt();
  click('确认安装');
  fireEvent.click(await screen.findByText('打开设置'));
  await signal('pagehide');
  await signal('focus');
  expect(permission).not.toHaveBeenCalled();
  await act(async () => reject());
  await signal('pageshow');
  await screen.findByText(/已获得来源授权/);
  expect(permission).toHaveBeenCalledTimes(1);
  expect(submit).toHaveBeenCalledTimes(1);
});

it('rechecks permission on resume instead of displaying a late result from a previous document', async () => {
  let resolve!: (ok: boolean) => void;
  submit.mockRejectedValue('permission_required');
  permission.mockImplementationOnce(() => new Promise(done => { resolve = done; })).mockResolvedValue(false);
  await prompt();
  click('确认安装');
  fireEvent.click(await screen.findByText('打开设置'));
  await signal('focus');
  expect(previewInstall).toHaveBeenCalledTimes(1);
  await signal('pagehide');
  await signal('pageshow');
  await act(async () => resolve(true));
  await screen.findByText(/未获得来源授权/);
  expect(previewInstall).toHaveBeenCalledTimes(2);
  expect(screen.queryByText(/已获得来源授权/)).toBeNull();
  expect(submit).toHaveBeenCalledTimes(1);
});

it('shows an exact long package version even without a version name', async () => {
  const facts = { ...task.facts!, version_name: null, version_code: '9007199254740993' };
  downloads.mockResolvedValue({ revision: 1, tasks: [{ ...task, facts }] });
  const dialog = await prompt();
  expect(dialog.getByText(/#9007199254740993/)).toBeTruthy();
});

it('does not treat an IPC timeout behind Android settings as a failure to open', async () => {
  let reject!: () => void;
  settings.mockImplementation(() => new Promise((_, fail) => { reject = () => fail('timeout'); }));
  submit.mockRejectedValue('permission_required');
  permission.mockResolvedValue(false);
  await prompt();
  click('确认安装');
  fireEvent.click(await screen.findByText('打开设置'));
  const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
  try {
    await signal('visibilitychange', document);
    await act(async () => reject());
    expect(permission).not.toHaveBeenCalled();
    expect(screen.queryByText(/无法打开系统设置/)).toBeNull();
  } finally {
    hidden.mockRestore();
  }
  await signal('visibilitychange', document);
  await screen.findByText(/未获得来源授权/);
  expect(submit).toHaveBeenCalledTimes(1);
});

it('preserves the app name from a completed task outside the startup preview through detail', async () => {
  preview = false;
  downloads.mockResolvedValue({ revision: 1, tasks: [{ ...task, app_name: 'Offline Sample' }] });
  render(<App />);
  fireEvent.click(await screen.findByRole('button', { name: '查看详情' }));
  const detail = await screen.findByRole('main', { name: 'Offline Sample' });
  fireEvent.click(await within(detail).findByRole('button', { name: '安装' }));
  await screen.findByRole('button', { name: '确认安装' });
  const dialog = within(screen.getByRole('dialog'));
  expect(dialog.getByText('Offline Sample')).toBeTruthy();
  expect(dialog.getByText(app.id)).toBeTruthy();
  expect(submit).not.toHaveBeenCalled();
});

it.each(['permission_required', 'device_unknown'])('shows a late %s once after dismissal', async error => {
  let fail!: () => void;
  submit.mockImplementation(() => new Promise((_, reject) => { fail = () => reject(error); }));
  const dialog = await prompt();
  click('确认安装');
  fireEvent.click(dialog.getAllByRole('button', { name: '关闭' })[0]);
  await dismissed();
  await act(async () => fail());
  await signal();
  const text = error === 'device_unknown' ? /无法读取设备信息/ : /未获得来源授权/;
  expect(screen.getAllByText(text)).toHaveLength(1);
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(settings).not.toHaveBeenCalled();
  expect(submit).toHaveBeenCalledTimes(1);
  click('关闭通知');
  expect(screen.queryByText(text)).toBeNull();
});

it('discards a late rejection once the confirmed download is replaced', async () => {
  let fail!: () => void;
  submit.mockImplementation(() => new Promise((_, reject) => { fail = () => reject('device_unknown'); }));
  await prompt();
  click('确认安装');
  downloads.mockResolvedValue({ revision: 2, tasks: [{ ...task, attempt_id: 'f'.repeat(32) }] });
  await signal();
  await dismissed();
  await act(async () => fail());
  expect(screen.queryByText(/无法读取设备信息/)).toBeNull();
  expect(submit).toHaveBeenCalledTimes(1);
});

it.each([
  ['same_version', /版本码与已安装的应用相同/],
  ['downgrade', /无法降级/],
  ['signature', /无法确认签名兼容/],
  ['unlinked', /请先在项目详情中关联/],
  ['not_visible', /系统限制了包查询/],
  ['conflict', /对应关系不明确/],
] as const)('prevents confirmation when the core reports %s before submission', async (error, message) => {
  previewInstall.mockRejectedValue(error);
  render(<App />);
  fireEvent.click(await screen.findByRole('button', { name: '安装' }));
  await screen.findByText(message);
  expect(invoke).toHaveBeenCalledWith('preview_apk_install', { attemptId: task.attempt_id });
  expect(screen.queryByRole('button', { name: /确认安装|确认更新|卸载/ })).toBeNull();
  expect(submit).not.toHaveBeenCalled();
  expect(permission).not.toHaveBeenCalled();
});

it('keeps source change consent distinct from digest risk and binds both to the latest preview', async () => {
  const previous: ManagedApp = {
    ...row, id: 'old', version_code: 41, origin: 'manual', visibility: 'confirmed',
    release_repo: 'test/old', signer_sha256: task.facts!.signer_sha256,
  };
  previewInstall.mockResolvedValueOnce({ id: 'review1', previous, source_changed: true })
    .mockResolvedValue({ id: 'review2', previous, source_changed: true });
  read.mockResolvedValue({ ...snapshot(1), installed: [previous] });
  downloads.mockResolvedValue({ revision: 1, tasks: [unverified] });
  submit.mockRejectedValueOnce('permission_required').mockResolvedValue(snapshot(2, 'pending'));
  permission.mockResolvedValue(true);
  render(<App />);
  fireEvent.click(await screen.findByRole('button', { name: '安装' }));
  const update = await screen.findByRole('button', { name: '确认更新' });
  expect(screen.getByText('test/old')).toBeTruthy();
  expect(within(screen.getByRole('dialog')).getByText('2.0 #41')).toBeTruthy();
  expect(screen.getByText(/#42/)).toBeTruthy();
  expect(update.hasAttribute('disabled')).toBe(true);
  fireEvent.click(screen.getByRole('checkbox', { name: /未校验/ }));
  expect(update.hasAttribute('disabled')).toBe(true);
  fireEvent.click(screen.getByRole('checkbox', { name: /发布仓/ }));
  fireEvent.click(update);
  fireEvent.click(await screen.findByText('打开设置'));
  await signal('visibilitychange', document);
  await screen.findByText(/已获得来源授权/);
  expect(button('确认更新').hasAttribute('disabled')).toBe(true);
  for (const check of screen.getAllByRole('checkbox')) {
    expect(check.getAttribute('aria-checked')).toBe('false');
    fireEvent.click(check);
  }
  click('确认更新');
  await dismissed();
  expect(submit).toHaveBeenCalledTimes(2);
  expect(submit).toHaveBeenLastCalledWith({ request: expect.objectContaining({
    attemptId: task.attempt_id, previewId: 'review2', allowSourceChange: true, allowUnverified: true,
  }) });
});

it('invalidates an open update and clears source consent when an external install changes the package', async () => {
  const previous: ManagedApp = {
    ...row, id: 'old', version_code: 40, origin: 'manual', visibility: 'confirmed',
    release_repo: 'test/old', signer_sha256: task.facts!.signer_sha256,
  };
  const changed = { ...previous, version_code: 41, id: 'changed' };
  previewInstall.mockResolvedValueOnce({ id: 'first', previous, source_changed: true })
    .mockResolvedValue({ id: 'latest', previous: changed, source_changed: true });
  read.mockResolvedValue({ ...snapshot(1), installed: [previous] });
  render(<App />);
  fireEvent.click(await screen.findByRole('button', { name: '安装' }));
  fireEvent.click(await screen.findByRole('checkbox'));
  expect(button('确认更新').hasAttribute('disabled')).toBe(false);
  read.mockResolvedValue({ ...snapshot(2), installed: [changed] });
  await signal('visibilitychange', document);
  await screen.findByText(/设备上的应用已变更/);
  expect(screen.queryByRole('button', { name: '确认更新' })).toBeNull();
  click('重试');
  await within(screen.getByRole('dialog')).findByText('2.0 #41');
  expect(button('确认更新').hasAttribute('disabled')).toBe(true);
  expect(submit).not.toHaveBeenCalled();
});

it.each([[true, true], [true, false], [false, true], [false, false]])(
  'starts a fresh download after removal (tasks=%s, unlinked=%s)', async (tasks, unlinked) => {
    if (!tasks) history.replaceState({ tab: 'mine', app }, '');
    const past = snapshot(1, 'installed');
    past.installed[0].visibility = 'removed';
    if (unlinked) past.installed = [];
    read.mockResolvedValue({ ...past, installs: [{ ...past.installs[0], can_redownload: true }] });
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: '重新下载' }));
    expect(invoke).toHaveBeenCalledWith('start_apk_download', { request: expect.objectContaining({
      previousAttemptId: task.attempt_id, selectionKey: task.selection_key, appId: app.id,
    }) });
    await screen.findByRole('button', { name: '取消下载' });
    expect(submit).not.toHaveBeenCalled();
    expect(screen.queryByText(/安装成功/)).toBeNull();
  });

it.each([24, 25, 26, 36])('explains the scope of the permission on API %i without submitting on return', async sdk => {
  read.mockResolvedValue({ ...snapshot(1), global_install_permission: sdk < 26 });
  downloads.mockResolvedValue({ revision: 1, tasks: [{ ...task, facts: { ...task.facts!, device_sdk: sdk } }] });
  submit.mockRejectedValue('permission_required');
  permission.mockResolvedValue(true);
  await prompt();
  click('确认安装');
  await screen.findByText('安装来源授权');
  expect(screen.getByText(sdk < 26 ? /开关影响所有应用/ : /允许来自此来源的应用/)).toBeTruthy();
  expect(settings).not.toHaveBeenCalled();
  click('打开设置');
  await signal('focus');
  await screen.findByText(/已获得来源授权/);
  expect(submit).toHaveBeenCalledTimes(1);
});

it('uses current per-source settings for an Android 7 download after an OS upgrade', async () => {
  downloads.mockResolvedValue({ revision: 1, tasks: [{ ...task,
    facts: { ...task.facts!, device_sdk: 24, system_version: '7.0' } }] });
  submit.mockRejectedValue('permission_required');
  permission.mockResolvedValue(false);
  await prompt();
  click('确认安装');
  await screen.findByText(/允许来自此来源的应用/);
  expect(screen.queryByText(/开关影响所有应用/)).toBeNull();
  click('打开设置');
  await signal('focus');
  await screen.findByText(/未获得来源授权/);
  expect(submit).toHaveBeenCalledTimes(1);
});

it('requires a fresh preview and a new tap after a failed permission recheck', async () => {
  previewInstall.mockResolvedValueOnce({ id: 'consumed', previous: null, source_changed: false })
    .mockResolvedValue({ id: 'fresh', previous: null, source_changed: false });
  submit.mockRejectedValueOnce('permission_unavailable').mockResolvedValue(snapshot(2, 'pending'));
  await prompt();
  click('确认安装');
  await screen.findByText(/无法读取来源授权/);
  expect(submit).toHaveBeenCalledTimes(1);
  expect(previewInstall).toHaveBeenCalledTimes(2);
  expect(settings).not.toHaveBeenCalled();
  click('确认安装');
  await dismissed();
  expect(submit.mock.calls.map(([args]) => args.request)).toMatchObject([
    { previewId: 'consumed' }, { previewId: 'fresh' },
  ]);
});
