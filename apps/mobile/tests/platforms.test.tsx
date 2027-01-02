// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { App } from '../src/App';
import { CMD, type Capabilities, type CatalogRow } from '../src/commands';
import type { LocalFilter } from '../src/discover';
import { installAndroid, browseAndroid, ios } from './platforms';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const fixture = (name: string, ...platforms: string[]) => ({
  id: 'fixture/' + name.toLowerCase(), name: 'Fixture ' + name, description: '', source: 'remote', platforms,
});
const droid = fixture('Droid', 'android');
const fruit = fixture('Fruit', 'ios');
const both = fixture('Both', 'android', 'ios');
const items = (platforms: string[]) => [droid, fruit, both].filter(row => row.platforms.some(p => platforms.includes(p)));
const api = vi.mocked(invoke);
const calls = (command: string) => api.mock.calls.filter(([name]) => name === command);
const tap = (name: string | RegExp) => fireEvent.click(screen.getByRole('button', { name }));
const tick = (type: string) => act(async () => { window.dispatchEvent(new Event(type)); });
const main = () => within(screen.getByRole('main'));

async function back() {
  await act(async () => {
    const pop = new Promise(resolve => window.addEventListener('popstate', resolve, { once: true }));
    history.back();
    await pop;
  });
}

function startup(capabilities: Capabilities) {
  return { capabilities, generation: 1, apps: items([capabilities.platform]) };
}

function shell(capabilities: Capabilities) {
  const snapshot = startup(capabilities);
  let saved: CatalogRow[] = [];
  api.mockImplementation(async (command, args) => {
    switch (command) {
      case CMD.startup: return snapshot;
      case CMD.home: return { featured: snapshot.apps, recent: [], fallback: false };
      case CMD.browse: {
        const rows = items((args as { filter: LocalFilter }).filter.platforms);
        return { items: rows, total: rows.length, has_more: false, matched: 3, platform_counts: { android: 2, ios: 2 } };
      }
      case CMD.categories: return { groups: [], total: 0, matched: 3, platform_counts: {} };
      case CMD.searchHistory: return [];
      case CMD.detail: {
        const { appId } = args as { appId: string };
        return { app_id: appId, status: 'available', cached_at: 1, version: 'v1', changelog: 'Notes ' + appId,
          release_repo: appId, has_apk: false };
      }
      case CMD.favorites: return saved;
      case CMD.account: return { status: 'anonymous', generation: 1, attempt: 0, flow: 'idle' };
      case CMD.toggle: saved = [both]; return true;
      case CMD.device: throw Error('device unavailable');
      case CMD.downloads: return { revision: 1, tasks: [] };
      case CMD.installs: return { enabled: true, revision: 1, installs: [], installed: [] };
      default: throw Error(command);
    }
  });
}

function assertNoBridge() {
  const common: string[] = [CMD.startup, CMD.home, CMD.browse, CMD.detail, CMD.favorites, CMD.toggle, CMD.icon, CMD.account,
    CMD.categories, CMD.searchHistory, CMD.searchOnline, CMD.trendBoard, CMD.trendCards, CMD.platforms,
    CMD.confirmedIcons, CMD.iconSource, CMD.similar, CMD.recentViews, CMD.readme, CMD.prepareReadme, CMD.readmeImage];
  for (const [, args] of calls(CMD.account)) expect(args).toEqual({ request: { action: 'read' } });
  expect(api.mock.calls.filter(([name]) => !common.includes(name))).toEqual([]);
}

