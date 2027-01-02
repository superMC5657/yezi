// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { App } from '../src/App';
import { CMD, type CatalogRow } from '../src/commands';
import type { BrowsePage, CardReply, FoundPlatforms, LocalFilter, OnlineMode, OnlinePage, TrendBoard, TrendRow } from '../src/discover';
import { browseAndroid, installAndroid, ios } from './platforms';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const ALL = ['windows', 'macos', 'linux', 'ios', 'android', 'other'];
const row = (id: string, extra: Partial<CatalogRow> = {}): CatalogRow => ({
  id, name: id.split('/')[1], description: '简介', source: 'remote', cataloged: true, category: 'dev',
  platforms: ['android'], platform_state: 'known', stars: 10, forge: 'github', ...extra,
});
const web = (id: string, extra: Partial<CatalogRow> = {}) => row(id, { source: 'unknown', cataloged: false, category: 'external', ...extra });
const unknown: Partial<CatalogRow> = { platforms: [], platform_state: 'unknown' };
const listing = (items: CatalogRow[], extra: Partial<BrowsePage> = {}): BrowsePage => ({
  items, total: items.length, has_more: false, matched: items.length, platform_counts: {}, unconfirmed: 0, ...extra,
});
const found = (items: CatalogRow[], extra: Partial<OnlinePage> = {}): OnlinePage => ({
  items, page: 1, has_more: false, duplicates: 0, stale: false, revalidate: false, cached_at: 1_790_000_000, error: null, ...extra,
});
const ranked = (app: CatalogRow, extra: Partial<TrendRow> = {}): TrendRow => ({ ...app, needs_card: false, card_expired: false, ...extra });
const PERIOD = { daily: 'today', weekly: 'week', monthly: 'month', new: 'week', rising: 'today', healthy: 'today' } as const;
const board = (name: TrendBoard['board'], items: TrendRow[], extra: Partial<TrendBoard> = {}): TrendBoard => ({
  board: name, growth_period: PERIOD[name], status: 'ok', error_kind: null, stale: false, cached_at: 1_790_000_000, items, ...extra,
});

type Browse = LocalFilter & { page: number; found: FoundPlatforms[] };
interface Backend {
  browse: (filter: Browse) => BrowsePage | Promise<BrowsePage>;
  online: (args: { query: string; page: number; mode: OnlineMode }) => OnlinePage | Promise<OnlinePage>;
  board: (args: { board: TrendBoard['board'] | null; language: string | null; force: boolean }) => TrendBoard | Promise<TrendBoard>;
  cards: (args: { board: string; appIds: string[]; force: boolean }) => CardReply[] | Promise<CardReply[]>;
  platforms: (args: { appIds: string[]; force: boolean }) => unknown;
  history: (change: { record?: string; remove?: string } | 'clear' | null) => string[] | Promise<string[]>;
}
let backend: Backend;
let history_: string[];
let favorites: CatalogRow[];
/** What the core reports about the account. Every sign-in or sign-out raises the generation. */
let account: { status: string; generation: number; attempt: number; flow: string; user?: object };
let capabilities = browseAndroid;
const api = vi.mocked(invoke);
const calls = (command: string) => api.mock.calls.filter(([name]) => name === command).map(([, args]) => args);
const button = (name: string | RegExp) => screen.getByRole('button', { name });
const tap = (name: string | RegExp) => fireEvent.click(button(name));
const view = (name: string) => fireEvent.click(screen.getByRole('tab', { name }));
const type = (value: string) => fireEvent.change(screen.getByRole('searchbox'), { target: { value } });
const main = () => within(screen.getByRole('main'));
const names = () => main().queryAllByRole('button', { name: /详情$/ }).map(item => item.getAttribute('aria-label')!.slice(3, -3));
const line = (name: string) => button(`查看 ${name} 详情`).textContent;

function deferred<T>() {
  let finish!: (value: T) => void;
  let fail!: (reason: unknown) => void;
  const promise = new Promise<T>((resolve, reject) => { finish = resolve; fail = reject; });
  return { promise, finish, fail };
}

const connect = (online: boolean) => act(async () => {
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(online);
  window.dispatchEvent(new Event(online ? 'online' : 'offline'));
});
const signal = (name: string) => act(async () => { window.dispatchEvent(new Event(name)); });
const signedIn = (generation: number) => ({
  status: 'signed_in', generation, attempt: 0, flow: 'idle',
  user: { login: 'me', avatar_url: '', has_list_scope: true, has_org_scope: true, is_expired: false },
});
/** Another account signs in, which the native side announces. */
async function switchAccount() {
  account = signedIn(account.generation + 1);
  await signal('yezi://account-changed');
}
const badges = () => within(screen.getByRole('dialog')).queryAllByRole('checkbox').map(item => item.textContent);
/** What a screen reader says after the name of a row. */
const described = (name: string) => button(`查看 ${name} 详情`).getAttribute('aria-describedby')!.split(' ')
  .map(id => document.getElementById(id)!.textContent).join(' ');

async function search(query: string) {
  tap('搜索应用');
  type(query);
  await waitFor(() => expect(calls(CMD.browse).at(-1)).toMatchObject({ filter: { query } }));
  await waitFor(() => expect(main().queryByText('正在查询…')).toBeNull());
  tap('在线搜索');
}

async function back() {
  await act(async () => {
    const popped = new Promise(resolve => window.addEventListener('popstate', resolve, { once: true }));
    window.history.back();
    await popped;
  });
}

async function pick(chip: RegExp, option: string | RegExp) {
  tap(chip);
  fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: option }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
}

async function choose(...platforms: string[]) {
  tap(/平台，当前为/);
  for (const name of platforms) fireEvent.click(screen.getByRole('checkbox', { name }));
  await back();
}

async function start() {
  const result = render(<App />);
  await screen.findByText('精选');
  tap('发现');
  await waitFor(() => expect(calls(CMD.browse)).toHaveLength(1));
  return result;
}

