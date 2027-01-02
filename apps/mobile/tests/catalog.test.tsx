// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { App } from '../src/App';
import { browseAndroid } from './platforms';
import type { CatalogRow } from '../src/commands';
import type { Detail } from '../src/catalog';
import type { BrowsePage } from '../src/discover';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const local = { id: 'localsend/localsend', name: 'LocalSend', description: '文件传输', source: 'remote' };
const other = { ...local, id: 'org/other', name: 'Other' };
const listing = (items: CatalogRow[], total = items.length): BrowsePage => ({
  items, total, has_more: items.length < total, matched: total, unconfirmed: 0, platform_counts: { android: total },
});
const page = listing([local]);
const asked = (query: string, category: string, platforms: string[], page: number) => ['browse_apps',
  { filter: { query, category, platforms, sort: 'default', ascending: false, page, found: [] } }] as const;
const release: Detail = {
  app_id: local.id, release_repo: 'org/releases', status: 'available', description: '应用简介',
  version: 'v1.1', released_at: '2026-12-01', changelog: '改进文件传输',
  has_apk: false, is_stale: false, cached_at: 1,
};
const uncached: Detail = {
  ...release, version: null, status: 'uncached', description: '', released_at: null,
  changelog: '', has_apk: null, cached_at: null,
};
const play = { key: 'play-v1', name: 'app-play-arm64.apk', abi: 'arm64-v8a' };
const foss = { key: 'foss-v1', name: 'app-foss-arm64.apk', abi: 'arm64-v8a' };
const options: NonNullable<Detail['apk']> = {
  revision: 'original', candidates: [play, foss], recommended: null, abis: ['arm64-v8a', 'armeabi-v7a'], system_version: '16',
  package_name: 'example.app', package_source: 'official', incomplete: false,
  excluded: [{ name: 'app-x86.apk', abi: 'x86', reason: 'unsupported_abi' }],
};
const variants: Detail = { ...release, has_apk: true, apk: options };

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
      case 'get_startup_snapshot': return { capabilities: browseAndroid, generation: ++revision, apps: [local] };
      case 'refresh_catalog': return;
      case 'device_info': return null;
      case 'browse_home': return { featured: [local, other], fallback: false, recent: [] };
      case 'browse_apps': return browse();
      case 'browse_categories': return { groups: [], total: 0, matched: 0, platform_counts: {} };
      case 'search_history': return [];
      case 'app_platforms': return [];
      case 'favorite_apps': return favorites();
      case 'apk_installs': return { enabled: false, revision: 0, installs: [], installed: [] };
      case 'apk_downloads': return { revision: 0, tasks: [] };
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

it('shares one secondary history entry when opening Me and Settings from search', async () => {
  render(<App />);
  await screen.findByText('精选');
  tap('发现');
  await main().findByText('LocalSend');
  tap('搜索应用');
  change('local');
  tap('我的');
  await waitFor(() => expect(button('我的').getAttribute('aria-current')).toBe('page'));
  tap('设置');
  await back();
  expect(button('我的').getAttribute('aria-current')).toBe('page');
  await back();
  expect(button('首页').getAttribute('aria-current')).toBe('page');
  tap('发现');
  expect(screen.queryByRole('searchbox')).toBeNull();
  await main().findByText('LocalSend');
});