beforeEach(() => {
  history.replaceState({ tab: 'home' }, '');
  vi.resetAllMocks();
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it.each([installAndroid, browseAndroid, ios])(
  'uses the same offline catalog and attaches only available listeners for $platform $install', async capabilities => {
    shell(capabilities);
    const view = render(<App />);
    await screen.findByText('精选');
    const home = items([capabilities.platform]);
    for (const app of home) expect(main().getByText(app.name)).toBeTruthy();
    expect(calls(CMD.device)).toHaveLength(Number(capabilities.device));
    expect(calls(CMD.installPermission)).toHaveLength(0);
    await tick('yezi://downloads-changed');
    expect(calls(CMD.downloads)).toHaveLength(capabilities.apk_download ? 2 : 0);
    expect(calls(CMD.installs)).toHaveLength(capabilities.query ? 2 : 0);
    tap('发现');
    await main().findByText(both.name);
    expect(main().getAllByRole('listitem')).toHaveLength(2);
    expect(calls(CMD.browse)[0][1]).toEqual({ filter: {
      category: '', query: '', page: 1, platforms: [capabilities.platform], sort: 'default', ascending: false, found: [],
    } });
    tap('查看 Fixture Both 详情');
    await main().findByText('Notes fixture/both');
    expect(!!main().queryByText('此版本未找到 APK')).toBe(capabilities.apk_download);
    if (capabilities === ios) expect(main().queryByText(/设备|APK|安装/)).toBeNull();
    tap('收藏');
    await main().findByText('取消收藏');
    view.unmount();
    history.replaceState({ tab: 'mine' }, '');
    render(<App />);
    await main().findByText(both.name);
    expect(!!main().queryByText('下载任务')).toBe(capabilities.apk_download);
    expect(!!main().queryByRole('heading', { name: /我的应用/ })).toBe(capabilities.query);
    tap('查看 Fixture Both 详情');
    await main().findByText('Notes fixture/both');
    expect(calls(CMD.detail).map(([, args]) => args)).toEqual(Array(2).fill({ appId: both.id, mode: 'cached' }));
    if (capabilities === ios) assertNoBridge();
    if (capabilities === browseAndroid) expect(calls(CMD.installs)).toHaveLength(0);
  });

it('keeps an explicit Android or empty selection on iOS and restores the runtime on reset', async () => {
  shell(ios);
  const view = render(<App />);
  tap('发现');
  await main().findByText(fruit.name);
  expect(main().queryByText(droid.name)).toBeNull();
  expect(screen.queryByRole('searchbox')).toBeNull();
  tap('搜索应用');
  expect(document.activeElement).toBe(screen.getByRole('searchbox'));
  tap(/平台，当前为 iOS/);
  fireEvent.click(screen.getByRole('checkbox', { name: 'iOS' }));
  fireEvent.click(screen.getByRole('checkbox', { name: 'Android' }));
  await back();
  await main().findByText(droid.name);
  tap('查看 Fixture Droid 详情');
  await main().findByText('Notes fixture/droid');
  await back();
  expect(main().getByText(droid.name)).toBeTruthy();
  tap(/平台，当前为 Android/);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Android' }));
  await back();
  await back();
  expect(screen.queryByRole('searchbox')).toBeNull();
  expect(main().getByText(/未选择平台，请/)).toBeTruthy();
  await tick('pagehide');
  view.unmount();
  render(<App />);
  await main().findByText(/未选择平台，请/);
  tap('我的');
  tap('发现');
  expect(main().getByText(/未选择平台，请/)).toBeTruthy();
  tap('清除条件');
  await main().findByText(fruit.name);
  expect(main().queryByText(droid.name)).toBeNull();
  expect(calls(CMD.browse).at(-1)?.[1]).toMatchObject({ filter: { platforms: ['ios'] } });
  assertNoBridge();
});

it.each([
  { device: true }, { downloads: true }, { overlay: 'manage', management: { appId: both.id } },
  { overlay: 'install', install: { attemptId: 'old' } },
])('explains a restored restricted route without running its Android action %j', async route => {
  shell(ios);
  history.pushState({ tab: 'mine', ...route }, '');
  render(<App />);
  await screen.findByText(/当前版本不支持此操作/);
  await tick('yezi://downloads-changed');
  await tick('orientationchange');
  assertNoBridge();
});

it('ignores Android detail evidence that arrives after leaving an iOS project', async () => {
  shell(ios);
  render(<App />);
  await screen.findByText('精选');
  let finish!: (value: unknown) => void;
  api.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  tap('查看 Fixture Both 详情');
  await waitFor(() => expect(calls(CMD.detail)).toHaveLength(1));
  await back();
  tap('查看 Fixture Fruit 详情');
  await main().findByText('Notes fixture/fruit');
  await act(async () => finish({
    app_id: both.id, version: 'late', status: 'available', has_apk: true,
    apk: { revision: 'stale', abis: ['x86_64'], candidates: [], excluded: [] },
  }));
  expect(main().queryByText(/late|设备|APK/)).toBeNull();
  assertNoBridge();
});

it('discards late capabilities and permits retry after an install probe fails', async () => {
  shell(browseAndroid);
  let finish!: (value: unknown) => void;
  api.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
    .mockResolvedValueOnce(startup({ ...browseAndroid, install: 'failed' }));
  render(<App />);
  tap('我的');
  await tick('orientationchange');
  await main().findByText(/无法确认安装支持/);
  await act(async () => finish(startup(installAndroid)));
  expect(calls(CMD.installs)).toHaveLength(0);
  tap('重试');
  await waitFor(() => expect(main().queryByText(/无法确认安装支持/)).toBeNull());
  expect(main().getByText('下载任务')).toBeTruthy();
  expect(calls(CMD.installs)).toHaveLength(0);
});