beforeEach(() => {
  window.history.replaceState(null, '');
  vi.resetAllMocks();
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
  capabilities = browseAndroid;
  history_ = [];
  favorites = [];
  account = { status: 'anonymous', generation: 1, attempt: 0, flow: 'idle' };
  backend = {
    browse: () => listing([row('org/local')]),
    online: () => found([]),
    board: ({ board: name }) => board(name ?? 'weekly', []),
    cards: ({ appIds }) => appIds.map(() => ({ error: 'unavailable' })),
    platforms: () => [],
    history: change => {
      if (change === 'clear') history_ = [];
      else if (change?.record) history_ = [change.record, ...history_.filter(item => item !== change.record)];
      else if (change?.remove) history_ = history_.filter(item => item !== change.remove);
      return history_;
    },
  };
  api.mockImplementation(async (name, raw) => {
    const args = raw as never;
    switch (name) {
      case CMD.startup: return { capabilities, generation: 1, apps: [row('org/local')] };
      case CMD.home: return { featured: [row('org/local')], recent: [], fallback: false };
      case CMD.refresh: return null;
      case CMD.device: return null;
      case CMD.icon: return null;
      case CMD.favorites: return favorites;
      case CMD.toggle: return true;
      case CMD.account:
        // Signing out in the app is a plain command. Nothing announces it with an event.
        if ((args as { request: { action: string } }).request.action === 'logout') {
          account = { status: 'anonymous', generation: account.generation + 1, attempt: 0, flow: 'idle' };
        }
        return account;
      case CMD.downloads: return { revision: 1, tasks: [] };
      case CMD.installs: return { enabled: true, revision: 1, installs: [], installed: [] };
      case CMD.detail: return { app_id: (args as { appId: string }).appId, status: 'available', cached_at: 1, version: 'v1',
        changelog: '说明', release_repo: 'x/y', has_apk: false, description: '' };
      case CMD.browse: return backend.browse((args as { filter: Browse }).filter);
      case CMD.categories: return {
        groups: [{ id: 'dev', count: 7, top: [row('a/Alpha'), row('a/Beta')] }], total: 9, matched: 12, platform_counts: {},
      };
      case CMD.searchHistory: return backend.history((args as { change: never }).change);
      case CMD.searchOnline: return backend.online(args);
      case CMD.trendBoard: return backend.board(args);
      case CMD.trendCards: return backend.cards(args);
      case CMD.platforms: return backend.platforms(args);
      default: throw Error(name);
    }
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

it('shows category totals, platform counts and the chosen sort without dropping the other filters', async () => {
  backend.browse = filter => listing([row('org/local')], {
    matched: 12, platform_counts: { android: filter.category ? 4 : 9, windows: 5 },
  });
  await start();
  tap(/分类，当前为 全部分类/);
  const dialog = within(screen.getByRole('dialog'));
  await dialog.findByText('Alpha、Beta');
  expect(dialog.getByRole('button', { name: /开发工具/ }).querySelector('.count-badge')!.textContent).toBe('7');
  expect(dialog.getByRole('button', { name: /全部分类/ }).querySelector('.count-badge')!.textContent).toBe('9');
  fireEvent.click(dialog.getByRole('button', { name: /开发工具/ }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  await pick(/排序，当前为 目录顺序/, '星标从少到多');
  await waitFor(() => expect(calls(CMD.browse).at(-1)).toEqual({ filter: {
    query: '', category: 'dev', platforms: ['android'], sort: 'stars', ascending: true, page: 1, found: [],
  } }));
  tap(/平台，当前为 Android/);
  await waitFor(() => expect(screen.getByRole('checkbox', { name: 'Android' }).textContent).toBe('Android 4'));
  expect(screen.getByRole('checkbox', { name: 'iOS' }).textContent).toBe('iOS 0');
  tap('清空选择');
  await back();
  expect(main().getByText(/未选择平台，请/)).toBeTruthy();
  expect(button(/分类，当前为 开发工具/)).toBeTruthy();
  tap('清除条件');
  expect(button(/排序，当前为 目录顺序/)).toBeTruthy();
  expect(button(/平台，当前为 Android/)).toBeTruthy();
  expect(screen.queryByRole('button', { name: '清除条件' })).toBeNull();
});

it('keeps each view\'s filters, sort, loaded pages and scroll position while switching', async () => {
  const yesterday = new Date(Date.now() - 86_400_000).toISOString().slice(0, 10);
  backend.browse = filter => filter.window
    ? listing([row('new/' + filter.window, { added_at: '2026-12-30', released_at: yesterday })])
    : listing(Array.from({ length: filter.page * 2 }, (_, i) => row('org/app' + i)), { total: 9, has_more: true });
  backend.board = ({ board: name }) => board(name ?? 'daily', [ranked(row('t/one')), ranked(row('t/two'))]);
  await start();
  const list = screen.getByRole('main');
  await main().findByText('app1');
  tap('加载更多');
  await main().findByText('app3');
  list.scrollTop = 640;
  view('最新');
  await main().findByText('days30');
  expect(list.scrollTop).toBe(0);
  expect(line('days30')).not.toMatch(/2026|更新/);
  await pick(/时间，当前为 30 天/, /最近更新/);
  await main().findByText('released');
  expect(line('released')).toContain('1 天前更新');
  await pick(/排序，当前为 日期从新到旧/, '日期从旧到新');
  await waitFor(() => expect(calls(CMD.browse).at(-1)).toMatchObject({ filter: { window: 'released', sort: 'date', ascending: true } }));
  view('趋势');
  await main().findByText('one');
  expect(button(/榜单，当前为 日趋势/)).toBeTruthy();
  list.scrollTop = 90;
  tap('查看 two 详情');
  await main().findByText('说明');
  await back();
  expect(names()).toEqual(['one', 'two']);
  expect(screen.getByRole('main').scrollTop).toBe(90);
  view('最新');
  await main().findByText('released');
  expect(button(/排序，当前为 日期从旧到新/)).toBeTruthy();
  view('分类');
  await main().findByText('app3');
  expect(list.scrollTop).toBe(640);
  expect(calls(CMD.browse).at(-1)).toMatchObject({ filter: { page: 2, sort: 'default' } });
  // Coming back from the detail page asks the core whether the board is still fresh.
  expect(calls(CMD.trendBoard)).toEqual([
    { board: null, language: null, force: false }, { board: 'daily', language: null, force: false },
  ]);
});

it('explains an empty period and never mixes a late period into the next one', async () => {
  const slow = deferred<BrowsePage>();
  backend.browse = filter => filter.window === 'days30' ? slow.promise
    : filter.window ? listing([]) : listing([row('org/local')]);
  await start();
  view('最新');
  await waitFor(() => expect(calls(CMD.browse).at(-1)).toMatchObject({ filter: { window: 'days30' } }));
  await pick(/时间，当前为/, /^7 天/);
  await main().findByText('当前时间范围内暂无新应用');
  await act(async () => slow.finish(listing([row('late/entry')])));
  expect(main().queryByText('entry')).toBeNull();
  await pick(/时间，当前为/, /最近更新/);
  await main().findByText('近 7 天暂无应用更新');
  await pick(/时间，当前为/, /^7 天/);
  await main().findByText('当前时间范围内暂无新应用');
  expect(button('查看 30 天')).toBeTruthy();
  tap('查看 90 天');
  await main().findByText('暂无新应用，可前往「分类」探索更多应用');
  fireEvent.click(await main().findByRole('button', { name: '浏览分类' }));
  await main().findByText('local');
});

it('offers every platform only when the platform filter emptied the list', async () => {
  backend.browse = filter => filter.platforms.length === 6 ? listing([row('org/desk', { platforms: ['windows'] })])
    : listing([], { matched: filter.category ? 0 : 1 });
  await start();
  tap(/分类，当前为/);
  fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: /^影音/ }));
  await waitFor(() => expect(calls(CMD.browse).at(-1)).toMatchObject({ filter: { category: 'media' } }));
  await main().findByText(/没有匹配的应用/);
  expect(screen.queryByRole('button', { name: '显示全部平台' })).toBeNull();
  tap('清除条件');
  fireEvent.click(await main().findByRole('button', { name: '显示全部平台' }));
  await main().findByText('desk');
  expect(button(/平台，当前为 全部平台/)).toBeTruthy();
});

it('searches an uncataloged repository after resetting an empty platform choice and returns to the same place', async () => {
  // The cross-platform acceptance path from the step specification.
  backend.browse = filter => filter.query ? listing([]) : listing([row('org/local'), row('org/second')]);
  backend.online = () => found([web('far/gadget', { platforms: ['linux'] }), web('far/mystery', unknown)]);
  backend.board = ({ board: name }) => board(name ?? 'weekly', [ranked(row('t/rank'))]);
  backend.platforms = ({ appIds }) => appIds.map(id => ({ id, state: 'none', platforms: [] }));
  const page = await start();
  await main().findByText('second');
  await choose('Android');
  expect(main().getByText(/未选择平台，请/)).toBeTruthy();
  tap('清除条件');
  await main().findByText('second');
  screen.getByRole('main').scrollTop = 77;
  tap('搜索应用');
  type('gadget');
  await main().findByText('本地未找到匹配应用');
  tap('在线搜索');
  await main().findByText(/已加载的在线结果不在所选平台内/);
  tap(/平台，当前为/);
  tap('全部平台');
  await back();
  expect(names()).toEqual(['gadget', 'mystery']);
  expect(line('gadget')).toMatch(/GitHub · ★ 10 · Linux未收录$/);
  expect(line('mystery')).toContain('无安装包');
  expect(calls(CMD.searchOnline)).toHaveLength(1);
  tap('查看 gadget 详情');
  await main().findByText('说明');
  expect(main().getByText('未收录')).toBeTruthy();
  expect(main().getByText('GitHub')).toBeTruthy();
  expect(button('收藏')).toBeTruthy();
  await back();
  expect(names()).toEqual(['gadget', 'mystery']);

  // A rebuilt page reads the same online page from the shared cache and never searches again.
  await act(async () => { window.dispatchEvent(new Event('pagehide')); });
  page.unmount();
  render(<App />);
  await main().findByText('gadget');
  expect(screen.getByDisplayValue('gadget')).toBeTruthy();
  expect(calls(CMD.searchOnline)).toEqual([
    { query: 'gadget', page: 1, mode: 'cached' }, { query: 'gadget', page: 1, mode: 'stored' },
  ]);

  await back();
  expect(screen.queryByRole('searchbox')).toBeNull();
  view('趋势');
  await main().findByText('rank');
  view('最新');
  await main().findByText('second');
  view('分类');
  await main().findByText('second');
  expect(button(/平台，当前为 全部平台/)).toBeTruthy();
  expect(calls(CMD.browse).at(-1)).toMatchObject({ filter: { platforms: ALL, query: '' } });
});

it('restores the list under search when its filters did not change', async () => {
  await start();
  await main().findByText('local');
  screen.getByRole('main').scrollTop = 310;
  tap('搜索应用');
  type('x');
  screen.getByRole('main').scrollTop = 20;
  await back();
  await waitFor(() => expect(screen.getByRole('main').scrollTop).toBe(310));
});

it('explains why a commercial name matched and lists a repository once across online pages', async () => {
  backend.browse = filter => listing(filter.query ? [row('org/gimp', { alternative: 'Adobe Photoshop' })] : []);
  const pages: Record<number, OnlinePage | 'fail'> = {
    1: found([web('a/one'), web('a/two')], { has_more: true, duplicates: 1 }), 2: 'fail',
  };
  backend.online = async ({ page }) => {
    const reply = pages[page];
    if (reply === 'fail') throw 'network';
    return reply;
  };
  await start();
  tap('搜索应用');
  type(' photoshop ');
  await main().findByText('可替代 Adobe Photoshop');
  tap('在线搜索');
  await main().findByText('two');
  expect(main().getByRole('heading', { name: '在线结果 2' })).toBeTruthy();
  tap('加载更多在线结果');
  await main().findByText(/后续结果加载失败，已保留当前列表/);
  expect(names()).toEqual(['gimp', 'one', 'two']);
  pages[2] = found([web('a/two'), web('a/three')], { page: 2 });
  tap('重试');
  await main().findByText('three');
  expect(names()).toEqual(['gimp', 'one', 'two', 'three']);
  expect(calls(CMD.searchOnline).map(args => (args as { page: number }).page)).toEqual([1, 2, 2]);
  expect(screen.queryByRole('button', { name: '加载更多在线结果' })).toBeNull();
});

it('drops online replies of an earlier query and never applies an old page after a platform change', async () => {
  const first = deferred<OnlinePage>();
  const second = deferred<OnlinePage>();
  backend.browse = filter => filter.query ? listing([]) : listing([row('org/local')]);
  backend.online = ({ query, page }) => query === 'one' ? first.promise : page === 2 ? second.promise
    : found([web('b/fresh'), web('b/desk', { platforms: ['windows'] })], { has_more: true });
  await start();
  tap('搜索应用');
  type('one');
  await main().findByText('本地未找到匹配应用');
  tap('在线搜索');
  await main().findByText('正在搜索…');
  type('two');
  await waitFor(() => expect(main().queryByText('正在搜索…')).toBeNull());
  await main().findByRole('button', { name: '在线搜索' });
  tap('在线搜索');
  await main().findByText('fresh');
  await act(async () => first.finish(found([web('a/stale')])));
  expect(names()).toEqual(['fresh']);
  tap('加载更多在线结果');
  await choose('Android', 'Windows');
  expect(names()).toEqual(['desk']);
  await act(async () => second.finish(found([web('b/late'), web('b/desk2', { platforms: ['windows'] })], { page: 2 })));
  expect(names()).toEqual(['desk', 'desk2']);
  expect(calls(CMD.searchOnline)).toHaveLength(3);
});

it('fills, removes and clears history in order even when an earlier edit is slow', async () => {
  history_ = ['gimp', 'vlc'];
  await start();
  tap('搜索应用');
  await main().findByText('gimp');
  const slow = deferred<void>();
  const settle = backend.history;
  backend.history = async change => {
    if (change !== 'clear' && change?.remove) await slow.promise;
    return settle(change);
  };
  tap('删除记录：vlc');
  tap('清空全部');
  await act(async () => slow.finish());
  await waitFor(() => expect(main().queryByText('gimp')).toBeNull());
  expect(history_).toEqual([]);
  expect(calls(CMD.searchHistory).slice(1)).toEqual([{ change: { remove: 'vlc' } }, { change: 'clear' }]);

  type('kdenlive');
  fireEvent.submit(screen.getByRole('search'));
  tap('清空关键词');
  fireEvent.click(await main().findByText('kdenlive'));
  expect(screen.getByDisplayValue('kdenlive')).toBeTruthy();
  expect(calls(CMD.searchOnline)).toHaveLength(0);
});

it('labels cached online results offline and keeps them apart from a real failure', async () => {
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
  backend.online = () => found([web('a/saved', unknown)], { stale: true, error: 'network' });
  await start();
  tap('搜索应用');
  type('saved');
  await main().findByText('local');
  tap('在线搜索');
  await main().findByText('saved');
  expect(main().getByText(/显示 .+ 的缓存结果/)).toBeTruthy();
  expect(line('saved')).toContain('平台未确认');
  expect(calls(CMD.platforms)).toHaveLength(0);
  backend.online = async () => { throw 'rate-limited'; };
  type('other');
  await waitFor(() => expect(main().queryByText('saved')).toBeNull());
  fireEvent.click(await main().findByRole('button', { name: '在线搜索' }));
  await main().findByText(/GitHub 搜索次数已达上限/);
  expect(button('登录 GitHub')).toBeTruthy();
});

it('browses six boards, shows growth only when the source reports it and names every state', async () => {
  const replies: Partial<Record<TrendBoard['board'], TrendBoard>> = {
    weekly: board('weekly', [ranked(row('t/up'), { stars_gained: 1234 }), ranked(row('t/flat', { stars: 5600 }))]),
    daily: board('daily', [], { status: 'empty' }),
    monthly: board('monthly', [], { status: 'error', error_kind: 'rate-limited', cached_at: null }),
    new: board('new', [], { status: 'error', error_kind: 'timeout', cached_at: null }),
    rising: board('rising', [ranked(row('t/old'), { stars_gained: 7 })], { stale: true, error_kind: 'timeout' }),
    healthy: board('healthy', [ranked(row('t/ok'))]),
  };
  backend.board = ({ board: name }) => replies[name ?? 'weekly']!;
  await start();
  view('趋势');
  await main().findByText('up');
  expect(line('up')).toContain('本周 +1.2k · ★ 10');
  expect(line('flat')).toContain('★ 5.6k');
  expect(line('flat')).not.toMatch(/\+|本周/);
  expect(main().getByText(/榜单取自/)).toBeTruthy();
  await pick(/榜单，当前为 周趋势/, /日趋势/);
  await main().findByText('暂无上榜应用');
  await pick(/榜单，当前为 日趋势/, /月趋势/);
  await main().findByText(/已触发限流/);
  await pick(/榜单，当前为 月趋势/, /新秀/);
  await main().findByText(/请求超时/);
  await pick(/榜单，当前为 新秀/, /上升最快/);
  await main().findByText('old');
  expect(main().getByText(/请求超时，请稍后重试。显示 .+ 的榜单/)).toBeTruthy();
  expect(line('old')).toContain('今日 +7');
  expect(button('重试')).toBeTruthy();
  await pick(/榜单，当前为 上升最快/, /健康度/);
  await main().findByText('ok');
  await pick(/榜单，当前为 健康度/, /周趋势/);
  expect(names()).toEqual(['up', 'flat']);
  // A board picked again is shown at once and checked with the core.
  expect(calls(CMD.trendBoard)).toHaveLength(7);
});

it('keeps the list and a retry when a refresh fails, then replaces it once', async () => {
  let reply: () => TrendBoard | Promise<TrendBoard> = () => board('weekly', [ranked(row('t/kept'))]);
  backend.board = () => reply();
  await start();
  view('趋势');
  await main().findByText('kept');
  reply = async () => { throw 'timeout'; };
  tap('刷新榜单');
  await main().findByText(/请求超时/);
  expect(names()).toEqual(['kept']);
  reply = () => board('weekly', [ranked(row('t/next'))]);
  tap('重试');
  await main().findByText('next');
  expect(names()).toEqual(['next']);
  expect(calls(CMD.trendBoard).map(args => (args as { force: boolean }).force)).toEqual([false, true, true]);
});

it('loads a failed board again after reconnecting or returning to the view', async () => {
  backend.board = async () => { throw 'network'; };
  await start();
  await connect(false);
  view('趋势');
  await main().findByText('当前离线。');
  expect(calls(CMD.trendBoard)).toHaveLength(1);
  // The first attempt after reconnecting may still fail.
  await connect(true);
  await waitFor(() => expect(calls(CMD.trendBoard)).toHaveLength(2));
  view('最新');
  backend.board = ({ board: name }) => board(name ?? 'weekly', [ranked(web('t/wait', unknown), { needs_card: true })]);
  let found = false;
  backend.cards = ({ appIds }) => appIds.map(() => found ? { card: web('t/wait', unknown) } : { error: 'timeout' });
  backend.platforms = () => found ? [{ id: 't/wait', state: 'known', platforms: ['android'] }] : [];
  view('趋势');
  await main().findByText('wait');
  await main().findByText(/1 个仓库的信息加载失败/);
  expect(line('wait')).toContain('请求超时，仓库信息未加载');
  expect(calls(CMD.trendBoard)).toHaveLength(3);
  await connect(false);
  found = true;
  await connect(true);
  await waitFor(() => expect(line('wait')).toContain('Android'));
  expect(calls(CMD.trendBoard)).toHaveLength(4);
});

it('ignores boards and cards of a board that is no longer shown', async () => {
  const weekly = deferred<CardReply[]>();
  const slow = deferred<TrendBoard>();
  backend.board = ({ board: name }) => name === 'monthly' ? slow.promise
    : board(name ?? 'weekly', name === 'daily'
      ? [ranked(web('t/two', unknown), { needs_card: true }), ranked(web('t/one', unknown), { needs_card: true, stars_gained: 4 })]
      : [ranked(web('t/one', { ...unknown, name: 't/one' }), { needs_card: true, stars: 900 })]);
  backend.cards = ({ board: name, appIds }) => name === 'weekly' ? weekly.promise
    : appIds.map(id => id === 't/two' ? { error: 'unavailable' } : { card: web(id, { name: 'One', stars: 1 }) });
  await start();
  await choose('Windows');
  view('趋势');
  await waitFor(() => expect(calls(CMD.trendCards)).toHaveLength(1));
  await pick(/榜单，当前为 周趋势/, /月趋势/);
  await pick(/榜单，当前为 月趋势/, /日趋势/);
  await main().findByText('1 个仓库的信息加载失败');
  expect(names()).toEqual(['two', 'One']);
  expect(line('two')).toContain('读取失败，仓库信息未加载');
  await act(async () => {
    weekly.finish([{ card: web('t/one', { name: 'Renamed', stars: 7 }) }]);
    slow.finish(board('monthly', [ranked(row('t/monthly'))]));
  });
  expect(names()).toEqual(['two', 'Renamed']);
  expect(line('Renamed')).toContain('今日 +4 · ★ 10');
  await pick(/榜单，当前为 日趋势/, /周趋势/);
  expect(line('Renamed')).toContain('★ 900');
});

it('looks platforms up in one batch and keeps late answers on their own repository', async () => {
  const slow = deferred<unknown>();
  backend.board = ({ board: name }) => board(name ?? 'weekly', name === 'daily'
    ? [ranked(web('d/known', { platforms: ['android'] })), ranked(web('d/other', { platforms: ['macos'] }))]
    : [ranked(web('w/phone', unknown)), ranked(web('w/desk', unknown)), ranked(web('w/none', unknown)), ranked(web('w/lost', unknown))]);
  let answer: () => unknown = () => slow.promise;
  backend.platforms = () => answer();
  await start();
  view('趋势');
  await main().findByText('phone');
  expect(line('phone')).toContain('正在确认平台');
  await waitFor(() => expect(calls(CMD.platforms)).toEqual([{ appIds: ['w/phone', 'w/desk', 'w/none', 'w/lost'], force: false }]));
  await pick(/榜单，当前为/, /日趋势/);
  await main().findByText('known');
  await act(async () => slow.finish([
    { id: 'w/phone', state: 'known', platforms: ['android'] }, { id: 'w/desk', state: 'known', platforms: ['windows'] },
    { id: 'w/none', state: 'none', platforms: [] }, { id: 'w/lost', state: 'unknown', platforms: [] },
  ]));
  expect(names()).toEqual(['known']);
  tap(/平台，当前为/);
  expect(screen.getByRole('checkbox', { name: 'Android' }).textContent).toBe('Android 1');
  expect(screen.getByRole('checkbox', { name: 'Windows' }).textContent).toBe('Windows 0');
  await back();
  await pick(/榜单，当前为/, /周趋势/);
  expect(names()).toEqual(['phone', 'lost']);
  expect(line('lost')).toContain('平台未确认');
  answer = () => [{ id: 'w/lost', state: 'known', platforms: ['ios'] }];
  tap('重试');
  await waitFor(() => expect(names()).toEqual(['phone']));
  expect(calls(CMD.platforms).at(-1)).toEqual({ appIds: ['w/lost'], force: true });
});

it('passes the language on and filters a board by catalog category', async () => {
  backend.board = ({ board: name, language }) => board(name ?? 'weekly', language
    ? [ranked(row('t/rusty'))] : [ranked(row('t/tool')), ranked(row('t/song', { category: 'media' })), ranked(web('t/wild'))]);
  await start();
  view('趋势');
  await main().findByText('song');
  await pick(/分类，当前为/, /^未收录/);
  expect(names()).toEqual(['wild']);
  await pick(/分类，当前为/, /^影音/);
  expect(names()).toEqual(['song']);
  await pick(/语言，当前为/, 'Rust');
  await waitFor(() => expect(calls(CMD.trendBoard).at(-1)).toEqual({ board: 'weekly', language: 'Rust', force: false }));
  await main().findByText('当前筛选下没有上榜项目。');
  tap('清除条件');
  expect(names()).toEqual(['tool', 'song', 'wild']);
});

it.each([['android', installAndroid], ['browse only', browseAndroid], ['ios', ios]] as const)(
  'browses boards and online results without device facts on %s', async (_, runtime) => {
    capabilities = runtime;
    backend.browse = filter => filter.query ? listing([]) : listing([row('org/local')]);
    backend.online = () => found([web('far/desk', { platforms: ['windows'] })]);
    backend.board = ({ board: name }) => board(name ?? 'weekly', [ranked(web('t/all', { platforms: ['windows', 'ios', 'android'] }))]);
    await start();
    expect(button(new RegExp('平台，当前为 ' + (runtime === ios ? 'iOS' : 'Android')))).toBeTruthy();
    const before = calls(CMD.installs).length;
    view('趋势');
    await main().findByText('all');
    expect(line('all')).toContain('Windows、iOS、Android');
    tap('搜索应用');
    type('desk');
    await main().findByText('本地未找到匹配应用');
    tap('在线搜索');
    await choose('Windows');
    await main().findByText('desk');
    expect(calls(CMD.installs)).toHaveLength(before);
    expect(calls(CMD.installPermission)).toHaveLength(0);
    if (runtime === ios) {
      tap('查看 desk 详情');
      await main().findByText('说明');
      expect(main().queryByText(/APK|安装$/)).toBeNull();
      expect(before).toBe(0);
    }
  });

it('hides online rows when the account changes and restores only what the cache still returns', async () => {
  const late = deferred<OnlinePage>();
  backend.browse = filter => listing(filter.query ? [] : [row('org/local')]);
  backend.online = ({ mode, page }) => mode === 'stored' ? found([web('me/public')])
    : page === 2 ? late.promise : found([web('me/public'), web('me/secret')], { has_more: true });
  await start();
  await search('mine');
  await main().findByText('secret');
  tap('加载更多在线结果');
  await switchAccount();
  await waitFor(() => expect(names()).toEqual(['public']));
  await act(async () => late.finish(found([web('me/hidden')], { page: 2 })));
  expect(names()).toEqual(['public']);

  // Reading the same account again changes nothing.
  await signal('yezi://account-changed');
  expect(names()).toEqual(['public']);

  backend.online = async () => { throw 'unavailable'; };
  await switchAccount();
  await waitFor(() => expect(names()).toEqual([]));
  expect(button('在线搜索')).toBeTruthy();
  expect(main().queryByText(/暂不可用/)).toBeNull();
});

it('shows a cached page first, replaces it quietly and dates it when the second request fails', async () => {
  const fresh = deferred<OnlinePage>();
  backend.browse = filter => listing(filter.query ? [] : [row('org/local')]);
  backend.online = ({ mode }) => mode === 'revalidate' ? fresh.promise : found([web('a/old')], { revalidate: true });
  await start();
  await search('tool');
  await main().findByText('old');
  expect(main().queryByText('正在搜索…')).toBeNull();
  await act(async () => fresh.finish(found([web('a/new')])));
  expect(names()).toEqual(['new']);
  expect(calls(CMD.searchOnline).map(args => (args as { mode: string }).mode)).toEqual(['cached', 'revalidate']);

  backend.online = ({ mode }) => found([web('a/kept')], mode === 'revalidate'
    ? { stale: true, error: 'rate-limited' } : { revalidate: true });
  type('other');
  fireEvent.click(await main().findByRole('button', { name: '在线搜索' }));
  await main().findByText(/GitHub 搜索次数已达上限，请稍后再试。显示 .+ 的缓存结果/);
  expect(names()).toEqual(['kept']);
  expect(button('登录 GitHub')).toBeTruthy();
});

it('keeps the time and reason of an older first page while further pages load or fail', async () => {
  backend.browse = filter => listing(filter.query ? [] : [row('org/local')]);
  const old = { stale: true, cached_at: 1_780_000_000, error: 'rate-limited', has_more: true } as const;
  let second: () => OnlinePage = () => { throw 'network'; };
  backend.online = ({ page }) => page === 1 ? found([web('a/one')], old) : second();
  await start();
  await search('tool');
  const notice = (await main().findByText(/的缓存结果/)).textContent;
  tap('加载更多在线结果');
  await main().findByText(/后续结果加载失败，已保留当前列表。网络连接失败/);
  expect(main().getByText(/的缓存结果/).textContent).toBe(notice);
  second = () => found([web('a/two')], { page: 2 });
  tap('重试');
  await main().findByText('two');
  expect(main().getByText(/的缓存结果/).textContent).toBe(notice);
  // An explicit new search replaces everything.
  backend.online = () => found([web('a/now')]);
  tap('重试');
  await main().findByText('now');
  expect(main().queryByText(/的缓存结果/)).toBeNull();
  expect(calls(CMD.searchOnline).at(-1)).toEqual({ query: 'tool', page: 1, mode: 'force' });
});

it('keeps the category chosen in search apart from the list below', async () => {
  backend.browse = filter => listing(Array.from({ length: filter.page * 2 }, (_, i) => row('org/app' + i)), { total: 6, has_more: true });
  await start();
  await pick(/分类，当前为 全部分类/, /^开发工具/);
  await main().findByText('app1');
  tap('加载更多');
  await main().findByText('app3');
  screen.getByRole('main').scrollTop = 500;
  // The title bar stays on screen at any depth and takes the focus back.
  const title = within(document.querySelector<HTMLElement>('.brand-bar')!);
  fireEvent.click(title.getByRole('button', { name: '搜索应用' }));
  expect(button(/分类，当前为 开发工具/)).toBeTruthy();
  await pick(/分类，当前为 开发工具/, /^影音/);
  type('app');
  await waitFor(() => expect(calls(CMD.browse).at(-1)).toMatchObject({ filter: { query: 'app', category: 'media' } }));
  tap('清除条件');
  expect(button(/分类，当前为 全部分类/)).toBeTruthy();
  fireEvent.click(title.getByRole('button', { name: '退出搜索' }));
  await waitFor(() => expect(screen.queryByRole('searchbox')).toBeNull());
  await main().findByText('app3');
  expect(button(/分类，当前为 开发工具/)).toBeTruthy();
  expect(screen.getByRole('main').scrollTop).toBe(500);
  expect(document.activeElement).toBe(title.getByRole('button', { name: '搜索应用' }));
});

it('leaves numbers out until they are known and keeps them while only the platforms change', async () => {
  const slow = deferred<BrowsePage>();
  const reread = deferred<void>();
  backend.browse = async filter => {
    if (filter.platforms.length > 1) return slow.promise;
    if (!filter.found.length) return listing([row('org/local'), row('org/later', unknown)], {
      total: 5, matched: 9, platform_counts: { android: 4, windows: 3 }, unconfirmed: 2,
    });
    expect(filter.found).toEqual([{ id: 'org/later', platforms: ['windows'] }]);
    await reread.promise;
    return listing([row('org/local')], { total: 4, matched: 9, platform_counts: { android: 4, windows: 4 }, unconfirmed: 1 });
  };
  backend.platforms = () => [{ id: 'org/later', state: 'known', platforms: ['windows'] }];
  await start();
  // Another platform was found for one row. The core moves it, and the list stays on screen meanwhile.
  await waitFor(() => expect(calls(CMD.browse)).toHaveLength(2));
  expect(names()).toEqual(['local', 'later']);
  expect(main().queryByText('正在查询…')).toBeNull();
  await act(async () => reread.finish());
  await waitFor(() => expect(names()).toEqual(['local']));
  expect(main().getByRole('heading', { name: '发现 4' })).toBeTruthy();
  tap(/平台，当前为 Android/);
  expect(badges()).toEqual(['Windows 4', 'macOS 0', 'Linux 0', 'iOS 0', 'Android 4', '其他 0']);
  expect(within(screen.getByRole('dialog')).getByText(/另有 1 项平台未确认/)).toBeTruthy();
  fireEvent.click(screen.getByRole('checkbox', { name: 'Windows' }));
  await waitFor(() => expect(calls(CMD.browse)).toHaveLength(3));
  expect(badges()[0]).toBe('Windows 4');
  await back();
  // The category panel counts with the same facts.
  tap(/分类，当前为/);
  await waitFor(() => expect(calls(CMD.categories)).toEqual([
    { platforms: ['windows', 'android'], found: [{ id: 'org/later', platforms: ['windows'] }] },
  ]));
  await back();

  const never = new Promise<TrendBoard>(() => {});
  backend.board = () => never;
  view('趋势');
  tap(/平台，当前为/);
  expect(badges()).toEqual(['Windows', 'macOS', 'Linux', 'iOS', 'Android', '其他']);
  await back();
  tap(/分类，当前为/);
  expect(screen.getByRole('dialog').querySelector('.count-badge')).toBeNull();
});

it('counts the platforms of a board within the chosen category', async () => {
  backend.board = ({ board: name }) => board(name ?? 'weekly', [
    ranked(row('t/tool')), ranked(row('t/song', { category: 'media', platforms: ['android', 'windows'] })),
  ]);
  await start();
  view('趋势');
  await main().findByText('song');
  await pick(/分类，当前为/, /^影音/);
  tap(/平台，当前为/);
  expect(badges()).toEqual(['Windows 1', 'macOS 0', 'Linux 0', 'iOS 0', 'Android 1', '其他 0']);
});

it('separates local and online numbers and reads out that a repository is not in the catalog', async () => {
  backend.online = () => found([web('a/one'), web('a/two')]);
  await start();
  await search('tool');
  await main().findByText('two');
  expect(main().getByRole('heading', { name: '发现 1' })).toBeTruthy();
  expect(main().getByRole('heading', { name: '在线结果 2' })).toBeTruthy();
  expect(described('one')).toBe('a/one GitHub · ★ 10 · Android 未收录');
});

it('explains an online list emptied by duplicates and offers a new search', async () => {
  backend.browse = filter => listing(filter.query ? [] : [row('org/local')]);
  backend.online = () => found([], { duplicates: 2 });
  await start();
  await search('tool');
  await main().findByText('在线结果都已收录，部分可能被当前筛选隐藏。');
  backend.online = () => found([web('a/found')]);
  tap('重新搜索');
  await main().findByText('found');
  expect(calls(CMD.searchOnline).at(-1)).toEqual({ query: 'tool', page: 1, mode: 'force' });
});

it('moves an online row to the local results once a sync has cataloged it', async () => {
  let cataloged = false;
  backend.browse = filter => listing(!filter.query ? [row('org/local')] : cataloged ? [row('a/one')] : []);
  backend.online = ({ mode }) => mode === 'stored' && cataloged ? found([web('a/two')], { duplicates: 1 }) : found([web('a/one'), web('a/two')]);
  await start();
  await search('tool');
  await main().findByText('two');
  // A page the cache cannot rebuild keeps its rows.
  backend.online = () => found([web('a/two')]);
  await signal('yezi://catalog-changed');
  await waitFor(() => expect(calls(CMD.searchOnline)).toHaveLength(2));
  expect(names()).toEqual(['one', 'two']);
  cataloged = true;
  backend.online = () => found([web('a/two')], { duplicates: 1 });
  await signal('yezi://catalog-changed');
  await waitFor(() => expect(names()).toEqual(['one', 'two']));
  await waitFor(() => expect(main().getByRole('heading', { name: '在线结果 1' })).toBeTruthy());
  expect(calls(CMD.searchOnline).slice(1)).toEqual(Array(2).fill({ query: 'tool', page: 1, mode: 'stored' }));
});

it('asks for the board again after every return without hiding the list', async () => {
  const slow = deferred<TrendBoard>();
  let reply: () => TrendBoard | Promise<TrendBoard> = () => board('weekly', [ranked(row('t/first'))]);
  backend.board = () => reply();
  await start();
  view('趋势');
  await main().findByText('first');
  reply = () => slow.promise;
  view('最新');
  view('趋势');
  await waitFor(() => expect(calls(CMD.trendBoard)).toHaveLength(2));
  expect(names()).toEqual(['first']);
  expect(main().queryByText('正在刷新榜单…')).toBeNull();
  await act(async () => slow.finish(board('weekly', [ranked(row('t/second'))])));
  expect(names()).toEqual(['second']);
  reply = () => board('weekly', [], { status: 'error', error_kind: 'rate-limited', cached_at: null });
  await act(async () => { document.dispatchEvent(new Event('visibilitychange')); });
  await main().findByText(/已触发限流，请稍后再试。显示 .+ 的榜单/);
  expect(names()).toEqual(['second']);
  // Nothing newer can arrive offline.
  const before = calls(CMD.trendBoard).length;
  await connect(false);
  view('最新');
  view('趋势');
  expect(names()).toEqual(['second']);
  expect(calls(CMD.trendBoard)).toHaveLength(before);
  expect(calls(CMD.trendBoard).every(args => !(args as { force: boolean }).force)).toBe(true);
});

it('says an old board is empty and dates an empty one', async () => {
  backend.board = ({ board: name }) => name === 'daily' ? board('daily', [], { status: 'empty' })
    : board('weekly', [], { stale: true, error_kind: 'timeout' });
  await start();
  view('趋势');
  await main().findByText('暂无上榜应用');
  expect(main().getByText(/请求超时.*显示 .+ 的榜单/)).toBeTruthy();
  await pick(/榜单，当前为/, /日趋势/);
  await main().findByText(/榜单取自/);
  expect(main().getByText('暂无上榜应用')).toBeTruthy();
});

it('names the reason on every repository without details and retries only what may succeed', async () => {
  const ids = ['t/limit', 't/slow', 't/gone', 't/good'];
  backend.board = ({ board: name }) => board(name ?? 'weekly', ids.map(id => ranked(web(id, { ...unknown, description: '' }), { needs_card: true })));
  const replies: CardReply[] = [{ error: 'rate-limited' }, { error: 'timeout' }, { error: 'not-found' }, { card: web('t/good') }];
  let cards: () => CardReply[] | Promise<CardReply[]> = () => replies;
  backend.cards = () => cards();
  await connect(false);
  await start();
  view('趋势');
  await main().findByText('limit');
  expect(line('limit')).toContain('仓库信息未加载');
  expect(line('limit')).not.toContain('暂无简介');
  await connect(true);
  await waitFor(() => expect(line('limit')).toContain('GitHub 限流，仓库信息未加载'));
  expect(line('slow')).toContain('请求超时，仓库信息未加载');
  expect(line('gone')).toContain('仓库不存在或未公开');
  expect(line('good')).toContain('Android');
  expect(main().getByText('3 个仓库的信息加载失败，GitHub 请求次数已达上限。')).toBeTruthy();
  expect(button('登录 GitHub')).toBeTruthy();
  cards = async () => { throw 'timeout'; };
  tap('重试');
  await waitFor(() => expect(line('limit')).toContain('请求超时，仓库信息未加载'));
  expect(calls(CMD.trendCards).at(-1)).toMatchObject({ appIds: ['t/limit', 't/slow'], force: true });
});

it('forgets what the last account could read on every page when the user signs out', async () => {
  account = signedIn(1);
  const secret = web('me/secret', { name: 'Secret Plans', description: '机密计划' });
  favorites = [web('me/hidden', { description: '机密收藏' }), row('org/local')];
  backend.browse = filter => listing(filter.query ? [] : [row('org/local')]);
  backend.online = ({ mode }) => found(mode === 'stored' ? [] : [secret]);
  await start();
  await search('plans');
  fireEvent.click(await main().findByText('Secret Plans'));
  await main().findByText('说明');
  expect(main().getByRole('heading', { name: 'Secret Plans' })).toBeTruthy();
  const blocked = deferred<CatalogRow[]>();
  const answer = api.getMockImplementation()!;
  api.mockImplementation((name, args) => name === CMD.favorites ? blocked.promise : answer(name, args));
  tap('GitHub 账号');
  tap('退出登录');
  await waitFor(() => expect(calls(CMD.account).at(-1)).toEqual({ request: { action: 'logout', generation: 1 } }));
  await back();
  // The address is all that stays of the open page, in the page and in its history entry.
  expect(main().getByRole('heading', { name: 'secret' })).toBeTruthy();
  expect(JSON.stringify(window.history.state)).not.toContain('Secret Plans');
  await back();
  await waitFor(() => expect(screen.getByRole('searchbox')).toBeTruthy());
  expect(names()).toEqual([]);
  tap('我的');
  await screen.findByRole('button', { name: '查看 hidden 详情' });
  expect(line('hidden')).not.toContain('机密收藏');
  expect(line('local')).toContain('简介');
  expect(document.body.textContent).not.toContain('机密');
  await act(async () => blocked.finish([row('org/local')]));
  expect(main().queryByText('hidden')).toBeNull();
});

it('checks old cards while showing them and says when they could not be updated', async () => {
  const ids = Array.from({ length: 12 }, (_, i) => 't/app' + i);
  const old = (id: string) => ranked(web(id, { description: '旧简介' }), { card_expired: true });
  let rows = [...ids.map(old), ranked(row('org/known'))];
  backend.board = ({ board: name }) => board(name ?? 'weekly', rows);
  const late = deferred<CardReply[]>();
  const fresh = (id: string) => web(id, { description: '新简介', platforms: ['android', 'linux'] });
  backend.cards = ({ appIds }) => appIds.includes('t/app0') ? appIds.map((id): CardReply =>
    id === 't/app1' ? { card: old(id), error: 'timeout' } : id === 't/app2' ? { error: 'not-found' } : { card: fresh(id) }) : late.promise;
  await connect(false);
  await start();
  view('趋势');
  await main().findByText('app0');
  expect(line('app0')).toMatch(/旧简介.*Android · 仓库信息未更新/);
  await connect(true);
  // Cards arrive in batches, and a slow one does not hold back those already fetched.
  await waitFor(() => expect(line('app0')).toMatch(/新简介.*Android、Linux/));
  expect(line('app0')).not.toContain('未更新');
  expect(line('app11')).toContain('旧简介');
  expect(line('app1')).toMatch(/旧简介.*请求超时，仓库信息未更新/);
  expect(line('app2')).toContain('仓库不存在或未公开');
  expect(line('app2')).not.toMatch(/旧简介|Android/);
  expect(calls(CMD.trendCards).map(args => (args as { appIds: string[] }).appIds.length)).toEqual([10, 2]);
  await act(async () => late.fail('timeout'));
  await main().findByText('4 个仓库的信息加载失败');
  expect(line('app11')).toMatch(/旧简介.*仓库信息未更新/);
  // Another board that already has the new card does not repeat an earlier failure.
  const due = rows;
  rows = [ranked(fresh('t/app11'))];
  await pick(/榜单，当前为/, /月趋势/);
  await waitFor(() => expect(line('app11')).toContain('新简介'));
  expect(line('app11')).not.toContain('未更新');
  expect(main().queryByText(/的信息加载失败/)).toBeNull();
  rows = due;
  await pick(/榜单，当前为/, /周趋势/);
  await waitFor(() => expect(names()).toHaveLength(13));

  // An explicit refresh reads every repository outside the catalog again, whatever its age.
  rows = [ranked(web('t/app0')), ranked(row('org/known'))];
  backend.cards = ({ appIds }) => appIds.map(id => ({ card: fresh(id) }));
  tap('刷新榜单');
  await waitFor(() => expect(names()).toEqual(['app0', 'known']));
  await waitFor(() => expect(line('app0')).toContain('新简介'));
  expect(calls(CMD.trendCards).at(-1)).toEqual({ board: 'weekly', appIds: ['t/app0'], force: true });
});

it('labels local rows without platforms, offers another lookup and tells same-named repositories apart', async () => {
  backend.browse = filter => listing(filter.query ? [row('org/tool', unknown)] : [row('org/local')]);
  backend.online = () => found([web('a/tool'), web('b/tool')]);
  await start();
  tap('搜索应用');
  type('tool');
  await main().findByText('1 个项目的平台未能确认');
  expect(line('tool')).toContain('平台未确认');
  tap('在线搜索');
  await main().findByText('a/tool');
  expect(main().getByText('b/tool')).toBeTruthy();
  expect(main().queryByText('org/tool')).toBeNull();
  expect(main().getAllByText('1 个项目的平台未能确认')).toHaveLength(1);
  backend.platforms = ({ appIds }) => appIds.map(id => ({ id, state: 'known', platforms: ['android'] }));
  tap('重试');
  await waitFor(() => expect(main().queryByText(/平台未能确认|平台未确认/)).toBeNull());
  expect(calls(CMD.platforms).at(-1)).toEqual({ appIds: ['org/tool'], force: true });
});