it('restores the loaded list prefix before scrolling back from a keyword search', async () => {
  const full = listing([local, other]);
  browse.mockResolvedValueOnce(listing([local], 2))
    .mockResolvedValueOnce(full).mockResolvedValueOnce(page).mockResolvedValueOnce(full);
  render(<App />);
  await screen.findByText('精选');
  tap('发现');
  fireEvent.click(await main().findByText('加载更多'));
  await main().findByText('Other');
  const list = screen.getByRole('main');
  list.scrollTop = 1450;
  tap('搜索应用');
  change('local');
  await main().findByText('LocalSend');
  list.scrollTop = 0;
  await back();
  await main().findByText('Other');
  expect(call.mock.calls.filter(([cmd]) => cmd === 'browse_apps').at(-1)?.[1]).toMatchObject({ filter: { page: 2, query: '' } });
  expect(list.scrollTop).toBe(1450);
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
  await waitFor(() => expect(call).toHaveBeenCalledWith(...asked('', 'network', ['android'], 1)));
  const stale = deferred<BrowsePage>();
  browse.mockReturnValueOnce(stale.promise)
    .mockResolvedValueOnce(listing([local], 2))
    .mockResolvedValueOnce(listing([other, local]));
  tap('搜索应用');
  change('slow');
  await waitFor(() => expect(browse).toHaveBeenCalledTimes(3));
  change('send');
  await main().findByText('加载更多');
  expect(screen.getByRole('heading', { name: '发现 2' })).toBeTruthy();
  tap('加载更多');
  await main().findByText('Other');
  expect(main().getAllByRole('button', { name: /详情$/ }).map(row => row.getAttribute('aria-label')))
    .toEqual(['查看 Other 详情', '查看 LocalSend 详情']);
  expect(call).toHaveBeenCalledWith(...asked('send', 'network', ['android'], 2));
  await act(async () => stale.finish(listing([])));
  screen.getByRole('main').scrollTop = 215;
  button('查看 LocalSend 详情').focus();
  tap('查看 LocalSend 详情');
  await screen.findByText('改进文件传输');
  await back();
  expect(document.activeElement).toBe(button('查看 LocalSend 详情'));
  expect(screen.getByRole('main').scrollTop).toBe(215);
  expect(screen.getByDisplayValue('send')).toBeTruthy();
  expect(button(/分类，当前为 网络应用/)).toBeTruthy();
  expect(main().getByText('Other')).toBeTruthy();
  expect(browse).toHaveBeenCalledTimes(5);

  // Rebuild the document on the detail route, then return before the saved prefix arrives.
  browse.mockResolvedValueOnce(listing([local], 2))
    .mockResolvedValueOnce(listing([local, other]));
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
  expect(button(/分类，当前为 网络应用/)).toBeTruthy();
  expect(button(/平台，当前为 全部平台/)).toBeTruthy();
  await waitFor(() => expect(call).toHaveBeenCalledWith(...asked('send', 'network', ['windows', 'macos', 'linux', 'ios', 'android', 'other'], 2)));
  await act(async () => pending.finish(listing([local, other])));
  await main().findByText('Other');
  expect(screen.getByRole('main').scrollTop).toBe(378);
  expect(browse).toHaveBeenCalledTimes(8);

  restored.unmount();
  browse.mockResolvedValueOnce(listing([other, local]));
  render(<App />);
  await main().findByText('Other');
  expect(screen.getByDisplayValue('send')).toBeTruthy();
  expect(screen.getByRole('main').scrollTop).toBe(378);
  expect(browse).toHaveBeenCalledTimes(9);
});

