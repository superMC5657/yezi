import { webcrypto } from 'node:crypto';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import i18n from '../../i18n';
import { createPluginDemo, checkDemoReference, demoOffers } from '../../demo/handlers/runtime';
import * as client from '../../services/api/client';
import * as api from '../../services/api/plugins';
import { ChangelogDrawer } from '../../views/InstalledView/ChangelogDrawer';
import { PluginCommands } from './Commands';
import { PluginsRow } from './Manager';

type Action = api.Action;
const source = { appId: 'test/repo', language: 'zh-CN', kind: 'readme', text: 'secret-marker' } as const;
const id = 'example.preview';
const command = '示例插件 · 示例';
let demo: ReturnType<typeof createPluginDemo>;
let actions: Action[];
let dispatch: (action: Action) => unknown;
let preflight: (ref: api.Reference) => void;
let listeners: Set<() => void>;

function publish() {
  listeners.forEach(cb => cb());
}
function seed() {
  const { token } = demo.choose();
  demo.dispatch({ action: 'install', token, enable: true });
}
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(r => { resolve = r; });
  return { promise, resolve };
}
function button(name: string) {
  return screen.getByRole<HTMLButtonElement>('button', { name });
}
async function click(name: string) {
  await waitFor(() => expect(button(name).disabled).toBe(false));
  fireEvent.click(button(name));
}
async function togglePlugin(checked: boolean) {
  const toggle = await screen.findByRole<HTMLButtonElement>('switch', { name: '示例插件', checked });
  await waitFor(() => expect(toggle.disabled).toBe(false));
  fireEvent.click(toggle);
}
const snapshot = () => demo.dispatch({ action: 'snapshot' }) as api.Snapshot;

beforeEach(() => {
  vi.stubGlobal('crypto', webcrypto);
  demo = createPluginDemo();
  actions = [];
  listeners = new Set();
  dispatch = a => demo.dispatch(a);
  preflight = ref => checkDemoReference({ ...ref });
  vi.spyOn(api, 'observePlugins').mockImplementation(async callback => {
    listeners.add(callback);
    return () => { listeners.delete(callback); };
  });
  vi.spyOn(client, 'tauriInvoke').mockImplementation(async (cmd, args = {}) => {
    if (cmd === 'plugin_preview') return demo.choose() as never;
    if (cmd === 'plugin_reference') return preflight(args.reference as api.Reference) as never;
    if (cmd !== 'plugin_action') throw Error('unexpected IPC ' + cmd);
    const a = args.payload as Action;
    actions.push(a);
    const result = await dispatch(a);
    if (!['snapshot', 'authorize', 'cancel'].includes(a.action)) publish();
    return result as never;
  });
});

afterEach(async () => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  await i18n.changeLanguage('zh-CN');
});

it.each(['once', 'session', 'always'] as const)('requires a click and binds %s to a single permit', async access => {
  seed();
  render(<PluginCommands {...source} />);
  await click(command);
  const select = await screen.findByRole<HTMLSelectElement>('combobox');
  expect(select.value).toBe('once');
  expect(screen.getByRole('dialog').classList.contains('modal-fill-height')).toBe(false);
  expect(screen.getByRole('button', { name: '允许并运行' }).closest('.modal-footer')).toBeTruthy();
  expect(screen.getByText(/当前账户下所有已核实公开的仓库/)).toBeTruthy();
  expect(actions.some(a => a.action === 'run')).toBe(false);
  const auth = actions.find(a => a.action === 'authorize')!;
  expect(auth.reference).toEqual({ appId: source.appId, language: source.language, kind: source.kind, digest: expect.stringMatching(/^[0-9a-f]{64}$/) });
  expect(JSON.stringify(vi.mocked(client.tauriInvoke).mock.calls)).not.toContain(source.text);
  fireEvent.change(select, { target: { value: access } });
  await click('允许并运行');
  expect(await screen.findByText('Demo · test/repo')).toBeTruthy();
  expect(actions.find(a => a.action === 'run')).toMatchObject({ access });
  await click('返回');
  await click(command);
  await screen.findByRole('button', { name: access === 'once' ? '允许并运行' : '已授权，按保存的范围运行' });
  expect(actions.filter(a => a.action === 'run')).toHaveLength(1);
  if (access !== 'once') {
    expect(screen.queryByRole('combobox')).toBeNull();
    await click('已授权，按保存的范围运行');
    expect(await screen.findByText('Demo · test/repo')).toBeTruthy();
    expect(actions.filter(a => a.action === 'run')[1].access).toBe('once');
  }
});

