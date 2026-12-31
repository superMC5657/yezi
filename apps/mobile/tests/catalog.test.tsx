// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { App } from '../src/App';
import type { CatalogRow } from '../src/commands';
import type { BrowsePage, Detail } from '../src/catalog';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const local = { id: 'localsend/localsend', name: 'LocalSend', description: '文件传输', source: 'remote' };
const other = { ...local, id: 'org/other', name: 'Other' };
const page = { items: [local], total: 1, has_more: false };
const release: Detail = {
  app_id: local.id, release_repo: 'org/releases', status: 'available', description: '应用简介',
  version: 'v1.1', released_at: '2026-12-01', changelog: '改进文件传输',
  has_apk: false, is_stale: false, cached_at: 1,
};
const uncached: Detail = {
  ...release, version: null, status: 'uncached', description: '', released_at: null,
  changelog: '', has_apk: null, cached_at: null,
};

function deferred<T>() {
  let finish!: (result: T) => void;
  const promise = new Promise<T>(resolve => { finish = resolve; });
  return { finish, promise };
}

const browse = vi.fn<() => Promise<BrowsePage>>();
const detail = vi.fn<(id: string, mode: string) => Promise<Detail>>();
const toggle = vi.fn<() => Promise<boolean>>();
const favorites = vi.fn<() => Promise<CatalogRow[]>>();
const call = vi.mocked(invoke);
const button = (name: string | RegExp) => screen.getByRole('button', { name });
const tap = (name: string | RegExp) => fireEvent.click(button(name));
const change = (value: string) => fireEvent.change(screen.getByRole('searchbox'), { target: { value } });
const main = () => within(screen.getByRole('main'));
async function back() {
  await act(async () => {
    const popped = new Promise(resolve => window.addEventListener('popstate', resolve, { once: true }));
    history.back();
    await popped;
  });
}

