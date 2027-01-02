// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { App } from '../src/App';
import type { Detail, ReleaseFile } from '../src/catalog';
import { CMD, type Capabilities, type CatalogRow } from '../src/commands';
import type { ReadmePage, SimilarApp } from '../src/project';
import type { ExportTask } from '../src/useExports';
import { browseAndroid, installAndroid, ios } from './platforms';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const call = vi.mocked(invoke);
const PNG = 'data:image/png;base64,AA==';
const alpha: CatalogRow = { id: 'org/alpha', name: 'Alpha', description: 'First', source: 'remote', platforms: ['android'] };
const beta: CatalogRow = { ...alpha, id: 'org/beta', name: 'Beta', description: 'Second' };
const wild: CatalogRow = { ...alpha, id: 'someone/wild', name: 'wild', source: 'unknown', cataloged: false };
const rows: Record<string, CatalogRow> = { [alpha.id]: alpha, [beta.id]: beta, [wild.id]: wild };

const file = (name: string, patch: Partial<ReleaseFile> = {}): ReleaseFile => ({
  key: 'key-' + name, name, size: 2048, platform: 'android', arch: 'arm64', digest: 'published', ...patch,
});
function detailOf(id: string, patch: Partial<Detail> = {}): Detail {
  const [owner, repo] = id.split('/');
  return {
    app_id: id, release_repo: id, status: 'available', description: 'About ' + repo, version: 'v-' + repo, released_at: '2026-12-01',
    changelog: 'Notes ' + repo, has_apk: true, is_stale: false, cached_at: 1,
    project: { name: rows[id].name, owner, repo, forge: 'github', forge_host: 'github.com', homepage: 'https://' + repo + '.example', license: 'MIT',
      stars: 1234, forks: 5, category: 'network', verified: true, cataloged: rows[id].cataloged !== false, source: 'remote', alternatives: [], platforms: ['android', 'ios'] },
    files: { page: `https://github.com/${id}/releases/tag/v1`, incomplete: false, files: [
      file(repo + '-arm64.apk'), file(repo + '-config.apks'), file(repo + '.ipa', { platform: 'ios', arch: null, size: null, digest: 'absent' }),
    ] },
    ...patch,
  };
}
const text = (repo: string, zh = true): ReadmePage => ({
  app_id: 'org/' + repo, owner: 'org', repo, host: 'github.com', kept: [], failure: null, unchecked: false, unsupported: false,
  variants: [...zh ? [{ lang: 'zh-CN', path: 'README_zh.md', markdown: `# ${repo} 中文\n\n正文` }] : [],
    { lang: 'en-US', path: 'README.md', markdown: `# ${repo} English\n\nBody` }],
});
function deferred<T>() {
  let finish!: (value: T) => void;
  let fail!: (error: unknown) => void;
  const promise = new Promise<T>((resolve, reject) => { finish = resolve; fail = reject; });
  return { promise, finish, fail };
}

let capabilities: Capabilities;
let readme: (id: string, mode: string) => Promise<ReadmePage>;
let detail: (id: string, mode: string) => Promise<Detail>;
let similar: (id: string) => Promise<{ target_id: string; items: SimilarApp[] }>;
let tasks: ExportTask[];
let revision: number;
let recent: CatalogRow[];
let pictures: (url: string) => string | null;
let accepts: boolean;

const main = () => within(screen.getByRole('main'));
const tap = (name: string | RegExp) => fireEvent.click(screen.getByRole('button', { name }));
const sent = (command: string) => call.mock.calls.filter(([name]) => name === command).map(([, args]) => args as Record<string, unknown>);
const exportsChanged = () => act(async () => { window.dispatchEvent(new Event('yezi://exports-changed')); });
function setTask(patch: Partial<ExportTask>) {
  tasks = [{ attempt_id: 'a1', app_id: alpha.id, file_key: 'key-alpha-arm64.apk', file_name: 'alpha-arm64.apk', release_repo: alpha.id, version: 'v-alpha',
    status: 'downloading', received: 0, total: 2048, sha256: null, digest: 'pending', reason: null, ...patch }];
  revision++;
}
async function back() {
  await act(async () => {
    const popped = new Promise(resolve => window.addEventListener('popstate', resolve, { once: true }));
    history.back();
    await popped;
  });
}
const show = (app: CatalogRow) => history.replaceState({ tab: 'discover', app }, '');

beforeEach(() => {
  history.replaceState({ tab: 'home' }, '');
  vi.resetAllMocks();
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
  Element.prototype.scrollIntoView = vi.fn();
  capabilities = browseAndroid;
  tasks = []; revision = 0; recent = []; accepts = true;
  pictures = () => PNG;
  readme = async id => text(id.split('/')[1]);
  detail = async id => detailOf(id);
  similar = async id => ({ target_id: id, items: id === alpha.id ? [{ ...beta, reasons: [{ kind: 'category', category: 'network' }, { kind: 'keywords', tokens: ['sync', 'lan', 'p2p'] }] }] : [] });
  const startup = { capabilities, generation: 1, apps: [alpha, beta] };
  call.mockImplementation(async (name, args) => {
    const row = (args ?? {}) as Record<string, never>;
    switch (name) {
      case CMD.startup: return { ...startup, capabilities };
      case CMD.refresh: return null;
      case CMD.device: return null;
      case CMD.home: return { featured: [alpha, beta], recent: [], fallback: false };
      case CMD.browse: return { items: [alpha], total: 1, has_more: false, matched: 1, platform_counts: {} };
      case CMD.categories: return { groups: [], total: 0, matched: 0, platform_counts: {} };
      case CMD.searchHistory: case CMD.platforms: case CMD.favorites: return [];
      case CMD.downloads: return { revision: 0, tasks: [] };
      case CMD.installs: return { enabled: true, revision: 1, installs: [], installed: [] };
      case CMD.account: return { status: 'anonymous', generation: 1, attempt: 0, flow: 'idle' };
      case CMD.detail: return detail(row.appId, row.mode);
      case CMD.readme: return readme(row.appId, row.mode);
      case CMD.prepareReadme: throw Error('page renders it');
      case CMD.readmeImage: return pictures(row.url);
      case CMD.similar: return similar(row.appId);
      case CMD.recentViews: {
        const change = row.change as undefined | 'clear' | { open: string };
        if (change === 'clear') recent = [];
        else if (change) recent = [rows[change.open], ...recent.filter(app => app.id !== change.open)];
        return [...recent];
      }
      case CMD.handOff: return accepts;
      case CMD.exports: return { revision, tasks };
      default: throw Error(name);
    }
  });
});

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.useRealTimers(); });