it('loads dynamic options on demand, updates active commands and preserves grants only until changes', async () => {
  render(<><PluginsRow /><PluginCommands {...source} /></>);
  await click('管理');
  await click('从 ZIP 安装');
  expect(await screen.findByText(/Worker 无法隔离数据/)).toBeTruthy();
  expect(screen.getByRole<HTMLInputElement>('checkbox').checked).toBe(false);
  expect(screen.getByRole('button', { name: '信任并安装' }).closest('.modal-footer')).toBeTruthy();
  expect(actions.every(a => a.action === 'snapshot')).toBe(true);
  await click('信任并安装');
  await togglePlugin(false);
  expect(await screen.findByText(command)).toBeTruthy();
  await click('设置 · 示例插件');
  let first = true;
  dispatch = a => {
    if (a.action === 'options' && first) { first = false; throw 'download'; }
    return demo.dispatch(a);
  };
  expect(actions.some(a => a.action === 'options')).toBe(false);
  await click('读取选项');
  expect((await screen.findByRole('alert')).textContent).toContain('修复 Bun');
  await click('读取选项');
  await screen.findByRole('option', { name: 'Markdown' });
  expect(actions.find(a => a.action === 'options')).not.toHaveProperty('reference');
  fireEvent.change(screen.getByRole('combobox'), { target: { value: 'Markdown' } });
  await click('保存');
  await waitFor(() => expect(snapshot().plugins[id].settings.format).toBe('Markdown'));
  await togglePlugin(true);
  await waitFor(() => expect(screen.queryByText(command)).toBeNull());
  await click('设置 · 示例插件');
  await click('卸载');
  fireEvent.click(screen.getByRole('checkbox'));
  await click('确认');
  expect(await screen.findByText('还没有安装插件')).toBeTruthy();
  expect(actions).toContainEqual({ action: 'remove', id, purge: true });
});

it('recovers a missing reference on session changes and ignores an earlier response', async () => {
  seed();
  const stale = deferred<void>();
  preflight = vi.fn().mockReturnValueOnce(stale.promise).mockRejectedValueOnce('missing_evidence').mockResolvedValue(undefined);
  const view = render(<PluginCommands {...source} />);
  await waitFor(() => expect(preflight).toHaveBeenCalledTimes(1));
  view.rerender(<PluginCommands {...source} language="en-US" text="second" />);
  await screen.findByText(/无法核实公开仓库/);
  await act(async () => stale.resolve());
  expect(button(command).disabled).toBe(true);
  act(() => { window.dispatchEvent(new Event('yezi:oauth-changed')); });
  await click(command);
  await screen.findByRole('combobox');
  expect(actions.find(a => a.action === 'authorize')?.reference.language).toBe('en-US');
  act(() => { window.dispatchEvent(new Event('yezi:oauth-changed')); });
  expect(screen.queryByRole('dialog')).toBeNull();
});

