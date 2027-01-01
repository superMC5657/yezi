// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { App } from '../src/App';
import { browseAndroid } from './platforms';
import type { Detail } from '../src/catalog';
import type { DownloadTask } from '../src/useDownloads';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const app = { id: 'test/source', name: 'Sample', description: '', source: 'remote' };
const file = { name: 'sample.apk', key: 'the-selected-key', abi: 'universal' };
const apk = {
  revision: 'release', abis: ['x86_64'], system_version: '16', candidates: [file],
  recommended: file.key, package_name: 'test.sample', package_source: 'official' as const,
  excluded: [], incomplete: false,
};
const detail: Detail = {
  app_id: app.id, release_repo: 'test/releases', status: 'available', description: '', version: 'v2',
  released_at: null, changelog: '', has_apk: true, is_stale: false, cached_at: 1, apk,
};
const task: DownloadTask = {
  app_id: app.id, release_repo: detail.release_repo, version: 'v2', file_name: file.name, selection_key: file.key,
  package_name: apk.package_name, attempt_id: '1'.repeat(32), received: 1024, total: null,
  status: 'downloading', reason: null, digest: 'pending', sha256: null, facts: null,
};
const verified: DownloadTask = {
  ...task, status: 'verified', digest: 'verified', sha256: 'a'.repeat(64),
  facts: { package_name: apk.package_name, version_name: '2.0', version_code: 42, min_sdk: 24,
    signer_sha256: ['b'.repeat(64)], split: false, native_abis: [], device_abis: ['x86_64'], device_sdk: 36,
    system_version: '16' },
};

const reply = (revision: number, ...tasks: DownloadTask[]) => ({ revision, tasks });
const read = vi.fn<() => Promise<ReturnType<typeof reply>>>();
const start = vi.fn<(args: { request: { attemptId: string } }) => Promise<ReturnType<typeof reply>>>();
const cancel = vi.fn<() => Promise<ReturnType<typeof reply>>>();
const browse = vi.fn<() => Promise<Detail>>();
const click = (name: string | RegExp) => fireEvent.click(screen.getByRole('button', { name }));
const readyDownload = () => waitFor(() => {
  const button = screen.getByRole('button', { name: '下载并核验' });
  expect(button.hasAttribute('disabled')).toBe(false);
  return button;
});
const signal = async (type = 'yezi://downloads-changed', target: Window | Document = window) =>
  act(async () => { target.dispatchEvent(new Event(type)); });