it('shows the project facts, puts the verified mark first and opens its links outside', async () => {
  const facts = detailOf(alpha.id).project!;
  detail = async id => detailOf(id, { project: { ...facts, source: 'local' } });
  show(alpha);
  render(<App />);
  await main().findByText('官方认证');
  expect(main().queryByText('本地收录')).toBeNull();
  for (const value of ['org', 'GitHub', 'MIT', '1.2k', '5', 'alpha.example', 'Android, iOS']) expect(main().getByText(value)).toBeTruthy();
  tap('alpha.example');
  tap('org');
  await waitFor(() => expect(sent(CMD.handOff)).toEqual([{ item: { link: 'https://alpha.example' } }, { item: { link: 'https://github.com/org' } }]));
  cleanup();
  detail = async id => detailOf(id, { project: { ...facts, verified: false, source: 'local' } });
  render(<App />);
  await main().findByText('本地收录');
  expect(main().queryByText('官方认证')).toBeNull();
});

it('goes through a related project and back on a slow network without mixing the two', async () => {
  const slow = { detail: deferred<Detail>(), text: deferred<ReadmePage>(), similar: deferred<{ target_id: string; items: SimilarApp[] }>() };
  const related = similar;
  detail = async (id, mode) => mode === 'cached'
    ? detailOf(id, id === alpha.id ? { is_stale: true } : { status: 'uncached', version: null, files: null, changelog: '', cached_at: null })
    : id === alpha.id ? slow.detail.promise : detailOf(id);
  readme = async (id, mode) => mode === 'cached' ? { ...text(id.split('/')[1]), ...id === beta.id && { variants: [], unchecked: true } }
    : id === alpha.id ? slow.text.promise : text('beta');
  render(<App />);
  await screen.findByText('精选');
  tap('查看 Alpha 详情');
  await main().findByText('alpha 中文');
  fireEvent.click(main().getByRole('button', { name: 'EN' }));
  await main().findByText('alpha English');
  const reason = await main().findByText('包含关键词: sync / lan');
  screen.getByRole('main').scrollTop = 700;
  similar = async id => id === beta.id ? slow.similar.promise : related(id);
  fireEvent.click(reason.closest('button')!);
  await main().findByText('beta 中文');
  expect(screen.getByRole('main').scrollTop).toBe(0);
  // Everything still on its way belongs to the page that was left.
  await act(async () => {
    slow.detail.finish(detailOf(alpha.id, { version: 'v-late' }));
    slow.text.finish({ ...text('alpha'), variants: [{ lang: 'zh-CN', path: 'README.md', markdown: '# late' }] });
    slow.similar.finish(await related(alpha.id));
  });
  expect(main().queryByText(/alpha|late/i)).toBeNull();
  expect(main().queryByText('相似开源项目')).toBeNull();
  for (const value of ['v-beta', 'Notes beta', 'beta 中文']) expect(main().getByText(value)).toBeTruthy();
  tap(/^构建文件/);
  expect(main().getByText('beta-arm64.apk')).toBeTruthy();

  await back();
  await main().findByText('late');
  expect(screen.getByRole('main').scrollTop).toBe(0);
  expect(main().queryByText(/beta-arm64|Notes beta/)).toBeNull();
  expect(main().getByText('v-late')).toBeTruthy();
  expect(sent(CMD.recentViews).filter(args => args?.change).map(args => args.change)).toEqual([{ open: alpha.id }, { open: beta.id }]);
});

it('returns to the reading position and the chosen language, and stops once the reader scrolls', async () => {
  const resized: (() => void)[] = [];
  vi.stubGlobal('ResizeObserver', class {
    private on = true;
    constructor(callback: () => void) { resized.push(() => { if (this.on) callback(); }); }
    observe() {} unobserve() {} disconnect() { this.on = false; }
  });
  render(<App />);
  await screen.findByText('精选');
  tap('查看 Alpha 详情');
  await main().findByText('alpha 中文');
  fireEvent.click(main().getByRole('button', { name: 'EN' }));
  const card = await main().findByText('包含关键词: sync / lan');
  screen.getByRole('main').scrollTop = 700;
  fireEvent.click(card.closest('button')!);
  await main().findByText('beta 中文');
  await back();
  await main().findByText('alpha English');
  const view = screen.getByRole('main');
  view.scrollTop = 20;
  resized.at(-1)!();
  expect(view.scrollTop).toBe(700);
  fireEvent.pointerDown(view);
  view.scrollTop = 20;
  resized.forEach(run => run());
  expect(view.scrollTop).toBe(20);
  vi.unstubAllGlobals();
});