it.each(['cancel', 'route', 'revoke', 'unmount'])('does not render a late result after %s', async reason => {
  seed();
  const deferredRun = deferred<api.Output>();
  dispatch = a => a.action === 'run' ? deferredRun.promise : demo.dispatch(a);
  const view = render(<PluginCommands {...source} />);
  await click(command);
  await click('允许并运行');
  const request = actions.find(a => a.action === 'authorize')!.request;
  if (reason === 'cancel') await click('取消');
  if (reason === 'route') view.rerender(<PluginCommands {...source} appId="other/project" />);
  if (reason === 'unmount') view.unmount();
  if (reason === 'revoke') {
    await act(async () => { demo.dispatch({ action: 'revoke', id }); publish(); });
  }
  expect(actions).toContainEqual({ action: 'cancel', request });
  if (reason !== 'unmount') await click(command);
  await act(async () => deferredRun.resolve({ type: 'text', content: 'late' }));
  expect(screen.queryByText('late')).toBeNull();
});

it('authorizes the actual release and treats all plugin output as inert text', async () => {
  seed();
  await i18n.changeLanguage('en-US');
  const unsafe = '<script>bad()</script><img src="https://invalid.example">[x](javascript:void(0))';
  dispatch = a => a.action === 'run' ? { type: 'markdown', content: unsafe } : demo.dispatch(a);
  const update = { app_id: 'test/repo', app_name: 'demo', changelog: 'Changes here', current_version: '1', latest_version: '2' };
  const view = render(<ChangelogDrawer update={update} />);
  await screen.findByText(/could not be verified/);
  expect(screen.getByText(update.changelog)).toBeTruthy();
  view.rerender(<ChangelogDrawer update={{ ...update, release_target: { app_id: update.app_id, repo: 'test/release', id: '22', tag: 'v2' } }} />);
  await click('Sample plugin · Preview');
  expect(actions.find(a => a.action === 'authorize')).toMatchObject({
    command: 'notes', reference: { appId: 'test/repo', kind: 'changelog', releaseId: '22', tag: 'v2' },
  });
  await click('Allow and run');
  expect(await screen.findByText(unsafe)).toBeTruthy();
  expect(screen.getByRole('dialog').querySelector('script,img,a')).toBeNull();
  expect(screen.getByText(update.changelog)).toBeTruthy();
});

it('shows runtime failures and creates a new permission only on explicit retry', async () => {
  seed();
  dispatch = a => { if (a.action === 'run') throw 'download'; return demo.dispatch(a); };
  render(<PluginCommands {...source} />);
  const trigger = await screen.findByRole('button', { name: command });
  await waitFor(() => expect(trigger.hasAttribute('disabled')).toBe(false));
  trigger.focus();
  fireEvent.click(trigger);
  await click('允许并运行');
  expect((await screen.findByRole('alert')).textContent).toContain('修复 Bun');
  expect(actions.filter(a => a.action === 'authorize')).toHaveLength(1);
  await click('重试');
  await screen.findByRole('combobox');
  const auth = actions.filter(a => a.action === 'authorize');
  expect(auth[0].request).not.toBe(auth[1].request);
  expect(actions.filter(a => a.action === 'run')).toHaveLength(1);
  fireEvent.keyDown(window, { key: 'Escape' });
  expect(document.activeElement).toBe(trigger);
});

it('keeps newer snapshots when a prior reply arrives late', async () => {
  const old = deferred<api.Snapshot>();
  const empty = snapshot();
  let initial = true;
  dispatch = a => {
    if (a.action === 'snapshot' && initial) { initial = false; return old.promise; }
    return demo.dispatch(a);
  };
  render(<PluginCommands {...source} />);
  await waitFor(() => expect(initial).toBe(false));
  seed();
  await act(async () => publish());
  await screen.findByText(command);
  await act(async () => old.resolve(empty));
  expect(button(command)).toBeTruthy();
});

