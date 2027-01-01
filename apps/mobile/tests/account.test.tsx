// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { useEffect, useState } from 'react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { App } from '../src/App';
import { AccountDialog } from '../src/Account';
import { AccountAction, ViewerContent } from '../src/AccountAction';
import { Account, useAccountSession, type AccountSnapshot, type Purpose } from '../src/useAccount';
import { CMD, type Capabilities } from '../src/commands';
import { browseAndroid, installAndroid, ios } from './platforms';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const app = { id: 'fixture/both', source: 'remote', name: 'Fixture Both', description: '', platforms: ['android', 'ios'] };
const anonymous: AccountSnapshot = {
  status: 'anonymous', generation: 1, user: null, attempt: 0, client_id: '', flow: 'idle',
  user_code: null, verification_uri: null, retry_ms: null, failures: 0,
};
const waiting: AccountSnapshot = {
  ...anonymous, attempt: 1, flow: 'waiting', user_code: 'XXXX-XXXX',
  verification_uri: 'https://github.com/login/device', retry_ms: 5000,
};
const alice: AccountSnapshot = { ...anonymous, generation: 2, status: 'signed_in',
  user: { login: 'fixture-alice', avatar_url: 'data:image/png;base64,AA==',
    has_list_scope: true, has_org_scope: true, is_expired: false } };
const bob = { ...alice, generation: 3, user: { ...alice.user!, login: 'fixture-bob' } };

type Request = { action: string; generation?: number; attempt?: number; clientId?: string };
const account = vi.fn<(request: Request) => Promise<AccountSnapshot>>();
const system = vi.fn<() => Promise<boolean>>();
const mirror = vi.fn<() => Promise<string>>();
const quota = vi.fn<() => Promise<unknown>>();
let row: AccountSnapshot;

const api = vi.mocked(invoke);
const requests = (action: string) => account.mock.calls.map(([req]) => req).filter(req => req.action === action);
const dialog = () => within(screen.getByRole('dialog'));
const main = () => within(screen.getByRole('main'));
const click = (name: string | RegExp) => fireEvent.click(screen.getByRole('button', { name }));
const entry = () => fireEvent.click(main().getByRole('button', { name: /GitHub|fixture-/ }));
const signal = (event = 'yezi://account-changed') => act(async () => { window.dispatchEvent(new Event(event)); });
const advance = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const settle = () => act(async () => {});
const project = async (next: AccountSnapshot) => { row = next; await signal(); };

function delayed<T>() {
  let finish!: (value: T) => void;
  const promise = new Promise<T>(resolve => { finish = resolve; });
  return { promise, finish };
}

function shell(capabilities: Capabilities) {
  api.mockImplementation(async (name, args) => {
    switch (name) {
      case CMD.startup: return { capabilities, generation: 1, apps: [app] };
      case CMD.device: return null;
      case CMD.refresh: return null;
      case CMD.favorites: return [app];
      case CMD.detail: return { app_id: app.id, status: 'available', cached_at: 1, version: 'v1', changelog: 'Notes',
        release_repo: app.id, has_apk: false };
      case CMD.downloads: return { revision: 1, tasks: [] };
      case CMD.installs: return { enabled: true, revision: 1, installs: [], installed: [] };
      case CMD.account: return account((args as { request: Request }).request);
      case CMD.accountAction: return system();
      case CMD.switchMirror: return mirror();
      case CMD.networkSettings: return quota();
      case CMD.settingsAnchor: return null;
      case CMD.catalogSources: return { revision: 1, sources: [] };
      default: throw Error(name);
    }
  });
}