beforeEach(() => {
  history.replaceState(null, '');
  vi.resetAllMocks();
  let revision = 0;
  browse.mockResolvedValue(page);
  detail.mockResolvedValue(release);
  favorites.mockResolvedValue([]);
  call.mockImplementation(async (name, args) => {
    switch (name) {
      case 'get_startup_snapshot': return { generation: ++revision, apps: [local] };
      case 'refresh_catalog': return;
      case 'device_info': return null;
      case 'browse_home': return { featured: [local, other], fallback: false, recent: [] };
      case 'browse_apps': return browse();
      case 'favorite_apps': return favorites();
      case 'toggle_favorite': return toggle();
      case 'browse_detail': {
        const { appId, mode } = args as { appId: string; mode: string };
        return detail(appId, mode);
      }
      default: throw Error(name);
    }
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

it('discards an old search and preserves filters, scroll, loaded pages and keyboard focus on return', async () => {
  const view = render(<App />);
  await screen.findByText('精选');
  expect(screen.getAllByRole('navigation')[0].textContent).toBe('首页发现我的');
  tap('发现');
  await main().findByText('LocalSend');
  tap(/分类，/);
  tap('网络应用');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  await waitFor(() => expect(call).toHaveBeenCalledWith('browse_apps',
    { query: '', category: 'network', platforms: ['android'], page: 1 }));
  const stale = deferred<BrowsePage>();
  browse.mockReturnValueOnce(stale.promise)
    .mockResolvedValueOnce({ ...page, total: 2, has_more: true })
    .mockResolvedValueOnce({ items: [other, local], total: 2, has_more: false });
  change('slow');
  await waitFor(() => expect(browse).toHaveBeenCalledTimes(3));
  change('send');
  await main().findByText('加载更多');
  expect(screen.getByRole('heading', { name: '发现 2' })).toBeTruthy();
  tap('加载更多');
  await main().findByText('Other');
  expect(main().getAllByRole('button', { name: /详情$/ }).map(row => row.getAttribute('aria-label')))
    .toEqual(['查看 Other 详情', '查看 LocalSend 详情']);
  expect(call).toHaveBeenCalledWith('browse_apps',
    { query: 'send', category: 'network', platforms: ['android'], page: 2 });
  await act(async () => stale.finish({ items: [], total: 0, has_more: false }));
  screen.getByRole('main').scrollTop = 215;
  button('查看 LocalSend 详情').focus();
  tap('查看 LocalSend 详情');
  await screen.findByText('改进文件传输');
  await back();
  expect(document.activeElement).toBe(button('查看 LocalSend 详情'));
  expect(screen.getByRole('main').scrollTop).toBe(215);
  expect(screen.getByDisplayValue('send')).toBeTruthy();
  expect(button(/分类，当前为网络应用/)).toBeTruthy();
  expect(main().getByText('Other')).toBeTruthy();
  expect(browse).toHaveBeenCalledTimes(5);

  // Rebuild the document on the detail route, then return before the saved prefix arrives.
  browse.mockResolvedValueOnce({ ...page, total: 2, has_more: true })
    .mockResolvedValueOnce({ items: [local, other], total: 2, has_more: false });
  tap(/平台，当前为 Android/);
  tap('全部平台');
  await back();
  await main().findByText('加载更多');
  tap('加载更多');
  await main().findByText('Other');
  screen.getByRole('main').scrollTop = 378;
  tap('查看 LocalSend 详情');
  await screen.findByText('改进文件传输');
  view.unmount();
  const pending = deferred<BrowsePage>();
  browse.mockReturnValueOnce(pending.promise);
  call.mockClear();
  const restored = render(<App />);
  await main().findByText('改进文件传输');
  await back();
  expect(screen.getByDisplayValue('send')).toBeTruthy();
  expect(button(/分类，当前为网络应用/)).toBeTruthy();
  expect(button(/平台，当前为 全部平台/)).toBeTruthy();
  await waitFor(() => expect(call).toHaveBeenCalledWith('browse_apps', {
    query: 'send', category: 'network', platforms: ['windows', 'macos', 'linux', 'ios', 'android', 'other'], page: 2,
  }));
  await act(async () => pending.finish({ items: [local, other], total: 2, has_more: false }));
  await main().findByText('Other');
  expect(screen.getByRole('main').scrollTop).toBe(378);
  expect(browse).toHaveBeenCalledTimes(8);

  restored.unmount();
  browse.mockResolvedValueOnce({ items: [other, local], total: 2, has_more: false });
  render(<App />);
  await main().findByText('Other');
  expect(screen.getByDisplayValue('send')).toBeTruthy();
  expect(screen.getByRole('main').scrollTop).toBe(378);
  expect(browse).toHaveBeenCalledTimes(9);
});

it('keeps failure, no matches, empty selection and all platforms distinct', async () => {
  browse.mockRejectedValueOnce(Error('storage')).mockResolvedValueOnce({ items: [], total: 0, has_more: false });
  render(<App />);
  tap('发现');
  await main().findByText('应用列表加载失败');
  tap('重试');
  await main().findByText(/没有匹配/);
  tap(/平台，当前为 Android/);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Android' }));
  await back();
  expect(main().getByText(/未选择平台，请/)).toBeTruthy();
  tap(/平台，当前为 未选择平台/);
  tap('全部平台');
  await back();
  await main().findByText('LocalSend');
  expect(call).toHaveBeenCalledWith('browse_apps', {
    query: '', category: '', platforms: ['windows', 'macos', 'linux', 'ios', 'android', 'other'], page: 1,
  });
  tap('清除条件');
  expect(button(/平台，当前为 Android/)).toBeTruthy();
  await back();
  expect(button('首页').getAttribute('aria-current')).toBe('page');
});

it('shows effective release identity, literal notes and no APK without exposing install actions', async () => {
  render(<App />);
  await screen.findByText('精选');
  tap('查看 LocalSend 详情');
  await main().findByText('此版本未找到 APK');
  for (const value of [local.id, release.release_repo, 'v1.1', '2026-12-01', release.changelog]) {
    expect(main().getByText(value)).toBeTruthy();
  }
  expect(screen.queryByRole('button', { name: /安装|下载/ })).toBeNull();
  expect(detail.mock.calls).toEqual([[local.id, 'cached']]);
});

it('ignores a late detail reply after switching projects and distinguishes a confirmed empty release', async () => {
  const late = deferred<Detail>();
  detail.mockResolvedValueOnce(uncached).mockReturnValueOnce(late.promise)
    .mockResolvedValueOnce({ ...uncached, app_id: other.id, release_repo: other.id, status: 'empty' });
  render(<App />);
  await screen.findByText('精选');
  tap('查看 LocalSend 详情');
  await waitFor(() => expect(detail).toHaveBeenCalledWith(local.id, 'normal'));
  await back();
  tap('查看 Other 详情');
  await main().findByText('尚未发布正式版');
  await act(async () => late.finish(release));
  expect(main().queryByText(release.changelog)).toBeNull();
  expect(main().getByRole('heading', { name: 'Other' })).toBeTruthy();
});

it('retains a usable local summary when the first online detail request times out', async () => {
  vi.useFakeTimers();
  detail.mockResolvedValueOnce(uncached).mockReturnValueOnce(new Promise(() => {}));
  await act(async () => { render(<App />); });
  await act(async () => { tap('查看 LocalSend 详情'); });
  await act(() => vi.advanceTimersByTimeAsync(32_001));
  expect(main().getByText(/发布信息请求失败，显示本地概要/)).toBeTruthy();
  expect(main().getByText(local.description)).toBeTruthy();
  expect(main().getByText(release.release_repo)).toBeTruthy();
  await act(async () => { tap('刷新详情'); });
  expect(detail).toHaveBeenCalledWith(local.id, 'refresh');
});

it('serializes duplicate taps and retains the confirmed favorite when an un-save fails', async () => {
  const pending = deferred<boolean>();
  toggle.mockReturnValueOnce(pending.promise).mockRejectedValueOnce(Error('read only'));
  render(<App />);
  await screen.findByText('精选');
  tap('查看 LocalSend 详情');
  tap('收藏');
  tap('收藏');
  expect(toggle).toHaveBeenCalledTimes(1);
  expect(call).toHaveBeenCalledWith('toggle_favorite', { appId: local.id });
  favorites.mockResolvedValue([local]);
  await act(async () => pending.finish(true));
  tap('取消收藏');
  await main().findByText(/收藏保存失败/);
  expect(button('取消收藏').getAttribute('aria-pressed')).toBe('true');
  await back();
  tap('我的');
  expect(main().getByText('LocalSend')).toBeTruthy();
});

it('reads persisted favorites after restart, opens stale detail offline and removes by source identity', async () => {
  vi.spyOn(window.navigator, 'onLine', 'get').mockReturnValue(false);
  favorites.mockResolvedValue([local]);
  detail.mockResolvedValue({ ...release, is_stale: true, status: 'unavailable' });
  toggle.mockResolvedValue(false);
  const view = render(<App />);
  tap('我的');
  await main().findByText('LocalSend');
  tap('查看 LocalSend 详情');
  await main().findByText(/缓存已过期/);
  expect(main().getByText(release.changelog)).toBeTruthy();
  expect(main().queryByText(/请求失败/)).toBeNull();
  expect(detail.mock.calls).toEqual([[local.id, 'cached']]);
  favorites.mockResolvedValue([]);
  tap('取消收藏');
  await main().findByRole('button', { name: '收藏' });
  expect(call).toHaveBeenCalledWith('toggle_favorite', { appId: local.id });
  view.unmount();
  history.replaceState(null, '');
  render(<App />);
  tap('我的');
  await main().findByText(/还没有收藏/);
  expect(main().queryByText('LocalSend')).toBeNull();
});

it('a manual refresh from favorites never enables automatic network requests', async () => {
  favorites.mockResolvedValue([local]);
  detail.mockResolvedValue(uncached);
  render(<App />);
  tap('我的');
  await main().findByText('LocalSend');
  tap('查看 LocalSend 详情');
  await main().findByText(/详情尚未缓存/);
  expect(detail.mock.calls).toEqual([[local.id, 'cached']]);
  tap('刷新详情');
  await waitFor(() => expect(detail).toHaveBeenCalledWith(local.id, 'refresh'));
  await act(async () => { window.dispatchEvent(new Event('orientationchange')); });
  expect(detail.mock.calls.map(([, mode]) => mode)).toEqual(['cached', 'cached', 'refresh', 'cached']);
});

it('renews the featured visit only on re-entry from another tab', async () => {
  const random = vi.spyOn(Math, 'random').mockReturnValue(0.25);
  const seeds = () => call.mock.calls.filter(([name]) => name === 'browse_home').map(([, args]) => args);
  render(<App />);
  await screen.findByText('精选');
  tap('查看 LocalSend 详情');
  await back();
  await act(async () => { window.dispatchEvent(new Event('orientationchange')); });
  expect(seeds()).toHaveLength(2);
  expect(seeds()[1]).toEqual(seeds()[0]);
  tap('我的');
  random.mockReturnValue(0.5);
  await back();
  await waitFor(() => expect(seeds()).toHaveLength(3));
  expect(seeds()[2]).not.toEqual(seeds()[0]);
});

it.each(['success', 'failure', 'source change', 'unverified source'])('keeps a manual refresh across rotation: %s', async result => {
  const pending = deferred<Detail>();
  favorites.mockResolvedValue([{ ...local, latest_version: 'v-old', released_at: '2020-01-01' }]);
  detail.mockImplementation(async (_, mode) => mode === 'refresh' ? pending.promise : release);
  render(<App />);
  tap('我的');
  await main().findByText('LocalSend');
  tap('查看 LocalSend 详情');
  await main().findByText(release.changelog);
  tap('刷新详情');
  await waitFor(() => expect(detail).toHaveBeenCalledWith(local.id, 'refresh'));
  if (result === 'source change') detail.mockResolvedValue({ ...uncached, release_repo: 'org/new' });
  if (result === 'unverified source') detail.mockRejectedValue(Error('storage'));
  await act(async () => { window.dispatchEvent(new Event('orientationchange')); });
  await act(async () => pending.finish(result === 'failure'
    ? { ...release, status: 'unavailable', is_stale: true }
    : { ...release, changelog: '手动刷新完成' }));
  expect(detail.mock.calls.filter(([, mode]) => mode !== 'cached')).toEqual([[local.id, 'refresh']]);
  if (result === 'unverified source') {
    expect(main().queryByText('手动刷新完成')).toBeNull();
    expect(main().getByText(/发布信息请求失败/)).toBeTruthy();
  } else if (result === 'source change') {
    expect(main().getByText('org/new')).toBeTruthy();
    expect(main().queryByText(/v-old|2020-01-01|手动刷新完成/)).toBeNull();
  } else {
    expect(main().getByText(result === 'failure' ? /发布信息请求失败/ : '手动刷新完成')).toBeTruthy();
  }
});

it.each(['category', 'platform'])('keeps a restored %s dialog outside the inert background', async overlay => {
  history.replaceState({ tab: 'discover', overlay }, '');
  render(<App />);
  expect((await screen.findByRole('dialog')).closest('[inert]')).toBeNull();
  expect(screen.getByRole('navigation').hasAttribute('inert')).toBe(true);
});

it('can retry startup and a failed offline cache read from a restored detail', async () => {
  vi.spyOn(window.navigator, 'onLine', 'get').mockReturnValue(false);
  history.replaceState({ tab: 'mine', app: local }, '');
  call.mockRejectedValueOnce(Error('storage'));
  detail.mockRejectedValueOnce(Error('read'));
  render(<App />);
  await main().findByText(/无法打开本地目录/);
  tap('重试');
  await main().findByText(/无法读取缓存详情/);
  tap('重试');
  await main().findByText(release.changelog);
  expect(detail.mock.calls).toEqual([[local.id, 'cached'], [local.id, 'cached']]);
});