it('shows migrated settings and offers a purge retry only after the initial operation finishes', async () => {
  seed();
  demo.dispatch({ action: 'configure', id, settings: { format: 'Markdown' } });
  render(<PluginsRow />);
  await click('管理');
  await click('从 ZIP 安装');
  await screen.findByText('所选版本');
  expect(screen.getAllByText(/格式 · Markdown/)).toHaveLength(2);
  expect(document.querySelector('.modal-fill-height')).toBeTruthy();
  await click('返回');
  await click('设置 · 示例插件');
  await click('卸载');
  fireEvent.click(screen.getByRole('checkbox'));
  const pending = deferred<void>();
  let retry = false;
  dispatch = async action => {
    if (action.action === 'remove' && !retry) {
      await pending.promise;
      retry = true;
      publish();
      throw 'io';
    }
    if (action.action === 'snapshot' && retry) {
      const current = snapshot();
      if (current.plugins[id]) current.plugins[id].purge_pending = true;
      return current;
    }
    return demo.dispatch(action);
  };
  await click('确认');
  await screen.findByRole('status');
  expect(screen.queryByRole('button', { name: '取消' })).toBeNull();
  expect(button('返回').disabled).toBe(true);
  await act(async () => pending.resolve());
  await screen.findByRole('alert');
  await click('重试清除插件数据');
  await screen.findByText('还没有安装插件');
  expect(actions.filter(a => a.action === 'remove')).toHaveLength(2);
});

it('keeps the copy label while announcing success', async () => {
  seed();
  const writeText = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } });
  render(<PluginCommands {...source} />);
  await click(command);
  await click('允许并运行');
  await click('复制');
  const done = await screen.findByRole('button', { name: '已复制' });
  expect(done.textContent).toBe('复制');
  expect(writeText).toHaveBeenCalledWith('Demo · test/repo');
});

it('keeps ready runtime details collapsed, confirms cleanup, and shows download size on demand', async () => {
  demo.dispatch({ action: 'repair', request: 'fixture' });
  dispatch = action => {
    if (action.action !== 'snapshot') return demo.dispatch(action);
    const state = snapshot();
    Object.assign(state.runtime, { version: '1.5.0', target: 'windows-x86_64', bytes: 81664439 });
    if (state.runtime.state === 'ready') state.runtime.disk = 162563160;
    return state;
  };
  render(<PluginsRow />);
  await click('管理');
  await screen.findByText('还没有安装插件');
  expect(screen.queryByText(/Bun/)).toBeNull();
  expect(screen.queryByText('开发者工具')).toBeNull();
  expect(button('插件运行环境 已就绪').getAttribute('aria-expanded')).toBe('false');
  await click('插件运行环境 已就绪');
  expect(screen.getByText(/Bun 1.5.0 · Windows x64 · 已占用 155.0 MiB/)).toBeTruthy();
  expect(screen.queryByText(/77.9 MiB/)).toBeNull();
  button('修复').focus();
  await click('修复');
  expect(screen.getByRole('status').textContent).toContain('重新下载 77.9 MiB 的 Bun 安装包');
  expect(document.activeElement).toBe(button('取消'));
  expect(actions.some(a => a.action === 'repair')).toBe(false);
  await click('取消');
  expect(document.activeElement).toBe(button('修复'));
  expect(actions.some(a => a.action === 'repair')).toBe(false);
  button('清理运行环境').focus();
  await click('清理运行环境');
  expect(document.activeElement).toBe(button('取消'));
  await click('取消');
  expect(document.activeElement).toBe(button('清理运行环境'));
  expect(actions.some(a => a.action === 'clean')).toBe(false);
  await click('清理运行环境');
  await click('确认清理');
  expect(await screen.findByText(/下载 77.9 MiB/)).toBeTruthy();
  await click('准备运行环境');
  await screen.findByText('已就绪');
  expect(actions.filter(a => a.action === 'repair')).toHaveLength(1);
});

it('keeps progress visible without opening details and offers repair after failure', async () => {
  let state: api.Snapshot['runtime']['state'] = 'preparing';
  dispatch = action => {
    if (action.action !== 'snapshot') return demo.dispatch(action);
    const data = snapshot();
    Object.assign(data.runtime, { state, downloaded: 1048576, bytes: 2097152 });
    return data;
  };
  render(<PluginsRow />);
  await click('管理');
  expect((await screen.findByRole<HTMLProgressElement>('progressbar')).position).toBe(0.5);
  expect(screen.queryByText(/Bun/)).toBeNull();
  await click('插件运行环境 正在准备');
  expect(screen.queryByText('修复')).toBeNull();
  expect(screen.getAllByText(/2.0 MiB/)).toHaveLength(1);
  state = 'failed';
  act(publish);
  await screen.findByText('修复');
  expect(screen.queryByRole('progressbar')).toBeNull();
  expect(screen.getByRole('alert').textContent).toContain('修复 Bun');
});