it('counts a view once, survives a rebuild and clears the list', async () => {
  const view = render(<App />);
  await screen.findByText('精选');
  expect(main().queryByText('继续查看')).toBeNull();
  tap('查看 Alpha 详情');
  await main().findByText('alpha 中文');
  view.unmount();
  render(<App />);
  await main().findByText('alpha 中文');
  expect(sent(CMD.recentViews).filter(args => args?.change)).toEqual([{ change: { open: alpha.id } }]);
  await back();
  const section = within(await main().findByRole('region', { name: '继续查看' }));
  expect(section.getByText('Alpha')).toBeTruthy();
  fireEvent.click(section.getByRole('button', { name: '清空浏览记录' }));
  await waitFor(() => expect(main().queryByText('继续查看')).toBeNull());
});

/** Answers icon reads on this device and online with the same source, and every change with the next deferred one. */
function iconSources(appId: string, stored = { level: 2, source: 'avatar' }) {
  const fallback = call.getMockImplementation()!;
  const answers = [deferred<unknown>(), deferred<unknown>(), deferred<unknown>()];
  const queue = [...answers];
  call.mockImplementation(async (name, args) => {
    if (name !== CMD.iconSource) return fallback(name, args);
    return (args as { mode: string }).mode === 'next' ? queue.shift()!.promise
      : { app_id: appId, image: PNG, total: 5, can_cycle: true, ...stored };
  });
  return answers;
}

it('cycles the icon only outside the catalog and keeps the old one when that fails', async () => {
  const answers = iconSources(wild.id);
  const [first, second, third] = answers;
  show(alpha);
  render(<App />);
  await main().findByText('alpha 中文');
  expect(main().queryByText('图标来源')).toBeNull();
  expect(sent(CMD.iconSource)).toEqual([]);
  cleanup();
  show(wild);
  render(<App />);
  await main().findByText('品牌库');
  expect(sent(CMD.iconSource).map(args => args.mode)).toEqual(['cached', 'normal']);
  tap('换一个');
  await act(async () => first.fail('icon_failed'));
  expect(main().getByText('未能更换，保留原图标')).toBeTruthy();
  expect(main().getByText('品牌库')).toBeTruthy();
  tap('换一个');
  await act(async () => second.finish({ app_id: wild.id, image: 'data:image/png;base64,AQ==', source: 'repo', level: 3, total: 5, can_cycle: true }));
  expect(main().getByText('仓库文件')).toBeTruthy();
  expect(document.querySelector<HTMLImageElement>('.page-title img')!.src).toBe('data:image/png;base64,AQ==');
  expect(main().queryByText('没有其他可用图标')).toBeNull();
  tap('换一个');
  await act(async () => third.finish({ app_id: wild.id, image: 'data:image/png;base64,AQ==', source: 'repo', level: 3, total: 5, can_cycle: true }));
  expect(main().getByText('没有其他可用图标')).toBeTruthy();
});

it.each(['offline', 'mine'])('names the stored icon source %s without asking online', async place => {
  if (place === 'offline') vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
  const [changed] = iconSources(wild.id);
  history.replaceState({ tab: place === 'mine' ? 'mine' : 'discover', app: wild }, '');
  render(<App />);
  await main().findByText('品牌库');
  expect(sent(CMD.iconSource).map(args => args.mode)).toEqual(['cached']);
  const change = main().getByRole('button', { name: '换一个' });
  expect(change.hasAttribute('disabled')).toBe(place === 'offline');
  if (place === 'offline') return;
  fireEvent.click(change);
  await act(async () => changed.finish({ app_id: wild.id, image: PNG, source: 'repo', level: 3, total: 5, can_cycle: true }));
  expect(main().getByText('仓库文件')).toBeTruthy();
});

it('says when the icon source could not be read and reads it again', async () => {
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
  const fallback = call.getMockImplementation()!;
  let broken = true;
  call.mockImplementation(async (name, args) => {
    if (name !== CMD.iconSource) return fallback(name, args);
    if (broken) throw 'icon_failed';
    return { app_id: wild.id, image: PNG, source: 'repo', level: 3, total: 5, can_cycle: true };
  });
  show(wild);
  render(<App />);
  await main().findByText('读取失败');
  broken = false;
  tap('重试 图标来源');
  await main().findByText('仓库文件');
});

it.each(['network', 'timeout', 'rate-limited', 'unavailable'] as const)('keeps saved text readable and names a %s failure', async failure => {
  let broken = true;
  const saved = text('alpha').variants.map((row, i) => ({ ...row, read_at: 1_780_000_000 + i * 864_000 }));
  readme = async (_, mode) => mode === 'cached' ? { ...text('alpha'), variants: saved }
    : broken ? { ...text('alpha'), variants: saved, kept: ['zh-CN', 'en-US'], failure } : text('alpha');
  show(alpha);
  render(<App />);
  const notice = await main().findByText(/未能更新 README/);
  expect(notice.textContent).toContain({ network: '网络不可用', timeout: '读取超时', 'rate-limited': '请求过于频繁', unavailable: '托管源' }[failure]);
  expect(notice.textContent).toMatch(/当前显示 .+ 保存的正文/);
  await main().findByText('alpha 中文');
  broken = false;
  tap('重试 README');
  await waitFor(() => expect(main().queryByText(/未能更新 README/)).toBeNull());
  expect(main().getByText('alpha 中文')).toBeTruthy();
});

it('tells a language that was just read from one that shows its stored copy', async () => {
  const [zh, en] = text('alpha').variants;
  readme = async () => ({ ...text('alpha'), variants: [{ ...zh, read_at: 1_790_000_000 }, { ...en, read_at: 1_780_000_000 }], kept: ['en-US'], failure: 'network' });
  show(alpha);
  render(<App />);
  const notice = await main().findByText(/未能更新 README/);
  expect(notice.textContent).toContain('当前语言已是最新');
  fireEvent.click(main().getByRole('button', { name: 'EN' }));
  const date = new Date(1_780_000_000_000);
  await waitFor(() => expect(main().getByText(/未能更新 README/).textContent).toContain(`当前显示 ${date.getMonth() + 1}/${date.getDate()}`));
});

