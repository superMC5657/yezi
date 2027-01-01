// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { NetworkSettings } from '../src/NetworkSettings';
import { setLanguage } from '../src/i18n';
import { ios } from './platforms';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const read = vi.fn<() => Promise<unknown>>();
const save = vi.fn<(args: unknown) => Promise<unknown>>();
const test = vi.fn<(args: unknown) => Promise<unknown>>();
const direct = { active_mirror: 'direct', proxy: 'direct', generation: '1/1', quotas: [] };
const mirrored = { ...direct, active_mirror: 'https://mirror.example', proxy: 'system' };
const quota = {
  host: 'github.com', resource: 'core', rate_limit_remaining: 0, rate_limit_limit: 60, rate_limit_reset: null,
};

beforeEach(() => {
  vi.resetAllMocks();
  read.mockResolvedValue(direct);
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    switch (command) {
      case 'network_settings': return read();
      case 'switch_mirror': return save(args);
      case 'test_proxy': return test(args);
      default: throw Error(command);
    }
  });
});

afterEach(() => {
  cleanup();
  setLanguage('zh-CN');
});

const click = (name: string) => fireEvent.click(screen.getByRole('button', { name }));
const input = () => screen.getByRole<HTMLInputElement>('textbox', { name: '下载加速镜像' });
const edit = (value: string) => fireEvent.change(input(), { target: { value } });
const notify = () => fireEvent(window, new Event('yezi://network-changed'));

it('keeps the last confirmed mirror after invalid input, a failed speed test or a failed write', async () => {
  read.mockResolvedValue(mirrored);
  render(<NetworkSettings systemProxy />);
  await screen.findByText('已启用');
  click('展开 下载加速镜像');
  edit('http://wrong.example');
  test.mockRejectedValueOnce('invalid_mirror');
  click('测速');
  await screen.findByText(/不含凭据/);
  expect(test).toHaveBeenCalledWith({ proxyUrl: 'http://wrong.example' });
  edit('slow.example');
  test.mockResolvedValueOnce({ generation: '1/1', success: false, latency_ms: 9999, message: 'secret' });
  click('测速');
  await screen.findByText(/不可达/);
  expect(save).not.toHaveBeenCalled();
  save.mockRejectedValueOnce('secret');
  click('保存');
  await screen.findByText(/镜像未保存/);
  expect(screen.queryByText(/secret/)).toBeNull();
  expect(input().value).toBe('slow.example');
  edit(mirrored.active_mirror);
  expect(screen.queryByText('保存')).toBeNull();
  click('不使用镜像');
  save.mockResolvedValueOnce('direct');
  click('保存');
  await screen.findByText('镜像设置已保存');
  expect(save).toHaveBeenLastCalledWith({ mirrorId: '' });
  expect(input().value).toBe('');
  expect(screen.getByText('已启用')).toBeTruthy();
});

it('accepts canonical saved URLs and ignores a pre-commit read without losing new proxy state', async () => {
  render(<NetworkSettings systemProxy />);
  await screen.findByText('未配置');
  click('展开 下载加速镜像');
  let release!: (payload: unknown) => void;
  read.mockImplementationOnce(() => new Promise(resolve => { release = resolve; }));
  notify();
  edit('mirror.example');
  save.mockResolvedValueOnce(mirrored.active_mirror);
  click('保存');
  await screen.findByText('镜像设置已保存');
  await act(async () => release({ ...direct, proxy: 'system', generation: '2/1' }));
  expect(screen.getByText('已启用')).toBeTruthy();
  expect(input().value).toBe(mirrored.active_mirror);
  expect(save).toHaveBeenCalledWith({ mirrorId: 'mirror.example' });
});

it.each(['2/1', '1/2'])('discards late latency and quota replies after generation %s', async generation => {
  render(<NetworkSettings systemProxy />);
  await screen.findByText('未配置');
  click('展开 下载加速镜像');
  let late!: (value: unknown) => void;
  let stale!: (value: unknown) => void;
  read.mockImplementationOnce(() => new Promise(resolve => { stale = resolve; }));
  notify();
  test.mockImplementationOnce(() => new Promise(resolve => { late = resolve; }));
  click('测速');
  read.mockResolvedValueOnce({ ...direct, generation, proxy: 'unavailable', quotas: [quota] });
  notify();
  await screen.findByText(/无法解析/);
  click('展开 API 配额');
  expect(screen.getByText(/剩余 0 \/ 60/)).toBeTruthy();
  test.mockResolvedValueOnce({ generation, success: true, latency_ms: 555 });
  click('测速');
  await screen.findByText(/555 ms/);
  await act(async () => {
    late({ generation: '1/1', success: true, latency_ms: 100 });
    stale({ ...direct, quotas: [{ ...quota, rate_limit_remaining: 40 }] });
  });
  expect(screen.getByText(/555 ms/)).toBeTruthy();
  expect(screen.queryByText(/100 ms/)).toBeNull();
  expect(screen.getByText(/剩余 0 \/ 60/)).toBeTruthy();
  expect(screen.queryByText(/40 \/ 60/)).toBeNull();
});