it('keeps release diagnostics available without exposing directory loading', async () => {
  const diagnostics = [{ id, version: '1.0.0', phase: 'load', elapsed_ms: 12 }];
  dispatch = a => a.action === 'snapshot' ? { ...snapshot(), diagnostics } : demo.dispatch(a);
  render(<PluginsRow />);
  await click('管理');
  await click('插件运行环境 按需下载');
  await click('诊断');
  expect(screen.getByText(/load · 12 ms/)).toBeTruthy();
  expect(screen.queryByText('选择目录')).toBeNull();
});

it('groups loading and diagnostics behind the debug-only tools button', async () => {
  dispatch = a => a.action === 'snapshot' ? { ...snapshot(), development: true } : demo.dispatch(a);
  render(<PluginsRow />);
  await click('管理');
  await screen.findByText('开发者工具');
  expect(screen.queryByText('选择目录')).toBeNull();
  await click('开发者工具');
  expect(screen.getByText('暂无诊断记录')).toBeTruthy();
  expect(screen.queryByText('插件运行环境')).toBeNull();
  await click('选择目录');
  await screen.findByText('信任并安装');
  expect(client.tauriInvoke).toHaveBeenCalledWith('plugin_preview', { development: true });
  await click('取消');
  expect(await screen.findByText('从 ZIP 安装')).toBeTruthy();
});

it('dismisses a pending runtime confirmation on another operation, including a cancelled picker', async () => {
  seed();
  demo.dispatch({ action: 'repair', request: 'fixture' });
  render(<PluginsRow />);
  await click('管理');
  await click('插件运行环境 已就绪');
  await click('清理运行环境');
  await togglePlugin(true);
  await screen.findByRole('switch', { checked: false });
  expect(screen.queryByText('确认清理')).toBeNull();
  await click('修复');
  vi.spyOn(api, 'choosePlugin').mockResolvedValueOnce(null);
  await click('从 ZIP 安装');
  await screen.findByText('修复');
  expect(screen.queryByText('确认修复')).toBeNull();
  expect(actions.some(a => a.action === 'clean' || a.action === 'repair')).toBe(false);
});

it.each([
  ['download', '下载失败'], ['io', '磁盘空间'], ['integrity', '完整性校验失败'], ['host', '启动失败'],
])('reports %s once in the footer when both the repair and the snapshot fail', async (error, message) => {
  demo.dispatch({ action: 'repair', request: 'fixture' });
  const failure = deferred<void>();
  let failed = false;
  dispatch = async action => {
    if (action.action === 'repair') {
      await failure.promise;
      throw error;
    }
    const data = snapshot();
    if (failed) Object.assign(data.runtime, { state: 'failed', error });
    return data;
  };
  render(<PluginsRow />);
  await click('管理');
  await click('插件运行环境 已就绪');
  await click('修复');
  await click('确认修复');
  expect(actions.filter(a => a.action === 'repair')).toHaveLength(1);
  failed = true;
  act(publish);
  await screen.findByText('准备失败');
  await act(async () => failure.resolve());
  await screen.findByText('修复');
  const alert = screen.getByRole('alert');
  expect(alert.closest('.plugin-runtime')).toBeTruthy();
  expect(alert.textContent).toContain(message);
  expect(alert.textContent).toContain(error);
  await click('关闭');
  await click('管理');
  await click('插件运行环境 准备失败');
  expect(screen.getByRole('alert').textContent).toContain(message);
});