it('separates an unread README from a missing one and reads again after going online', async () => {
  const online = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
  const empty = { ...text('alpha'), variants: [] };
  readme = async (_, mode) => ({ ...empty, unchecked: mode === 'cached' });
  show(alpha);
  render(<App />);
  await main().findByText(/README 尚未缓存/);
  expect(sent(CMD.readme).every(args => args.mode === 'cached')).toBe(true);
  online.mockReturnValue(true);
  await act(async () => { window.dispatchEvent(new Event('online')); });
  await main().findByText('仓库没有 README');
});

it('asks once per explicit refresh, including the README', async () => {
  show(alpha);
  render(<App />);
  await main().findByText('alpha 中文');
  await waitFor(() => expect(screen.getByRole('button', { name: '刷新详情' }).hasAttribute('disabled')).toBe(false));
  tap('刷新详情');
  await waitFor(() => expect(sent(CMD.readme).filter(args => args.mode === 'refresh')).toHaveLength(1));
  // The refresh itself changes the catalog, which rereads the page.
  await act(async () => { window.dispatchEvent(new Event('yezi://catalog-changed')); });
  await act(async () => {});
  expect(sent(CMD.readme).filter(args => args.mode === 'refresh')).toHaveLength(1);
});

it('sends another refresh when the README is retried on a page that reads nothing by itself', async () => {
  let broken = true;
  readme = async (_, mode) => mode === 'cached' ? { ...text('alpha'), variants: [], unchecked: true }
    : broken ? { ...text('alpha'), variants: [], failure: 'network' } : text('alpha');
  history.replaceState({ tab: 'mine', app: alpha }, '');
  render(<App />);
  await main().findByText(/README 尚未缓存/);
  expect(sent(CMD.readme).every(args => args.mode === 'cached')).toBe(true);
  tap('刷新详情');
  await main().findByText(/未能更新 README：网络不可用/);
  broken = false;
  tap('重试 README');
  await main().findByText('alpha 中文');
  expect(sent(CMD.readme).filter(args => args.mode !== 'cached').map(args => args.mode)).toEqual(['refresh', 'refresh']);
});

it('points to the source repository where the README of a host is never read', async () => {
  const tool: CatalogRow = { ...wild, id: 'codeberg:acme/tool', name: 'Tool', forge: 'codeberg' };
  rows[tool.id] = tool;
  detail = async id => detailOf(id, { project: { ...detailOf(alpha.id).project!, name: 'Tool', owner: 'acme', repo: 'tool', forge: 'codeberg', forge_host: 'codeberg.org', cataloged: false } });
  readme = async id => ({ ...text('tool'), app_id: id, owner: 'acme', host: 'codeberg.org', variants: [], unsupported: true });
  show(tool);
  render(<App />);
  await main().findByText(/暂不读取此托管源的 README/);
  expect(main().queryByText('仓库没有 README')).toBeNull();
  tap('codeberg.org');
  await waitFor(() => expect(sent(CMD.handOff)).toEqual([{ item: { link: 'https://codeberg.org/acme/tool' } }]));
});

it.each([installAndroid, ios])('opens a filled-in issue in the source repository where links can leave the app', async platform => {
  capabilities = platform;
  show(alpha);
  render(<App />);
  await main().findByText('alpha 中文');
  if (!platform.open_links) return expect(main().queryByText('问题反馈')).toBeNull();
  tap('在源码仓提交');
  await waitFor(() => expect(sent(CMD.handOff)).toHaveLength(1));
  const link = new URL((sent(CMD.handOff)[0].item as { link: string }).link);
  expect(link.origin + link.pathname).toBe('https://github.com/org/alpha/issues/new');
  expect(link.searchParams.get('title')).toContain('v-alpha');
  expect(link.searchParams.get('body')).toContain('Android');
});

const rich = `# Guide

[Jump](#usage) [Docs](docs/guide.md) [Bad](javascript:alert(1)) [Market](market://details?id=x) [Broken](http://[bad) [Mail](mailto:team@example.com)

<script>window.hacked = 1</script><img src=x onerror="window.hacked = 1"><a href="intent://x#Intent;end">Intent</a>
<button onclick="window.__TAURI_INTERNALS__.invoke('install_apk')">Install</button>

![badge](https://img.shields.io/badge/a-b.svg) ![one](https://pics.example/1.png) ![two](shots/2.png)

| A | B |
| - | - |
| 1 | 2 |

\`\`\`sh
adb install app.apk
\`\`\`

## Usage

Text
`;

async function openRich() {
  readme = async () => ({ ...text('alpha', false), variants: [{ lang: 'en-US', path: 'README.md', markdown: rich }] });
  show(alpha);
  render(<App />);
  await main().findByRole('heading', { name: 'Usage' });
}