beforeEach(() => {
  vi.resetAllMocks();
  history.replaceState({ tab: 'mine', app }, '');
  read.mockResolvedValue(reply(0));
  browse.mockResolvedValue(detail);
  vi.mocked(invoke).mockImplementation(async (name, args) => {
    switch (name) {
      case 'get_startup_snapshot': return { capabilities: browseAndroid, generation: 1, apps: [app] };
      case 'device_info': return null;
      case 'refresh_catalog': return;
      case 'favorite_apps': return [app];
      case 'browse_detail': return browse();
      case 'apk_installs': return { enabled: false, revision: 0, installs: [], installed: [] };
      case 'apk_downloads': return read();
      case 'start_apk_download': return start(args as Parameters<typeof start>[0]);
      case 'cancel_apk_download': return cancel();
      default: throw Error(name);
    }
  });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it('starts only on tap with the chosen key and an opaque attempt, then cancels and retries from My downloads', async () => {
  start.mockImplementation(async ({ request }) => reply(start.mock.calls.length === 1 ? 1 : 3,
    { ...task, attempt_id: request.attemptId }));
  history.replaceState({ tab: 'mine' }, '');
  render(<App />);
  fireEvent.click(await screen.findByRole('button', { name: '查看 Sample 详情' }));
  await screen.findByText('下载并核验');
  expect(start).not.toHaveBeenCalled();
  click('下载并核验');
  click('下载并核验');
  await screen.findByText('正在下载');
  expect(screen.getByRole('progressbar').hasAttribute('aria-valuenow')).toBe(false);
  expect(screen.getByText('1.0 KB')).toBeTruthy();
  expect(start).toHaveBeenCalledTimes(1);
  expect(start).toHaveBeenCalledWith({
    request: { appId: app.id, selectionKey: file.key, previousAttemptId: null, attemptId: expect.stringMatching(/^[0-9a-f]{32}$/) },
  });
  const { attemptId } = start.mock.calls[0][0].request;
  cancel.mockResolvedValue(reply(2, { ...task, attempt_id: attemptId, status: 'cancelled' }));
  click('返回');
  fireEvent.click(await screen.findByRole('button', { name: /下载任务/ }));
  expect(screen.getByText(detail.release_repo)).toBeTruthy();
  click('取消下载');
  await screen.findByText('已取消下载');
  expect(invoke).toHaveBeenCalledWith('cancel_apk_download', { request: { attemptId } });
  click('重试下载');
  await screen.findByText('正在下载');
  expect(start.mock.calls[1][0].request).toMatchObject({ appId: app.id, selectionKey: file.key, previousAttemptId: attemptId });
  expect(start.mock.calls[1][0].request.attemptId).not.toBe(attemptId);
  read.mockResolvedValue(reply(2, { ...task, attempt_id: attemptId, status: 'cancelled' }));
  await signal('orientationchange');
  expect(screen.getByText('正在下载')).toBeTruthy();
});

it('explains failure to allocate a private directory before a task exists', async () => {
  start.mockRejectedValueOnce('no_space');
  render(<App />);
  fireEvent.click(await readyDownload());
  await screen.findByText(/设备可用空间不足/);
  expect(screen.queryByRole('progressbar')).toBeNull();
});

it('keeps a terminal snapshot over late start receipts and old progress, then shows actual archive facts', async () => {
  let release!: (value: ReturnType<typeof reply>) => void;
  start.mockImplementation(async () => new Promise(resolve => { release = resolve; }));
  render(<App />);
  fireEvent.click(await readyDownload());
  const attempt_id = start.mock.calls[0][0].request.attemptId;
  read.mockResolvedValueOnce(reply(3, { ...verified, attempt_id }))
    .mockResolvedValueOnce(reply(2, { ...task, attempt_id, total: 2048 }));
  await signal();
  await screen.findByText('文件 SHA-256 与官方一致');
  await act(async () => release(reply(1, { ...task, attempt_id })));
  await signal('visibilitychange', document);
  expect(screen.queryByRole('progressbar')).toBeNull();
  click('核验详情');
  for (const text of ['a'.repeat(64), 'b'.repeat(64), '无原生库', '2.0 #42', '24 · 本机 36']) {
    expect(screen.getByText(text)).toBeTruthy();
  }
  expect(screen.queryByRole('button', { name: /安装|下载/ })).toBeNull();
  expect(screen.queryByText(/安装成功/)).toBeNull();
});

it('restores interrupted work without restarting and clears retry after a new selection is required', async () => {
  read.mockResolvedValue(reply(1, { ...task, status: 'interrupted' }));
  const view = render(<App />);
  await screen.findByText('下载已中断');
  view.unmount();
  render(<App />);
  await screen.findByText('重试下载');
  expect(start).not.toHaveBeenCalled();
  start.mockRejectedValueOnce('selection_changed');
  click('重试下载');
  await screen.findByText(/文件选择已失效/);
  browse.mockResolvedValue({ ...detail, release_repo: 'new/repo', apk: {
    ...apk, candidates: [{ ...file, key: 'new-key' }], recommended: 'new-key', revision: 'new',
  } });
  click('刷新详情');
  await screen.findByText('下载并核验');
  expect(screen.queryByText('重试下载')).toBeNull();
  expect(screen.queryByText(/文件选择已失效/)).toBeNull();
  expect(screen.getByText('上次下载')).toBeTruthy();
  expect(start).toHaveBeenCalledTimes(1);
});

it('does not offer a download without a trusted package mapping', async () => {
  browse.mockResolvedValue({ ...detail, apk: { ...apk, package_name: null, package_source: null } });
  render(<App />);
  await screen.findByText(/缺少已确认的包名/);
  click(/sample.apk/);
  expect(screen.queryByText('下载并核验')).toBeNull();
  expect(start).not.toHaveBeenCalled();
});

it('retains the last task on read failure and recovers on resume without applying an older revision', async () => {
  history.replaceState({ tab: 'mine', downloads: true }, '');
  read.mockResolvedValueOnce(reply(7, { ...task, status: 'failed', reason: 'no_space' }))
    .mockRejectedValueOnce(Error('storage')).mockResolvedValueOnce(reply(8));
  render(<App />);
  await screen.findByText(/设备可用空间不足/);
  await signal();
  expect(screen.getByText('无法读取最新下载任务')).toBeTruthy();
  expect(screen.getByRole('button', { name: '重试下载' }).hasAttribute('disabled')).toBe(true);
  await signal('pagehide');
  await signal();
  expect(read).toHaveBeenCalledTimes(2);
  await signal('pageshow');
  await screen.findByText(/还没有下载任务/);
  await signal();
  expect(screen.queryByText(/设备可用空间不足/)).toBeNull();
});

it('hides a zero or failed task count at the entry and only shows a confirmed zero in the title', async () => {
  history.replaceState({ tab: 'mine' }, '');
  render(<App />);
  await screen.findByRole('button', { name: '查看 Sample 详情' });
  click('下载任务');
  await screen.findByRole('heading', { name: '下载任务 0' });
  read.mockResolvedValueOnce(reply(1, verified)).mockRejectedValueOnce(Error('unreadable'));
  await signal();
  await screen.findByRole('heading', { name: '下载任务 1' });
  await signal();
  await screen.findByRole('heading', { name: '下载任务' });
  click('返回');
  await screen.findByRole('button', { name: '下载任务' });
});

it.each(['expired_at_finish', 'expired_on_retry'])('reopens a fresh identical selection after %s', async scenario => {
  history.replaceState({ tab: 'mine', downloads: true }, '');
  const expired: DownloadTask = scenario === 'expired_at_finish'
    ? { ...task, status: 'blocked', reason: 'selection_changed' } : { ...task, status: 'interrupted' };
  read.mockResolvedValue(reply(1, expired));
  render(<App />);
  if (scenario === 'expired_on_retry') {
    start.mockRejectedValueOnce('selection_changed');
    fireEvent.click(await screen.findByText('重试下载'));
  }
  fireEvent.click(await screen.findByText('查看详情'));
  await screen.findByText('刷新详情');
  click('刷新详情');
  await screen.findByText('重试下载');
  start.mockResolvedValueOnce(reply(2, { ...task, attempt_id: '2'.repeat(32) }));
  click('重试下载');
  await within(screen.getByRole('main', { name: app.name })).findByText('正在下载');
  expect(start.mock.calls[start.mock.calls.length - 1]?.[0].request).toMatchObject({ selectionKey: file.key, previousAttemptId: task.attempt_id });
});

it('restores the scrolled task list and focus after looking up an unavailable digest', async () => {
  history.replaceState({ tab: 'mine' }, '');
  const earlier = Array.from({ length: 24 }, (_, i) => ({ ...verified, app_id: 'other/' + i, attempt_id: String(i) }));
  read.mockResolvedValue(reply(1, ...earlier, { ...task, status: 'blocked', digest: 'unavailable' }));
  render(<App />);
  const entry = await screen.findByRole('button', { name: '下载任务 25' });
  entry.focus();
  click('下载任务 25');
  const list = await screen.findByRole('main', { name: '下载任务' });
  list.scrollTop = 900;
  const trigger = screen.getByRole('button', { name: '查看详情' });
  trigger.focus();
  fireEvent.click(trigger);
  const detail = await screen.findByRole('main', { name: app.name });
  expect(detail.scrollTop).toBe(0);
  expect(document.activeElement).toBe(detail);
  detail.scrollTop = 100;
  click('返回');
  expect((await screen.findByRole('main', { name: '下载任务' })).scrollTop).toBe(900);
  expect(document.activeElement).toBe(trigger);
  click('返回');
  await waitFor(() => expect(document.activeElement).toBe(entry));
});

it('ignores a delayed failed read after a successful cancellation snapshot', async () => {
  let reject!: () => void;
  read.mockResolvedValueOnce(reply(1, task))
    .mockImplementationOnce(() => new Promise((_, fail) => { reject = () => fail(Error('late')); }));
  cancel.mockResolvedValue(reply(2, { ...task, status: 'cancelled' }));
  render(<App />);
  await screen.findByText('正在下载');
  await signal();
  click('取消下载');
  await screen.findByText('已取消下载');
  await act(async () => reject());
  expect(screen.queryByText('无法读取最新下载任务')).toBeNull();
  expect(screen.getByRole('button', { name: '重试下载' }).hasAttribute('disabled')).toBe(false);
});

it('keeps the universal candidate browsable without offering a download on missing device facts', async () => {
  browse.mockResolvedValue({ ...detail, apk: { ...apk, abis: [], system_version: null } });
  render(<App />);
  await screen.findByText(file.name);
  expect(screen.queryByText('下载并核验')).toBeNull();
  expect(screen.getByText(/无法读取设备架构/)).toBeTruthy();
});

it.each(['unavailable', 'conflict'] as const)('avoids replaying stale %s evidence from the task list', async digest => {
  history.replaceState({ tab: 'mine', downloads: true }, '');
  vi.mocked(invoke).mockResolvedValueOnce({ capabilities: browseAndroid, generation: 1, apps: [] });
  read.mockResolvedValue(reply(1, { ...task, status: 'blocked', digest, reason: 'digest_' + digest }));
  render(<App />);
  await screen.findByText('核验未通过');
  expect(screen.queryByText('重试下载')).toBeNull();
  click('查看详情');
  await screen.findByText('刷新详情');
  expect(start).not.toHaveBeenCalled();
  click('返回');
  await screen.findByRole('main', { name: '下载任务' });
});

it('reads active progress after a lost notification and stops polling at the terminal state', async () => {
  vi.useFakeTimers();
  read.mockResolvedValueOnce(reply(1, { ...task, total: 4096 }))
    .mockResolvedValueOnce(reply(2, { ...task, status: 'inspecting' }))
    .mockResolvedValueOnce(reply(3, verified));
  await act(async () => { render(<App />); });
  expect(screen.getByRole('progressbar').getAttribute('aria-valuenow')).toBe('25');
  await act(() => vi.advanceTimersByTimeAsync(2_001));
  expect(screen.getByText('正在核对 APK')).toBeTruthy();
  await act(() => vi.advanceTimersByTimeAsync(2_001));
  expect(screen.getByText('文件 SHA-256 与官方一致')).toBeTruthy();
  await act(() => vi.advanceTimersByTimeAsync(8_000));
  expect(read).toHaveBeenCalledTimes(3);
});

it.each([
  ['mismatch', 'digest_mismatch', /与官方不符，文件已删除/],
  ['conflict', 'digest_conflict', /记录冲突/],
  ['unavailable', 'digest_unavailable', /暂时无法核实/],
  ['verified', 'package_mismatch', /实际包名与已确认/],
  ['verified', 'package_unknown', /缺少已确认的包名/],
  ['verified', 'unsupported_abi', /不支持此设备架构/],
  ['verified', 'unsupported_sdk', /低于 APK 要求/],
  ['verified', 'signature_unknown', /无法读取 APK 签名/],
  ['verified', 'split_apk', /拆分包/],
  ['verified', 'invalid_apk', /APK 损坏/],
  ['completed_unverified', null, /上游未提供官方 SHA-256，文件未校验/],
] as const)('separates %s from archive verdict %s', async (digest, reason, message) => {
  read.mockResolvedValue(reply(3, { ...task, status: reason ? 'blocked' : 'completed_unverified', digest, reason }));
  render(<App />);
  await waitFor(() => expect(screen.getByText(message)).toBeTruthy());
  if (reason) expect(screen.getByText('核验未通过')).toBeTruthy();
  expect(screen.queryByRole('button', { name: /安装/ })).toBeNull();
  expect(screen.queryByText(/安装成功/)).toBeNull();
  expect(start).not.toHaveBeenCalled();
});

it('reloads instead of applying a write receipt from the document before pagehide', async () => {
  let finish!: (snapshot: ReturnType<typeof reply>) => void;
  start.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  render(<App />);
  fireEvent.click(await readyDownload());
  read.mockRejectedValue('offline');
  await signal('pagehide');
  await signal('pageshow');
  await screen.findByText('无法读取最新下载任务');
  const calls = read.mock.calls.length;
  await act(async () => finish(reply(99, task)));
  expect(read).toHaveBeenCalledTimes(calls + 1);
  expect(screen.getByText('无法读取最新下载任务')).toBeTruthy();
  expect(screen.queryByText('正在下载')).toBeNull();
  read.mockResolvedValue(reply(2, verified));
  await signal();
  await screen.findByText(/与官方一致/);
});

it('retires a pending task read on pagehide and reads only once on repeated pageshow', async () => {
  history.replaceState({ tab: 'mine', downloads: true }, '');
  let finish!: (snapshot: ReturnType<typeof reply>) => void;
  read.mockReturnValueOnce(new Promise(resolve => { finish = resolve; })).mockResolvedValue(reply(1, verified));
  render(<App />);
  await waitFor(() => expect(read).toHaveBeenCalledTimes(1));
  await signal('pagehide');
  await signal('pageshow');
  await signal('pageshow');
  await screen.findByText(/与官方一致/);
  await act(async () => finish(reply(99, task)));
  expect(read).toHaveBeenCalledTimes(2);
  expect(screen.queryByText('正在下载')).toBeNull();
});