it.each([
  ['Timeout', '运行超时'], ['Load', '加载失败'], ['Execution', '执行失败'],
  ['Integrity', '完整性校验失败'], ['InvalidPackage', '插件包无效'],
])('shows the persisted %s pause reason even without developer diagnostics', async (reason, expected) => {
  seed();
  dispatch = () => {
    const state = snapshot();
    state.plugins[id].paused = reason;
    return state;
  };
  render(<PluginsRow />);
  await click('管理');
  await screen.findByText('已暂停 · ' + expected);
  expect(button('恢复')).toBeTruthy();
  expect(screen.queryByText('开发者工具')).toBeNull();
  expect(screen.queryByRole('switch')).toBeNull();
});

it('opens v2 settings from a command, keeps duplicate labels distinct and sends only stable values', async () => {
  seed();
  const state = snapshot();
  const p = state.plugins[id];
  Object.assign(p.package.manifest, {
    api: 2, requires: ['content.readme', 'result.text', 'network.loopback', 'settings.dynamic'],
    permissions: { content: ['readme'], network: [], services: [{ kind: 'loopback', service: 'sample', host: '127.0.0.1' }] },
    settings: [
      { id: 'route', title: '路由', kind: 'dynamic', required: true, default: '', options: [] },
      { id: 'compact', title: '紧凑', kind: 'boolean', default: 'false', options: [] },
    ],
  });
  p.settings = { compact: 'false' };
  p.needs_configuration = ['route'];
  dispatch = a => {
    if (a.action === 'snapshot') return state;
    if (a.action === 'options') return [{ label: '同名', value: 'group/A' }, { label: '同名', value: 'group/B' }];
    return null;
  };
  render(<PluginCommands {...source} />);
  await click(command);
  expect((await screen.findByRole<HTMLSelectElement>('combobox')).value).toBe('');
  expect(screen.getByText(/sample · 127.0.0.1/)).toBeTruthy();
  expect(actions.some(a => ['authorize', 'run', 'options'].includes(a.action))).toBe(false);
  await click('读取选项');
  await screen.findByRole('option', { name: '同名 · group/B' });
  const routes = screen.getByRole<HTMLSelectElement>('combobox');
  expect(routes.value).toBe('');
  fireEvent.change(routes, { target: { value: 'group/B' } });
  fireEvent.click(screen.getByRole('switch', { name: '紧凑' }));
  await click('保存');
  expect(actions).toContainEqual({ action: 'configure', id, settings: { route: 'group/B', compact: 'true' } });
});

it('renders trusted names and nulls in a native table with inert values and a copy action', async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } });
  seed();
  dispatch = a => a.action === 'run' ? {
    type: 'table', columns: [{ key: 'version', title: 'Version' }],
    rows: [{ ref: 'a', name: '甲', cells: { version: '<img src=x>\n"\t' } }, { ref: 'b', name: '乙', cells: { version: null } }],
  } : demo.dispatch(a);
  render(<PluginCommands {...source} />);
  await click(command);
  await click('允许并运行');
  const table = await screen.findByRole('table');
  expect(table.textContent).toContain('暂无数据');
  expect(table.textContent).toContain('甲<img src=x>');
  expect(table.querySelector('img,a,script')).toBeNull();
  await click('复制');
  expect(writeText).toHaveBeenCalledWith('应用\tVersion\n甲\t"<img src=x>\n""\t"\n乙\t暂无数据');
  expect(screen.getByText(/插件生成/)).toBeTruthy();
  await click('返回');
  expect(screen.queryByRole('dialog')).toBeNull();
});

it('can clear an unavailable optional dynamic setting after an empty response', async () => {
  seed();
  const state = snapshot();
  const p = state.plugins[id];
  p.package.manifest.api = 2;
  p.needs_configuration = ['format'];
  dispatch = a => a.action === 'snapshot' ? state : a.action === 'options' ? [] : null;
  render(<PluginsRow />);
  await click('管理');
  await click('设置 · 示例插件');
  await click('读取选项');
  expect(await screen.findByText('暂无可用选项')).toBeTruthy();
  await click('清除选择');
  await click('保存');
  expect(actions).toContainEqual({ action: 'configure', id, settings: {} });
});