it('renders repository text without running it or letting it reach a command', async () => {
  await openRich();
  expect((window as { hacked?: number }).hacked).toBeUndefined();
  const body = screen.getByRole('main').querySelector('.readme-page .readme-markdown-body')!;
  expect(body.querySelector('script, iframe, [onerror], [onclick], button:not(.readme-code-head > button)')).toBeNull();
  for (const image of body.querySelectorAll('img')) expect(image.getAttribute('src') ?? 'data:').toMatch(/^data:/);
  expect(sent(CMD.readmeImage).map(args => args.url)).toEqual(expect.arrayContaining([
    'https://pics.example/1.png', 'https://raw.githubusercontent.com/org/alpha/HEAD/shots/2.png']));
  for (const name of ['Bad', 'Market', 'Intent', 'Broken']) {
    const node = within(body as HTMLElement).queryByText(name);
    if (node) expect(fireEvent.click(node) && node.closest('a')).toBeFalsy();
  }
  expect(sent(CMD.handOff).every(args => /^https?:/.test((args.item as { link: string }).link))).toBe(true);
  const before = sent(CMD.handOff).length;
  fireEvent.click(within(body as HTMLElement).getByText('Docs'));
  await waitFor(() => expect(sent(CMD.handOff).slice(before)).toEqual([{ item: { link: 'https://github.com/org/alpha/blob/HEAD/docs/guide.md' } }]));
  // The core refuses anything but web pages, and the reader then sees the address.
  accepts = false;
  fireEvent.click(within(body as HTMLElement).getByText('Mail'));
  await screen.findByText('无法在浏览器中打开：mailto:team@example.com');
  for (const name of [CMD.install, CMD.startDownload, CMD.manage, CMD.installSettings]) expect(sent(name)).toEqual([]);
});

it('jumps to chapters from links and the outline', async () => {
  await openRich();
  const jumped = vi.mocked(Element.prototype.scrollIntoView);
  const body = screen.getByRole('main').querySelector<HTMLElement>('.readme-page .readme-markdown-body')!;
  fireEvent.click(within(body).getByText('Jump'));
  expect((jumped.mock.contexts[0] as HTMLElement).textContent).toBe('Usage');
  tap('章节导航');
  fireEvent.click(within(screen.getByRole('navigation', { name: '章节导航' })).getByText('Usage'));
  await waitFor(() => expect(jumped).toHaveBeenCalledTimes(2));
  expect(screen.queryByRole('navigation', { name: '章节导航' })).toBeNull();
});

it('reports a refused copy or link and leaves the text in place', async () => {
  accepts = false;
  await openRich();
  fireEvent.click(await main().findByRole('button', { name: '复制' }));
  await main().findByRole('button', { name: '复制失败' });
  expect(sent(CMD.handOff)[0]).toEqual({ item: { text: 'adb install app.apk\n' } });
  fireEvent.click(main().getByText('Docs'));
  await screen.findByText(/无法在浏览器中打开：https:\/\/github\.com/);
  accepts = true;
  fireEvent.click(main().getByRole('button', { name: '复制失败' }));
  await main().findByRole('button', { name: '已复制' });
  expect(main().getByRole('heading', { name: 'Usage' })).toBeTruthy();
});

it('marks missing pictures and fetches them again on request', async () => {
  pictures = url => url.includes('2.png') ? null : PNG;
  await openRich();
  await main().findByText('部分图片未能加载');
  const missing = screen.getByAltText('two');
  expect(missing.hasAttribute('src')).toBe(false);
  fireEvent.click(missing);
  expect(screen.queryByRole('dialog')).toBeNull();
  pictures = () => PNG;
  tap('重试 图片');
  await waitFor(() => expect(main().queryByText('部分图片未能加载')).toBeNull());
  expect(screen.getByAltText<HTMLImageElement>('two').src).toBe(PNG);
});

it('previews pictures with pinch, pan, reset, switching and Back', async () => {
  pictures = url => url.endsWith('/x') ? null : PNG;
  await openRich();
  await waitFor(() => expect(screen.getByAltText<HTMLImageElement>('two').src).toBe(PNG));
  const view = screen.getByRole('main');
  view.scrollTop = 300;
  fireEvent.click(screen.getByAltText('one'));
  const dialog = within(screen.getByRole('dialog'));
  // The badge is not a picture to look at.
  expect(dialog.getByText('1 / 2')).toBeTruthy();
  const image = dialog.getByRole<HTMLImageElement>('img');
  const stage = image.parentElement!;
  Object.defineProperties(stage, { clientWidth: { value: 300 }, clientHeight: { value: 300 } });
  stage.getBoundingClientRect = () => ({ left: 0, top: 0, width: 300, height: 300 }) as DOMRect;
  const finger = (type: string, pointerId: number, clientX: number, clientY: number) => {
    const event = new MouseEvent(type, { bubbles: true, clientX, clientY });
    Object.defineProperty(event, 'pointerId', { value: pointerId });
    fireEvent(stage, event);
  };
  finger('pointerdown', 1, 100, 150);
  finger('pointerdown', 2, 200, 150);
  finger('pointermove', 2, 300, 150);
  expect(image.style.transform).toBe('translate(50px, 0px) scale(2)');
  finger('pointerup', 2, 300, 150);
  finger('pointermove', 1, 60, 150);
  expect(image.style.transform).toBe('translate(10px, 0px) scale(2)');
  finger('pointerup', 1, 60, 150);
  expect(dialog.getByText('1 / 2')).toBeTruthy();
  fireEvent.click(dialog.getByRole('button', { name: '下一张' }));
  expect(dialog.getByText('2 / 2')).toBeTruthy();
  expect(image.style.transform).toBe('translate(0px, 0px) scale(1)');
  fireEvent.click(dialog.getByRole('button', { name: '放大' }));
  expect(dialog.getByRole('button', { name: '重置缩放' }).textContent).toBe('125%');
  fireEvent.click(dialog.getByRole('button', { name: '重置缩放' }));
  finger('pointerdown', 1, 200, 150);
  finger('pointermove', 1, 100, 150);
  finger('pointerup', 1, 100, 150);
  expect(dialog.getByText('1 / 2')).toBeTruthy();
  // jsdom has no canvas, which stands for a picture that cannot be copied.
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
  fireEvent.click(dialog.getByRole('button', { name: '复制图片' }));
  await dialog.findByRole('button', { name: '复制失败' });
  await back();
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(screen.getByRole('main')).toBe(view);
  expect(view.scrollTop).toBe(300);
});