it('keeps failure, no matches, empty selection and all platforms distinct', async () => {
  browse.mockRejectedValueOnce(Error('storage')).mockResolvedValueOnce(listing([]));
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
  expect(call).toHaveBeenCalledWith(...asked('', '', ['windows', 'macos', 'linux', 'ios', 'android', 'other'], 1));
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

async function openVariants(value = variants) {
  detail.mockResolvedValue(value);
  render(<App />);
  await screen.findByText('精选');
  tap('查看 LocalSend 详情');
  await main().findByRole('heading', { name: /APK 选择/ });
}

it('requires an explicit channel and only keeps it while the current receipt contains the same key', async () => {
  await openVariants();
  expect(main().getByText(/按文件名和渠道选择/)).toBeTruthy();
  expect(main().getByText(/arm64-v8a、armeabi-v7a/)).toBeTruthy();
  expect(main().getByText('example.app')).toBeTruthy();
  expect(main().queryByRole('button', { name: /\.apk/, pressed: true })).toBeNull();
  tap(/app-foss/);
  expect(button(/app-foss/).getAttribute('aria-pressed')).toBe('true');
  tap(/不可选文件/);
  expect(main().getByText('app-x86.apk')).toBeTruthy();
  expect(main().getByText(/x86 · 设备未报告支持此架构/)).toBeTruthy();
  expect(main().queryByRole('button', { name: /安装|app-x86/ })).toBeNull();
  expect(main().getByRole('button', { name: '下载并核验' })).toBeTruthy();
  expect(call.mock.calls.some(([name]) => name === 'start_apk_download')).toBe(false);
  expect(screen.queryByRole('link')).toBeNull();
  expect(detail).toHaveBeenCalledTimes(1);
  await act(async () => { window.dispatchEvent(new Event('orientationchange')); });
  expect(button(/app-foss/).getAttribute('aria-pressed')).toBe('true');
  const refresh = deferred<Detail>();
  detail.mockImplementation(async (_, mode) => mode === 'refresh' ? refresh.promise : variants);
  tap('刷新详情');
  expect(main().queryByRole('button', { name: /\.apk/ })).toBeNull();
  await act(async () => refresh.finish({ ...variants,
    apk: { ...options, candidates: [play, { ...foss, key: 'replaced' }] } }));
  expect(button(/app-foss/).getAttribute('aria-pressed')).toBe('false');
  await act(async () => { window.dispatchEvent(new Event('orientationchange')); });
  expect(button(/app-foss/).getAttribute('aria-pressed')).toBe('false');
});

it('shows only Core recommendations and distinguishes unknown ABI, missing package and no candidates', async () => {
  const fallback = { key: 'fallback', name: 'universal.apk', abi: 'universal' };
  const unknown = { key: 'unknown', name: 'app.apk', abi: null };
  await openVariants({ ...variants, apk: { ...options, candidates: [unknown, fallback],
    recommended: fallback.key, package_name: null, package_source: null, abis: [], system_version: null } });
  expect(main().getByText(/无法读取设备架构/)).toBeTruthy();
  expect(main().getByText(/缺少已确认的包名/)).toBeTruthy();
  expect(button(/未标明架构 · 待检查/).getAttribute('aria-pressed')).toBe('false');
  expect(button(/通用包 · 推荐/).getAttribute('aria-pressed')).toBe('true');
  detail.mockResolvedValue({ ...variants, apk: { ...options, candidates: [],
    excluded: [{ name: 'split.apk', abi: null, reason: 'split' }] } });
  tap('刷新详情');
  await main().findByText(/此版本没有可选的独立 APK.*拆分包/);
  expect(main().queryByRole('button', { name: /\.apk/ })).toBeNull();
  detail.mockResolvedValue({ ...variants, apk: { ...options, incomplete: true } });
  tap('刷新详情');
  await main().findByText(/无法核实此版本/);
  expect(main().queryByRole('button', { name: /\.apk/ })).toBeNull();
});

it('invalidates a selection immediately on catalog change even when the startup snapshot fails', async () => {
  await openVariants();
  tap(/app-play/);
  const replacement = deferred<Detail>();
  detail.mockReturnValueOnce(replacement.promise);
  call.mockRejectedValueOnce(Error('snapshot'));
  await act(async () => { window.dispatchEvent(new Event('yezi://catalog-changed')); });
  expect(main().queryByRole('button', { name: /\.apk/ })).toBeNull();
  await act(async () => replacement.finish({ ...uncached, release_repo: 'new/repo' }));
  await main().findByText('new/repo');
  expect(main().queryByRole('button', { name: /\.apk/ })).toBeNull();
  await act(async () => { window.dispatchEvent(new Event('orientationchange')); });
  expect(button(/app-play/).getAttribute('aria-pressed')).toBe('false');
});

it.each(['repo', 'version', 'asset', 'device', 'package', 'failure'])(
  'does not restore an old choice after a delayed refresh and a %s change', async change => {
    await openVariants();
    tap(/app-play/);
    const late = deferred<Detail>();
    detail.mockImplementation(async (_, mode) => mode === 'refresh' ? late.promise : variants);
    tap('刷新详情');
    await waitFor(() => expect(detail).toHaveBeenCalledWith(local.id, 'refresh'));
    const updated = {
      ...variants, release_repo: change === 'repo' ? 'new/repo' : variants.release_repo,
      version: change === 'version' ? 'v2' : variants.version,
      apk: { ...options, revision: 'new-target', package_name: change === 'package' ? null : options.package_name,
        abis: change === 'device' ? ['arm64-v8a'] : options.abis,
        candidates: [{ ...play, key: 'new-target' }] },
    };
    detail.mockResolvedValue(change === 'failure' ? variants : updated);
    await act(async () => { window.dispatchEvent(new Event('orientationchange')); });
    await act(async () => late.finish(change === 'failure' ? { ...variants, status: 'unavailable' } : variants));
    expect(main().getByText(/发布信息请求失败/)).toBeTruthy();
    expect(main().queryByRole('button', { name: /\.apk/ })).toBeNull();
    detail.mockResolvedValue(variants);
    await act(async () => { window.dispatchEvent(new Event('orientationchange')); });
    expect(button(/app-play/).getAttribute('aria-pressed')).toBe('false');
  },
);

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
  expect(main().getByText('发布信息请求失败：读取超时。显示本地概要')).toBeTruthy();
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

it.each(['changed', 'unavailable'])('keeps a pending refresh receipt when going offline: %s', async outcome => {
  await openVariants();
  tap(/app-play/);
  const pending = deferred<Detail>();
  detail.mockImplementation(async (_, mode) => mode === 'refresh' ? pending.promise : variants);
  tap('刷新详情');
  await waitFor(() => expect(detail).toHaveBeenCalledWith(local.id, 'refresh'));
  await act(async () => { window.dispatchEvent(new Event('offline')); });
  expect(main().queryByRole('button', { name: /app-play/ })).toBeNull();
  await act(async () => pending.finish(outcome === 'changed'
    ? { ...variants, apk: { ...options, candidates: [{ ...play, key: 'new-id' }] } }
    : { ...variants, status: 'unavailable', is_stale: true }));
  expect(detail.mock.calls.filter(([, mode]) => mode !== 'cached')).toEqual([[local.id, 'refresh']]);
  if (outcome === 'changed') expect(button(/app-play/).getAttribute('aria-pressed')).toBe('false');
  else expect(main().queryByRole('button', { name: /app-play/ })).toBeNull();
});

it('does not accept a delayed recommendation across different empty inventories', async () => {
  const empty = { ...variants, apk: { ...options, revision: 'one', candidates: [] } };
  await openVariants(empty);
  const pending = deferred<Detail>();
  detail.mockImplementation(async (_, mode) => mode === 'refresh' ? pending.promise : empty);
  tap('刷新详情');
  await waitFor(() => expect(detail).toHaveBeenCalledWith(local.id, 'refresh'));
  detail.mockResolvedValue({ ...empty, apk: { ...empty.apk, revision: 'two', abis: [] } });
  await act(async () => { window.dispatchEvent(new Event('orientationchange')); });
  await act(async () => pending.finish({ ...variants, apk: { ...options, recommended: play.key } }));
  expect(main().queryByRole('button', { name: /app-play/ })).toBeNull();
});

it.each(['confirmed', 'replaced'])('rechecks an expired favorite after rotation during refresh: %s', async result => {
  favorites.mockResolvedValue([local]);
  const expired: Detail = { ...variants, is_stale: true, status: 'unavailable',
    apk: { ...options, candidates: [], revision: null, incomplete: true } };
  const pending = deferred<Detail>();
  detail.mockImplementation(async (_, mode) => mode === 'refresh' ? pending.promise : expired);
  render(<App />);
  tap('我的');
  await main().findByText('LocalSend');
  tap('查看 LocalSend 详情');
  await main().findByText(/缓存已过期/);
  tap('刷新详情');
  await waitFor(() => expect(detail).toHaveBeenCalledWith(local.id, 'refresh'));
  await act(async () => { window.dispatchEvent(new Event('orientationchange')); });
  detail.mockResolvedValue(result === 'confirmed' ? variants : { ...uncached, release_repo: 'org/moved' });
  await act(async () => pending.finish(variants));
  expect(detail.mock.calls.filter(([, mode]) => mode !== 'cached')).toEqual([[local.id, 'refresh']]);
  if (result === 'confirmed') {
    expect(button(/app-play/).getAttribute('aria-pressed')).toBe('false');
    expect(main().queryByText(/发布信息请求失败/)).toBeNull();
  } else {
    expect(main().getByText('org/moved')).toBeTruthy();
    expect(main().queryByRole('button', { name: /app-play/ })).toBeNull();
  }
});