it('shares derived v1 capabilities and reports a busy queue once', async () => {
  seed();
  const state = snapshot();
  const p = state.plugins[id];
  p.package.capabilities = ['content.readme', 'network.https', 'result.markdown', 'result.text', 'settings.dynamic'];
  p.package.manifest.permissions.network = ['https://example.org'];
  dispatch = a => {
    if (a.action === 'snapshot') return state;
    if (a.action === 'options') throw 'busy';
    return demo.dispatch(a);
  };
  render(<PluginsRow />);
  await click('管理');
  await click('设置 · 示例插件');
  await click('插件详情');
  expect(await screen.findByText(/network.https/)).toBeTruthy();
  await click('读取选项');
  expect((await screen.findByRole('alert')).textContent).toContain('插件任务繁忙');
});

it('keeps identity and editable controls visible while secondary package details are collapsed', async () => {
  seed();
  render(<PluginsRow />);
  await click('管理');
  await click('设置 · 示例插件');
  expect(await screen.findByRole('heading', { name: '示例插件' })).toBeTruthy();
  expect(screen.getByRole('dialog').classList.contains('modal-fill-height')).toBe(false);
  expect(screen.queryByText(/SHA-256/)).toBeNull();
  expect(screen.queryByRole('button', { name: '撤销授权' })).toBeNull();
  expect(screen.getByRole('combobox', { name: '格式' })).toBeTruthy();
  await click('插件详情');
  expect(screen.getByText(/SHA-256/)).toBeTruthy();
  expect(actions.some(a => ['run','options'].includes(a.action))).toBe(false);
});

it('discovers both official packages offline, guides first configuration and keeps one row per ID', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  render(<><PluginsRow /><PluginCommands {...source} /></>);
  await click('管理');
  expect((await screen.findByRole('tab', { name: '发现' })).getAttribute('aria-selected')).toBe('true');
  expect(screen.getAllByText('官方')).toHaveLength(2);
  expect(screen.getAllByText(/Magpie/i).length).toBeGreaterThan(0);
  expect(snapshot().runtime.state).toBe('missing');
  expect(actions.every(a => a.action === 'snapshot')).toBe(true);
  await click('安装 · 基础翻译');
  const disclosure = await screen.findByLabelText('数据访问');
  expect(disclosure.textContent).toContain('127.0.0.1');
  expect(disclosure.textContent).toContain('更新日志');
  expect(disclosure.textContent).not.toContain('SHA-256');
  expect(screen.getByLabelText('插件详情').textContent).toContain('SHA-256');
  expect((await screen.findByRole<HTMLInputElement>('checkbox')).checked).toBe(false);
  fireEvent.click(screen.getByRole('checkbox'));
  await click('信任并安装');
  const select = await screen.findByRole<HTMLSelectElement>('combobox', { name: '模型或路由组' });
  expect(select.value).toBe('');
  expect(button('保存').disabled).toBe(true);
  expect(snapshot().runtime.state).toBe('missing');
  expect(actions.some(a => ['authorize', 'run', 'options'].includes(a.action))).toBe(false);
  await click('读取选项');
  await screen.findByRole('option', { name: 'Demo · demo/B' });
  fireEvent.change(select, { target: { value: 'demo/B' } });
  await click('保存');
  const library = await screen.findByRole('tab', { name: /已安装/ });
  expect(library.querySelector('.count-badge')?.textContent).toBe('1');
  expect(library.getAttribute('aria-selected')).toBe('true');
  fireEvent.click(screen.getByRole('tab', { name: '发现' }));
  expect(screen.getAllByText('基础翻译')).toHaveLength(1);
  expect(screen.queryByRole('button', { name: '安装 · 基础翻译' })).toBeNull();
  await click('安装 · 要点提炼');
  await click('信任并安装');
  const toggle = await screen.findByRole('switch', { name: '要点提炼', checked: false });
  fireEvent.click(toggle);
  expect((await screen.findByRole<HTMLSelectElement>('combobox', { name: '模型或路由组' })).value).toBe('');
  await click('卸载');
  await click('确认');
  fireEvent.click(await screen.findByRole('tab', { name: '发现' }));
  expect(await screen.findByRole('button', { name: '安装 · 要点提炼' })).toBeTruthy();
  expect(snapshot().plugins[demoOffers[0].package.manifest.id].settings.model).toBe('demo/B');
});