it('leaves a preview entry behind when the page was rebuilt without its pictures', async () => {
  show(alpha);
  history.pushState({ tab: 'discover', app: alpha, overlay: 'image' }, '');
  render(<App />);
  await waitFor(() => expect(history.state.overlay).toBeUndefined());
  await main().findByText('alpha 中文');
  expect(screen.queryByRole('dialog')).toBeNull();
});

const apk: NonNullable<Detail['apk']> = {
  revision: 'r', abis: ['arm64-v8a'], system_version: '16', package_name: 'org.alpha', package_source: 'official', incomplete: false,
  recommended: 'apk-key', candidates: [{ key: 'apk-key', name: 'alpha-arm64.apk', abi: 'arm64-v8a' }],
  excluded: [{ name: 'alpha-config.apks', abi: null, reason: 'split' }, { name: 'alpha.ipa', abi: null, reason: 'not_apk' }],
};

it.each([installAndroid, browseAndroid, ios])('offers only what $platform $install can do with each file', async platform => {
  capabilities = platform;
  const android = platform.platform === 'android';
  detail = async id => detailOf(id, { apk: android ? apk : null });
  show(alpha);
  render(<App />);
  await main().findByText('alpha 中文');
  tap(/^构建文件/);
  for (const name of ['alpha-config.apks', 'alpha.ipa']) expect(main().getByText(name)).toBeTruthy();
  expect(main().getByText(/大小未知 · 未标明架构 · 发布方未提供 SHA-256/)).toBeTruthy();
  expect(main().queryAllByRole('button', { name: /^仅下载/ })).toHaveLength(android ? 3 : 0);
  expect(!!main().queryByText('此平台仅供查看，不支持导出文件。')).toBe(!android);
  expect(!!main().queryByText('可安装，推荐用于此设备')).toBe(platform === installAndroid);
  expect(!!main().queryByText('推荐用于此设备，此版本叶子不能安装应用')).toBe(platform === browseAndroid);
  expect(!!main().queryByText('不能在此安装：非 APK 文件')).toBe(android);
  expect(!!main().queryByRole('button', { name: '下载并核验' })).toBe(android);
  expect(!!main().queryByRole('button', { name: /EN/ })).toBe(true);
  expect(sent(CMD.exports).length > 0).toBe(android);
  if (!android) {
    expect(main().queryByText(/设备|APK|安装/)).toBeNull();
    expect(main().queryByRole('button', { name: 'alpha.example' })).toBeNull();
    expect(main().getByText('alpha.example')).toBeTruthy();
  }
});

it('exports a file through the picker without any APK download or install', async () => {
  const fallback = call.getMockImplementation()!;
  const picker = deferred<void>();
  call.mockImplementation(async (name, args) => {
    switch (name) {
      case CMD.startExport: setTask({}); break;
      case CMD.saveExport:
        setTask({ status: 'saving', received: 2048, sha256: 'f'.repeat(64), digest: 'verified' });
        await picker.promise;
        break;
      case CMD.cancelExport: setTask({ status: 'cancelled' }); break;
      case CMD.stopSaving: setTask({ status: 'ready', received: 2048, sha256: 'f'.repeat(64), digest: 'verified', reason: 'save_interrupted' }); break;
      default: return fallback(name, args);
    }
    return { revision, tasks };
  });
  show(alpha);
  render(<App />);
  await main().findByText('alpha 中文');
  tap(/^构建文件/);
  tap('仅下载 alpha-arm64.apk');
  await main().findByText('正在下载');
  expect(sent(CMD.startExport)[0]).toEqual({ request: {
    appId: alpha.id, fileKey: 'key-alpha-arm64.apk', attemptId: expect.stringMatching(/^[0-9a-f]{32}$/), previousAttemptId: null } });
  tap('取消下载');
  await main().findByText('已取消下载');
  tap('重试');
  await waitFor(() => expect(sent(CMD.startExport)).toHaveLength(2));
  expect(sent(CMD.startExport)[1]).toMatchObject({ request: { previousAttemptId: 'a1' } });
  setTask({ status: 'ready', received: 2048, sha256: 'f'.repeat(64), digest: 'verified' });
  await exportsChanged();
  expect(main().getByText('SHA-256 与发布方一致')).toBeTruthy();
  // Folding the list never hides work that is waiting for the user.
  tap(/^构建文件/);
  tap('保存到…');
  await exportsChanged();
  expect(main().getByText('正在保存')).toBeTruthy();
  expect(screen.getByRole('button', { name: '取消保存' })).toBeTruthy();
  // Stopping a save answers while the picker is still open, and keeps the file.
  const cancelled = sent(CMD.cancelExport).length;
  tap('取消保存');
  await main().findByText('保存没有完成，请重新选择位置。');
  expect(sent(CMD.stopSaving)).toEqual([{ request: { attemptId: 'a1' } }]);
  expect(sent(CMD.cancelExport)).toHaveLength(cancelled);
  setTask({ status: 'ready', received: 2048, sha256: 'f'.repeat(64), digest: 'verified', reason: 'target_unwritable' });
  await act(async () => picker.finish());
  expect(main().getByText('所选位置无法写入，请选择其他位置。')).toBeTruthy();
  expect(screen.getByRole('button', { name: '保存到…' })).toBeTruthy();
  setTask({ status: 'saved', received: 2048, sha256: 'f'.repeat(64), digest: 'verified' });
  await exportsChanged();
  tap(/^构建文件/);
  expect(main().getByText('已保存到所选位置')).toBeTruthy();
  for (const name of [CMD.startDownload, CMD.previewInstall, CMD.install]) expect(sent(name)).toEqual([]);
});