beforeEach(() => {
  vi.resetAllMocks();
  history.replaceState({ tab: 'mine' }, '');
  shell(browseAndroid);
  row = anonymous;
  account.mockImplementation(async request => {
    if (request.action === 'start') row = { ...waiting, attempt: row.attempt + 1, client_id: request.clientId ?? '' };
    if (request.action === 'cancel' || request.action === 'abort') row = { ...row, flow: 'idle', user_code: null, verification_uri: null, retry_ms: null };
    if (request.action === 'logout') row = { ...anonymous, generation: row.generation + 1 };
    return row;
  });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

it.each([installAndroid, browseAndroid, ios])(
  'returns from GitHub to the same project with no remote mutation on $platform $install', async capabilities => {
    shell(capabilities);
    render(<App />);
    await screen.findByText('未登录');
    click('查看 Fixture Both 详情');
    await main().findByText('Notes');
    const source = screen.getByRole('main');
    source.scrollTop = 123;
    entry();
    expect(dialog().getByText(/无需登录也可浏览/)).toBeTruthy();
    click('获取用户码');
    await dialog().findByText('XXXX-XXXX');
    expect(requests('start')).toEqual([{ action: 'start', generation: 1, attempt: 0, clientId: '' }]);
    expect(JSON.stringify(history.state)).not.toMatch(/XXXX|device|clientId/);
    click('取消');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(requests('cancel')).toEqual([{ action: 'cancel', attempt: 1 }]);
    expect(screen.getByRole('main')).toBe(source);
    expect(source.scrollTop).toBe(123);
    entry();
    click('默认 Client ID');
    fireEvent.change(screen.getByRole('textbox'), { target: { value: ' ClientExample ' } });
    click('获取用户码');
    await dialog().findByText('XXXX-XXXX');
    expect(requests('start')[1]).toEqual({ action: 'start', generation: 1, attempt: 1, clientId: 'ClientExample' });
    await project({ ...alice, attempt: 2, flow: 'authorized' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.getByRole('main')).toBe(source);
    expect(source.scrollTop).toBe(123);
    expect(requests('refresh')).toEqual([{ action: 'refresh', generation: 2 }]);
    expect(JSON.stringify(history.state)).not.toContain('fixture-alice');
    expect(api.mock.calls.some(([name]) => name === CMD.toggle || name === CMD.install)).toBe(false);
    if (!capabilities.query) expect(api.mock.calls.some(([name]) => name === CMD.installs)).toBe(false);
  });

it('keeps copy and manual verification independent across browser denial, absence and an old reply', async () => {
  render(<App />);
  await screen.findByText('未登录');
  entry();
  click('获取用户码');
  await dialog().findByText('XXXX-XXXX');
  system.mockResolvedValueOnce(false).mockRejectedValueOnce('private detail').mockResolvedValueOnce(true);
  click('打开浏览器');
  await dialog().findByText(/未打开浏览器/);
  click('复制用户码');
  await dialog().findByText(/复制失败/);
  expect(dialog().getByText(waiting.verification_uri!)).toBeTruthy();
  expect(dialog().queryByText('private detail')).toBeNull();
  click('复制用户码');
  const copied = await dialog().findByRole('button', { name: '已复制' });
  expect(copied.textContent).toBe('复制用户码');
  const pending = delayed<boolean>();
  system.mockReturnValueOnce(pending.promise);
  click('打开浏览器');
  expect(api.mock.calls.filter(([name]) => name === CMD.accountAction).map(([, args]) => args))
    .toEqual(['open', 'copy', 'copy', 'open'].map(action => ({ action, attempt: 1 })));
  await project({ ...anonymous, attempt: 1, flow: 'expired' });
  expect(dialog().queryByText('XXXX-XXXX')).toBeNull();
  click('重新获取用户码');
  await dialog().findByText('XXXX-XXXX');
  await act(async () => pending.finish(false));
  expect(dialog().queryByText(/未打开浏览器|已复制/)).toBeNull();
});

it('orders a pending start, system Back and the following attempt even when the first start returns last', async () => {
  render(<App />);
  await screen.findByText('未登录');
  entry();
  const late = delayed<AccountSnapshot>();
  account.mockReturnValueOnce(late.promise);
  const trigger = dialog().getByRole('button', { name: '获取用户码' });
  act(() => { trigger.click(); trigger.click(); });
  expect(requests('start')).toHaveLength(1);
  expect(dialog().getByText('正在获取用户码…')).toBeTruthy();
  row = { ...anonymous, attempt: 1 };
  history.back();
  await waitFor(() => expect(requests('abort')).toEqual([{ action: 'abort', generation: 1, attempt: 0 }]));
  entry();
  click('获取用户码');
  await dialog().findByText('XXXX-XXXX');
  await act(async () => late.finish({ ...alice, flow: 'authorized', attempt: 1 }));
  expect(dialog().getByText('XXXX-XXXX')).toBeTruthy();
  expect(requests('refresh')).toEqual([]);
});

it('obeys the core retry interval and retires document timers on repeated rotation, return and suspension', async () => {
  vi.useFakeTimers();
  render(<App />);
  await settle();
  entry();
  click('获取用户码');
  await settle();
  for (const type of ['orientationchange', 'orientationchange', 'online', 'online']) await signal(type);
  await act(async () => {
    document.dispatchEvent(new Event('visibilitychange'));
    document.dispatchEvent(new Event('visibilitychange'));
  });
  account.mockResolvedValueOnce({ ...row, retry_ms: 10_000, failures: 1 });
  await advance(4999);
  expect(requests('poll')).toHaveLength(0);
  await advance(1);
  expect(requests('poll')).toEqual([{ action: 'poll', attempt: 1 }]);
  expect(dialog().getByText(/稍后自动重试/)).toBeTruthy();
  await advance(9999);
  expect(requests('poll')).toHaveLength(1);
  const lag = delayed<AccountSnapshot>();
  account.mockReturnValueOnce(lag.promise);
  await advance(1);
  await signal('orientationchange');
  await advance(50_000);
  expect(requests('poll')).toHaveLength(2);
  await signal('pagehide');
  row = { ...anonymous, attempt: 1, flow: 'network' };
  await signal('pageshow');
  await signal('pageshow');
  await act(async () => lag.finish(waiting));
  await advance(20_000);
  expect(requests('poll')).toHaveLength(2);
  expect(dialog().getByText(/停止检查/)).toBeTruthy();
  expect(dialog().queryByText('XXXX-XXXX')).toBeNull();
});

it.each([
  ['denied', /授权已拒绝/], ['expired', /用户码已过期/], ['interrupted', /登录已中断/],
  ['invalid_client', /检查 Client ID/], ['network', /网络连接失败/], ['storage', /账号存储不可用/],
] as const)('offers an explicit retry after %s', async (flow, message) => {
  row = { ...anonymous, flow };
  render(<App />);
  await settle();
  entry();
  expect(dialog().getByRole('alert').textContent).toMatch(message);
  click('重新获取用户码');
  await dialog().findByText('XXXX-XXXX');
});

it('distinguishes storage failure, offline cache, both scopes and expired authorization and notifies once', async () => {
  row = { ...anonymous, status: 'unavailable' };
  render(<App />);
  await screen.findByText('无法读取账号');
  entry();
  expect(requests('refresh')).toHaveLength(1);
  click('刷新');
  await settle();
  expect(requests('refresh')).toHaveLength(2);
  await project({ ...alice, status: 'offline' });
  expect(dialog().getByText(/无法验证授权/)).toBeTruthy();
  expect(dialog().getByText('fixture-alice')).toBeTruthy();
  expect(requests('logout')).toHaveLength(0);
  for (const scope of ['has_org_scope', 'has_list_scope'] as const) {
    await project({ ...alice, user: { ...alice.user!, [scope]: false } });
    expect(dialog().getByText(/缺少授权/).textContent).toContain(scope === 'has_org_scope' ? 'read:org' : 'user');
    expect(dialog().getByRole('button', { name: '重新授权' })).toBeTruthy();
  }
  const toast = vi.fn();
  window.addEventListener('yezi:toast', toast);
  await project({ ...alice, status: 'expired', generation: 3, user: { ...alice.user!, is_expired: true } });
  await signal();
  await signal('orientationchange');
  expect(dialog().getByText('授权已过期')).toBeTruthy();
  expect(toast).toHaveBeenCalledTimes(1);
  window.removeEventListener('yezi:toast', toast);
  click('退出登录');
  await main().findByText('未登录');
  expect(screen.queryByText('fixture-alice')).toBeNull();
  expect(main().getByText(app.name)).toBeTruthy();
});

it('does not resurrect a signed out user after an old refresh or expose the native exception', async () => {
  row = alice;
  const late = delayed<AccountSnapshot>();
  account.mockResolvedValueOnce(alice).mockReturnValueOnce(late.promise);
  render(<App />);
  await screen.findByText('fixture-alice');
  entry();
  click('退出登录');
  await main().findByText('未登录');
  await act(async () => late.finish(alice));
  expect(screen.queryByText('fixture-alice')).toBeNull();
  account.mockRejectedValueOnce('native detail');
  await signal();
  expect(dialog().getByText(/无法确认账号状态/)).toBeTruthy();
  expect(screen.queryByText(/native detail/)).toBeNull();
  click('重试');
  await main().findByText('未登录');
});

it('keeps a failed logout recoverable without a bridge, never falls back to WebView storage', async () => {
  shell(ios);
  const save = vi.spyOn(Storage.prototype, 'setItem');
  row = { ...anonymous, status: 'unavailable' };
  render(<App />);
  await settle();
  entry();
  account.mockRejectedValueOnce('storage error');
  click('退出登录');
  await dialog().findByText(/无法确认账号状态/);
  expect(requests('logout')).toEqual([{ action: 'logout', generation: 1 }]);
  expect(screen.queryByText('未登录')).toBeNull();
  click('重试');
  await dialog().findByText('无法读取账号');
  click('退出登录');
  await main().findByText('未登录');
  expect(save).not.toHaveBeenCalled();
  expect(system).not.toHaveBeenCalled();
});

it('reconciles an authorized poll once and refreshes permissions under the incoming identity', async () => {
  vi.useFakeTimers();
  row = alice;
  render(<App />);
  await settle();
  entry();
  click('切换账号');
  await settle();
  row = { ...bob, attempt: 1, flow: 'authorized' };
  await advance(5000);
  await advance(20);
  expect(requests('poll')).toHaveLength(1);
  expect(requests('refresh')).toEqual([{ action: 'refresh', generation: 2 }, { action: 'refresh', generation: 3 }]);
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(main().getByText('fixture-bob')).toBeTruthy();
  expect(screen.queryByText(/fixture-alice/)).toBeNull();
});

it('drops quota and private identity before delayed results for the new account arrive', async () => {
  const quotaRow = (remaining: number) => ({ generation: '1/1', proxy: 'direct', active_mirror: 'direct',
    quotas: [{ host: 'github.com', resource: 'core', rate_limit_remaining: remaining, rate_limit_limit: 100 }] });
  row = alice;
  quota.mockResolvedValue(quotaRow(7));
  render(<App />);
  await screen.findByText('fixture-alice');
  click('设置');
  await main().findByText('fixture-alice');
  click('展开 API 配额');
  await main().findByText(/剩余 7 \/ 100/);
  click('展开 下载加速镜像');
  const saving = delayed<string>();
  mirror.mockReturnValueOnce(saving.promise);
  fireEvent.change(screen.getByRole('textbox', { name: '下载加速镜像' }), { target: { value: 'mirror.example' } });
  click('保存');
  const b = delayed<unknown>();
  quota.mockReturnValue(b.promise);
  await project(bob);
  expect(main().queryByText(/剩余 7 \/ 100|fixture-alice/)).toBeNull();
  expect(main().getByText('fixture-bob')).toBeTruthy();
  await act(async () => saving.finish('https://mirror.example'));
  expect(main().getByText('镜像设置已保存')).toBeTruthy();
  expect(main().queryByText(/剩余 7 \/ 100/)).toBeNull();
  await act(async () => b.finish(quotaRow(88)));
  await main().findByText(/剩余 88 \/ 100/);
});

type Consumer = 'star' | 'follow' | 'profile' | 'comment';
const submit = vi.fn();
function Marker({ login }: { login: string }) {
  const [flag] = useState(login + ' private');
  return <span>{flag}</span>;
}

function Fixture({ purpose, target = app.id }: { purpose: Consumer; target?: string }) {
  const [modal, setModal] = useState<Purpose>();
  const session = useAccountSession({
    snapshot: { generation: 1, capabilities: browseAndroid }, readFailed: false, retry: vi.fn(),
  }, !!modal, next => {
    history.pushState({ overlay: 'account', purpose: next }, '');
    setModal(next);
  });
  useEffect(() => {
    const close = () => setModal(undefined);
    window.addEventListener('popstate', close);
    return () => window.removeEventListener('popstate', close);
  }, []);
  return <Account value={session}>
    <main>
      <p>Public</p>
      <ViewerContent>{viewer => <Marker login={viewer.login} />}</ViewerContent>
      <AccountAction purpose={purpose} label="Act" target={target} submit={submit}
        scope={purpose === 'follow' ? 'user' : undefined} />
    </main>
    {modal && <AccountDialog purpose={modal} />}
  </Account>;
}

it.each([
  ['star', /加星/], ['follow', /关注开发者/], ['profile', /项目偏好/], ['comment', /广场讨论/],
] as const)('keeps %s public and requires new consent after cancellation, sign-in and switching', async (purpose, message) => {
  render(<Fixture purpose={purpose} />);
  await settle();
  const original = screen.getByRole('main');
  original.scrollTop = 92;
  click('Act');
  expect(dialog().getByText(message)).toBeTruthy();
  click('取消');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(screen.getByRole('main')).toBe(original);
  expect(original.scrollTop).toBe(92);
  click('Act');
  click('获取用户码');
  await dialog().findByText('XXXX-XXXX');
  await project({ ...alice, attempt: 1, flow: 'authorized' });
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(submit).not.toHaveBeenCalled();
  expect(main().getByText('fixture-alice private')).toBeTruthy();
  click('Act');
  const previous = delayed<AccountSnapshot>();
  account.mockReturnValueOnce(previous.promise);
  click('确认 · Act');
  await project(bob);
  expect(main().queryByText(/fixture-alice/)).toBeNull();
  await act(async () => previous.finish(alice));
  expect(submit).not.toHaveBeenCalled();
  click('Act');
  expect(main().getByText('fixture-bob')).toBeTruthy();
  click('确认 · Act');
  await settle();
  expect(submit).toHaveBeenCalledExactlyOnceWith({ generation: 3, login: 'fixture-bob' });
});

it('retires a pending confirmation after changing targets, losing permission or closing the page', async () => {
  row = alice;
  const view = render(<Fixture purpose="follow" />);
  await settle();
  click('Act');
  const late = delayed<AccountSnapshot>();
  account.mockReturnValueOnce(late.promise);
  click('确认 · Act');
  view.rerender(<Fixture purpose="follow" target="different" />);
  await act(async () => late.finish(alice));
  expect(submit).not.toHaveBeenCalled();
  click('Act');
  row = { ...alice, user: { ...alice.user!, has_list_scope: false } };
  click('确认 · Act');
  await settle();
  expect(submit).not.toHaveBeenCalled();
  click('Act');
  expect(dialog().getByRole('button', { name: '重新授权' })).toBeTruthy();
  click('取消');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  await project(alice);
  click('Act');
  const closed = delayed<AccountSnapshot>();
  account.mockReturnValueOnce(closed.promise);
  click('确认 · Act');
  await signal('pagehide');
  await signal('pageshow');
  await act(async () => closed.finish(alice));
  expect(submit).not.toHaveBeenCalled();
});

it('cancels a restored attempt when Back precedes the first account response', async () => {
  history.replaceState({ tab: 'mine' }, '');
  history.pushState({ tab: 'mine', overlay: 'account' }, '');
  const late = delayed<AccountSnapshot>();
  account.mockReturnValueOnce(late.promise);
  render(<App />);
  await waitFor(() => expect(requests('read')).toHaveLength(1));
  click('取消');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  row = { ...waiting, attempt: 7, retry_ms: 1 };
  await act(async () => late.finish(row));
  expect(requests('cancel')).toEqual([{ action: 'cancel', attempt: 7 }]);
  await main().findByText('未登录');
  expect(requests('poll')).toEqual([]);
});

it('offers startup recovery from the account dialog when the local session cannot open', async () => {
  api.mockRejectedValueOnce('startup failed');
  render(<App />);
  await main().findByText('无法读取账号');
  entry();
  expect(requests('read')).toHaveLength(0);
  fireEvent.click(dialog().getByRole('button', { name: '重试' }));
  await dialog().findByText('获取用户码');
  expect(requests('read')).toHaveLength(1);
});

it.each([ios, { ...browseAndroid, copy_verification: false }, { ...browseAndroid, open_verification: false },
  { ...browseAndroid, copy_verification: undefined, open_verification: undefined }])(
  'keeps manual verification without unsupported or unknown actions %j', async capabilities => {
    shell(capabilities as Capabilities);
    row = waiting;
    render(<App />);
    await settle();
    entry();
    expect(dialog().getByText(waiting.verification_uri!)).toBeTruthy();
    expect(!!dialog().queryByText('复制用户码')).toBe(!!capabilities.copy_verification);
    expect(!!dialog().queryByText('打开浏览器')).toBe(!!capabilities.open_verification);
    expect(system).not.toHaveBeenCalled();
  });

it('restores the copy button name and retires a stopped code by reading without polling', async () => {
  vi.useFakeTimers();
  row = waiting;
  render(<App />);
  await settle();
  entry();
  system.mockResolvedValueOnce(true);
  click('复制用户码');
  await settle();
  await advance(1499);
  expect(dialog().getByRole('button', { name: '已复制' }).textContent).toBe('复制用户码');
  await advance(1);
  expect(dialog().getByRole('button', { name: '复制用户码' })).toBeTruthy();
  await project({ ...waiting, flow: 'network', failures: 10, retry_ms: 2000 });
  expect(dialog().getByText('XXXX-XXXX')).toBeTruthy();
  expect(dialog().queryByText('打开浏览器')).toBeNull();
  row = { ...anonymous, flow: 'expired' };
  await advance(2000);
  expect(dialog().queryByText('XXXX-XXXX')).toBeNull();
  expect(dialog().getByText(/用户码已过期/)).toBeTruthy();
  expect(requests('poll')).toEqual([]);
});

it('remembers the network group and removes the sign-in notice on immediate re-entry', async () => {
  render(<App />);
  await screen.findByText('未登录');
  click('设置');
  const trigger = await main().findByRole('button', { name: /GitHub/ });
  expect(trigger.closest('#settings-network')).toBeTruthy();
  act(() => trigger.focus());
  await waitFor(() => expect(api).toHaveBeenCalledWith(CMD.settingsAnchor, { anchor: 'network' }));
  entry();
  click('获取用户码');
  await dialog().findByText('XXXX-XXXX');
  await project({ ...alice, attempt: 1, flow: 'authorized' });
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(screen.getByText('已登录 GitHub')).toBeTruthy();
  entry();
  expect(screen.queryByText('已登录 GitHub')).toBeNull();
  expect(dialog().getByText('退出登录')).toBeTruthy();
});

it('keeps expired cards after a reload without announcing a past 401 again', async () => {
  const toast = vi.fn();
  window.addEventListener('yezi:toast', toast);
  try {
    row = alice;
    const first = render(<App />);
    await settle();
    const expired = { ...alice, generation: 3, status: 'expired' as const, user: { ...alice.user!, is_expired: true } };
    await project(expired);
    expect(toast).toHaveBeenCalledTimes(1);
    first.unmount();
    render(<App />);
    await main().findByText('授权已过期');
    await signal();
    await signal('pagehide');
    await signal('pageshow');
    expect(toast).toHaveBeenCalledTimes(1);
    await project({ ...bob, generation: 4 });
    await project({ ...expired, generation: 5 });
    expect(toast).toHaveBeenCalledTimes(2);
  } finally {
    window.removeEventListener('yezi:toast', toast);
  }
});

it('falls back to an initial on decode failure and retries a replacement avatar', async () => {
  row = alice;
  render(<App />);
  await settle();
  const avatar = () => screen.getByRole('main').querySelector('.account-avatar')!;
  fireEvent.error(avatar().querySelector('img')!);
  expect(avatar().textContent).toBe('F');
  await project({ ...alice, user: { ...alice.user!, avatar_url: 'data:image/png;base64,AQ==' } });
  expect(avatar().querySelector('img')).toBeTruthy();
});