it('localizes the package purpose and enum labels while keeping stable setting values', async () => {
  await i18n.changeLanguage('en-US');
  demo = createPluginDemo(undefined, demoOffers);
  render(<PluginsRow />);
  await click('Manage');
  await click('Install · Translate');
  expect(await screen.findByText(/Translate the selected text via local Magpie/)).toBeTruthy();
  fireEvent.click(screen.getByRole('checkbox'));
  await click(i18n.t('plugins.trust'));
  const target = await screen.findByRole<HTMLSelectElement>('combobox', { name: 'Target language' });
  expect(target.selectedOptions[0].textContent).toBe('Follow app language');
  expect(target.value).toBe('auto');
  fireEvent.change(target, { target: { value: 'zh-CN' } });
  expect(target.selectedOptions[0].textContent).toBe('Simplified Chinese');
  await click('Load options');
  await screen.findByRole('option', { name: 'Demo · demo/B' });
  fireEvent.change(screen.getByRole('combobox', { name: 'Model or route group' }), { target: { value: 'demo/B' } });
  await click('Save');
  expect(actions.find(a => a.action === 'configure')).toMatchObject({ settings: { target: 'zh-CN', model: 'demo/B' } });
});

it('keeps the library height stable and waits for the committed installation before guiding setup', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  let other: api.Snapshot | undefined;
  dispatch = a => {
    if (a.action === 'install') {
      demo.dispatch({ action: 'repair', request: 'other-change' });
      other = snapshot();
    }
    if (a.action === 'snapshot' && other) return other;
    return demo.dispatch(a);
  };
  render(<PluginsRow />);
  await click('管理');
  await click('安装 · 基础翻译');
  fireEvent.click(await screen.findByRole('checkbox'));
  await click('信任并安装');
  await screen.findByText(i18n.t('plugins.empty'));
  expect(screen.queryByRole('combobox')).toBeNull();
  other = undefined;
  await act(async () => publish());
  expect(await screen.findByRole('combobox', { name: '模型或路由组' })).toBeTruthy();
  await click('返回');
  expect(screen.getByRole('dialog').classList.contains('modal-fill-height')).toBe(true);
  fireEvent.click(screen.getByRole('tab', { name: '发现' }));
  expect(screen.getByRole('dialog').classList.contains('modal-fill-height')).toBe(true);
});

it('directs a damaged bundled resource to client repair, never Bun repair', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  dispatch = a => {
    if (a.action === 'bundled') throw 'bundle';
    return demo.dispatch(a);
  };
  render(<PluginsRow />);
  await click('管理');
  await click('安装 · 基础翻译');
  const alert = await screen.findByRole('alert');
  expect(alert.textContent).toContain(i18n.t('plugins.bundle_error'));
  expect(alert.textContent).not.toContain('Bun');
});

it('shows an invalid command input without claiming the package is broken', async () => {
  seed();
  dispatch = a => {
    if (a.action === 'run') throw 'invalid_input';
    return demo.dispatch(a);
  };
  render(<PluginCommands {...source} />);
  await click(command);
  await click('允许并运行');
  const alert = await screen.findByRole('alert');
  expect(alert.textContent).toContain(i18n.t('plugins.invalid_input'));
  expect(alert.textContent).not.toContain(i18n.t('plugins.invalid'));
  expect(button('重试')).toBeTruthy();
});