it('never offers a mismatched file and asks again after the release changed', async () => {
  let current = detailOf(alpha.id);
  detail = async () => current;
  setTask({ status: 'blocked', received: 2048, sha256: 'e'.repeat(64), digest: 'mismatch', reason: 'digest_mismatch' });
  show(alpha);
  render(<App />);
  await main().findByText('文件 SHA-256 与发布方不符，文件已删除。');
  expect(main().queryByRole('button', { name: '保存到…' })).toBeNull();
  // The same file name from another release is another file.
  current = { ...current, release_repo: 'org/moved', version: 'v2', files: { ...current.files!, files: [file('alpha-arm64.apk', { key: 'moved' })] } };
  setTask({ status: 'ready', received: 2048, sha256: 'f'.repeat(64), digest: 'unverified' });
  await exportsChanged();
  tap('刷新详情');
  await waitFor(() => expect(main().getAllByText('org/moved').length).toBeGreaterThan(0));
  expect(main().getByText(/来自其他版本/).textContent).toContain('v-alpha');
  // The core would refuse to save it, so it can only go.
  expect(main().queryByRole('button', { name: '保存到…' })).toBeNull();
  expect(main().getByText(/发布已变化，这个文件不能再保存/)).toBeTruthy();
  expect(main().getByRole('button', { name: '丢弃' })).toBeTruthy();
  tap(/^构建文件/);
  expect(screen.getByRole('button', { name: '仅下载 alpha-arm64.apk' })).toBeTruthy();
  // Expired or partial details cannot start anything.
  current = { ...current, files: { ...current.files!, incomplete: true } };
  tap('刷新详情');
  await main().findByText('文件信息不完整或已过期，刷新详情后才能下载。');
  expect(screen.getByRole('button', { name: '仅下载 alpha-arm64.apk' }).hasAttribute('disabled')).toBe(true);
  // A transferred repository is named instead of asking for a refresh that can't help.
  current = { ...current, files: { ...current.files!, moved_to: 'new-home/alpha' } };
  tap('刷新详情');
  await main().findByText(/发布仓已迁至 new-home\/alpha/);
  expect(main().queryByText(/刷新详情后/)).toBeNull();
  expect(screen.getByRole('button', { name: '仅下载 alpha-arm64.apk' }).hasAttribute('disabled')).toBe(true);
});

it('names a rejected export request and keeps the file available', async () => {
  const fallback = call.getMockImplementation()!;
  call.mockImplementation(async (name, args) => {
    if (name === CMD.startExport) throw 'no_space';
    return fallback(name, args);
  });
  show(alpha);
  render(<App />);
  await main().findByText('alpha 中文');
  tap(/^构建文件/);
  tap('仅下载 alpha.ipa');
  await main().findByText('设备可用空间不足，请释放空间后重试。');
  expect(screen.getByRole('button', { name: '仅下载 alpha.ipa' }).hasAttribute('disabled')).toBe(false);
});

it('leaves an existing document alone and offers another place', async () => {
  setTask({ status: 'ready', received: 2048, sha256: 'f'.repeat(64), digest: 'verified', reason: 'target_occupied' });
  show(alpha);
  render(<App />);
  await main().findByText('所选位置已有同名文件，没有改动它。请换一个名字或位置。');
  expect(main().getByRole('button', { name: '保存到…' })).toBeTruthy();
});

it('reads the exported files again when the account changes', async () => {
  let generation = 1;
  const fallback = call.getMockImplementation()!;
  call.mockImplementation(async (name, args) => name === CMD.account
    ? { status: 'anonymous', generation, attempt: 0, flow: 'idle' } : fallback(name, args));
  setTask({ status: 'ready', received: 2048, sha256: 'f'.repeat(64), digest: 'verified' });
  show(alpha);
  render(<App />);
  await main().findByRole('button', { name: '保存到…' });
  // The core drops what only the former account could prove, without an event of its own.
  tasks = []; revision++; generation = 2;
  await act(async () => { window.dispatchEvent(new Event('yezi://account-changed')); });
  await waitFor(() => expect(main().queryByRole('button', { name: '保存到…' })).toBeNull());
});

it('sends files of a private repository to the release page', async () => {
  const files = detailOf(alpha.id).files!;
  detail = async id => detailOf(id, { files: { ...files, private: true, incomplete: true, files: files.files.map(row => ({ ...row, key: null })) } });
  show(alpha);
  render(<App />);
  await main().findByText('alpha 中文');
  tap(/^构建文件/);
  expect(main().getByText('私有仓库的文件需要登录凭据，请前往发布页下载。')).toBeTruthy();
  for (const button of main().getAllByRole('button', { name: /^仅下载/ })) expect(button.hasAttribute('disabled')).toBe(true);
  tap('org/alpha · v-alpha');
  await waitFor(() => expect(sent(CMD.handOff)).toEqual([{ item: { link: files.page } }]));
});

it.each(['network', 'timeout', 'rate-limited', 'unavailable'] as const)('says why release information failed with %s and asks again', async failure => {
  const words = { network: '网络不可用', timeout: '读取超时', 'rate-limited': '请求过于频繁，请稍后重试', unavailable: '托管源暂时无法返回内容' }[failure];
  let state: 'kept' | 'rejected' | 'fine' = 'kept';
  detail = async (id, mode) => {
    if (mode === 'cached') return detailOf(id, { is_stale: true });
    if (state === 'rejected') throw failure;
    return detailOf(id, state === 'kept' ? { is_stale: true, status: 'unavailable', failure } : { version: 'v-new' });
  };
  show(alpha);
  render(<App />);
  expect((await main().findByText(/发布信息请求失败/)).textContent).toContain(`${words}。显示缓存详情`);
  expect(main().getByText('v-alpha')).toBeTruthy();
  state = 'rejected';
  tap('重试 发布信息');
  await waitFor(() => expect(sent(CMD.detail).filter(args => args.mode === 'refresh')).toHaveLength(1));
  await main().findByText(new RegExp(words));
  state = 'fine';
  await waitFor(() => tap('重试 发布信息'));
  await main().findByText('v-new');
  await waitFor(() => expect(main().queryByText(/发布信息请求失败/)).toBeNull());
});