it('ignores an old test after editing and preserves the draft through quota events', async () => {
  render(<NetworkSettings systemProxy />);
  await screen.findByText('未配置');
  click('展开 下载加速镜像');
  let late!: (value: unknown) => void;
  test.mockImplementationOnce(() => new Promise(resolve => { late = resolve; }));
  click('测速');
  edit('mirror.example');
  await act(async () => { notify(); late({ generation: '1/1', success: true, latency_ms: 200 }); });
  expect(screen.queryByText(/200 ms/)).toBeNull();
  expect(input().value).toBe('mirror.example');
});

it('distinguishes missing quota info, unknown resets and three GitHub resources plus other hosts', async () => {
  setLanguage('en-US');
  read.mockResolvedValueOnce({ ...direct, quotas: null });
  render(<NetworkSettings systemProxy />);
  await screen.findByText('None');
  click('Expand API quota');
  expect(screen.getByText('Could not load quotas')).toBeTruthy();
  read.mockResolvedValueOnce({ ...direct, quotas: [
    quota, { ...quota, host: 'codeberg.org', rate_limit_remaining: 15, rate_limit_reset: 1893456000 },
    { ...quota, resource: 'search', rate_limit_remaining: 5 },
  ] });
  click('Reload network settings');
  await screen.findByText('codeberg.org');
  for (const label of ['REST Core', 'REST Search', 'GraphQL']) expect(screen.getByText('GitHub · ' + label)).toBeTruthy();
  expect(screen.getByText('15 / 60 remaining')).toBeTruthy();
  expect(screen.getByText('5 / 60 remaining')).toBeTruthy();
  expect(screen.getByText('Unknown / Unknown remaining')).toBeTruthy();
  expect(screen.getAllByText('Reset Unknown')).toHaveLength(3);
  expect(screen.getByText(/Reset .*20(29|30)/)).toBeTruthy();
});

it('retries failed reads and unsubscribes on close', async () => {
  read.mockRejectedValueOnce('secret');
  const view = render(<NetworkSettings systemProxy />);
  await screen.findByText(/无法读取网络设置/);
  expect(screen.queryByText(/secret/)).toBeNull();
  click('重读网络设置');
  await screen.findByText('未配置');
  click('展开 下载加速镜像');
  view.unmount();
  notify();
  expect(read).toHaveBeenCalledTimes(2);
});

it('retires a delayed mirror receipt when settings are replaced', async () => {
  render(<NetworkSettings systemProxy />);
  await screen.findByText('未配置');
  click('展开 下载加速镜像');
  let finish!: () => void;
  save.mockImplementationOnce(() => new Promise(resolve => { finish = () => resolve('https://old.example'); }));
  edit('old.example');
  click('保存');
  read.mockResolvedValueOnce(mirrored);
  await act(async () => { window.dispatchEvent(new Event('yezi://settings-changed')); });
  await act(async () => finish());
  expect(input().value).toBe(mirrored.active_mirror);
  expect(screen.queryByText('镜像设置已保存')).toBeNull();
});

it('can edit a saved mirror and read quotas without a system proxy adapter', async () => {
  read.mockResolvedValue({ ...mirrored, proxy: 'unavailable', quotas: [quota] });
  render(<NetworkSettings systemProxy={ios.system_proxy} />);
  await screen.findByText(mirrored.active_mirror);
  expect(screen.queryByText('系统代理')).toBeNull();
  expect(screen.queryByText(/无法解析/)).toBeNull();
  expect(screen.queryByRole('textbox')).toBeNull();
  click('展开 下载加速镜像');
  edit('draft.example');
  click('取消');
  expect(input().value).toBe(mirrored.active_mirror);
  edit('next.example');
  save.mockResolvedValueOnce('https://next.example');
  click('保存');
  await screen.findByText('镜像设置已保存');
  click('收起 下载加速镜像');
  expect(screen.getByText('https://next.example')).toBeTruthy();
  click('展开 API 配额');
  expect(screen.getByText(/剩余 0 \/ 60/)).toBeTruthy();
});

it('keeps the manual mirror when re-reading an unusable system proxy', async () => {
  read.mockResolvedValueOnce({ ...mirrored, proxy: 'unavailable' }).mockResolvedValue(mirrored);
  render(<NetworkSettings systemProxy />);
  await screen.findByText('无法解析，已回退直连');
  expect(screen.getByText(mirrored.active_mirror)).toBeTruthy();
  click('重读系统代理');
  await screen.findByText('已启用');
  expect(invoke).toHaveBeenLastCalledWith('network_settings', { recheck: true });
  await act(async () => { notify(); });
  expect(invoke).toHaveBeenLastCalledWith('network_settings', undefined);
  click('展开 下载加速镜像');
  expect(input().value).toBe(mirrored.active_mirror);
  expect(save).not.toHaveBeenCalled();
});