it('labels rows with the action the detail page offers', async () => {
  const gamma = { ...alpha, id: 'org/gamma', name: 'Gamma' };
  const delta = { ...alpha, id: 'org/delta', name: 'Delta' };
  Object.assign(rows, { [gamma.id]: gamma, [delta.id]: delta });
  const fallback = call.getMockImplementation()!;
  call.mockImplementation(async (name, args) => {
    if (name === CMD.home) return { featured: [alpha, gamma, delta], recent: [], fallback: false };
    if (name === CMD.actions) return (args as { appIds: string[] }).appIds.map(id => id === gamma.id ? 'apk' : null);
    return fallback(name, args);
  });
  detail = async id => detailOf(id, { action: 'export' });
  render(<App />);
  await screen.findByText('精选');
  const tags = (name: string) => within(main().getAllByRole('button', { name: `查看 ${name} 详情` })[0]).queryAllByText(/APK|仅下载/).map(node => node.textContent);
  await waitFor(() => expect(tags('Gamma')).toEqual(['有适用 APK']));
  expect(tags('Delta')).toEqual([]);
  tap('查看 Delta 详情');
  await main().findByText('delta 中文');
  await back();
  await waitFor(() => expect(tags('Delta')).toEqual(['仅下载']));
  expect(tags('Gamma')).toEqual(['有适用 APK']);
});

it('reads related projects again once the detail is stored, and after a failure', async () => {
  let known = false;
  let broken = true;
  detail = async (id, mode) => {
    if (mode === 'cached') return detailOf(id, { status: 'uncached', version: null, files: null, cached_at: null });
    known = true;
    return detailOf(id, { cached_at: 7 });
  };
  similar = async id => {
    if (broken && known) throw 'similar_failed';
    return { target_id: id, items: known ? [{ ...beta, reasons: [{ kind: 'owner', owner: 'org' }] }] : [] };
  };
  show(wild);
  render(<App />);
  await main().findByText('未能读取相似项目');
  broken = false;
  tap('重试 相似开源项目');
  await main().findByRole('button', { name: '查看 Beta 详情' });
  expect(main().queryByText('未能读取相似项目')).toBeNull();
});

it('says when recent views could not be read and reads them again', async () => {
  const fallback = call.getMockImplementation()!;
  let broken = true;
  recent = [beta];
  call.mockImplementation(async (name, args) => {
    if (name === CMD.recentViews && broken) throw 'catalog_failed';
    return fallback(name, args);
  });
  render(<App />);
  await main().findByText('未能读取最近浏览');
  broken = false;
  tap('重试 继续查看');
  const section = within(await main().findByRole('region', { name: '继续查看' }));
  broken = true;
  fireEvent.click(section.getByRole('button', { name: '清空浏览记录' }));
  await section.findByText('未能清空浏览记录，请重试');
  expect(section.getByText('Beta')).toBeTruthy();
});

it.each(['page', 'download task', 'local library'])('leaves only the coordinates of a project outside the catalog after sign-out, opened from a %s', async from => {
  const secret: CatalogRow = { ...wild, name: 'Secret name', description: 'Secret words', ...from === 'local library' && { source: 'local', cataloged: true } };
  const fallback = call.getMockImplementation()!;
  let generation = 1;
  call.mockImplementation(async (name, args) => {
    if (name === CMD.account) return { status: generation === 1 ? 'signed_in' : 'anonymous', generation, attempt: 0, flow: 'idle',
      user: generation === 1 ? { login: 'fixture-alice', avatar_url: '', has_list_scope: true, has_org_scope: true, is_expired: false } : null };
    if (name === CMD.startup) return { capabilities, generation: 1, apps: [alpha, secret] };
    if (name === CMD.downloads) return { revision: 1, tasks: [{ attempt_id: 'd1', app_id: wild.id, app_name: 'Secret name', selection_key: 'k', status: 'failed',
      release_repo: wild.id, version: 'v1', file_name: 'a.apk', package_name: 'x.wild', received: 0, total: 1, sha256: null, digest: 'unavailable', reason: null, facts: null }] };
    return fallback(name, args);
  });
  detail = async id => {
    if (generation > 1) throw 'unavailable';
    return detailOf(id, { description: 'Secret words', version: 'v-secret', changelog: 'Secret notes' });
  };
  readme = async id => generation > 1 ? { ...text('wild'), app_id: id, variants: [], unchecked: true } : { ...text('wild'), app_id: id };
  if (from !== 'download task') {
    history.replaceState({ tab: 'discover', app: secret, reader: 1 }, '');
    render(<App />);
  } else {
    history.replaceState({ tab: 'mine', downloads: true }, '');
    render(<App />);
    fireEvent.click(await main().findByRole('button', { name: '查看详情' }));
  }
  await main().findByText('Secret notes');
  await main().findByText('wild 中文');
  generation = 2;
  await act(async () => { window.dispatchEvent(new Event('yezi://account-changed')); });
  await waitFor(() => expect(main().queryByText(/Secret|v-secret|wild 中文/)).toBeNull());
  expect(main().getByRole('heading', { name: 'wild' })).toBeTruthy();
  expect(JSON.stringify(history.state)).not.toContain('Secret');
});
