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
import { InstallReview } from './UpgradeReview';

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
    if (!['snapshot', 'authorize', 'cancel', 'probe_models'].includes(a.action)) publish();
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

it('discloses the selected provider and model and rejects a permit after it changes', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  function install(id: string) {
    const preview = demo.dispatch({ action: 'bundled', name: id }) as api.Preview;
    demo.dispatch({ action: 'install', token: preview.token, enable: true });
  }
  install('dev.yezi.translate');
  expect(snapshot().plugins['dev.yezi.translate'].provider_missing).toBe(true);
  install('dev.yezi.magpie');
  const setModel = (model: string) => demo.dispatch({ action: 'configure', id: 'dev.yezi.magpie', settings: { model } });
  setModel('demo/A');
  render(<PluginCommands {...source} />);
  await click('基础翻译 · 翻译 README');
  expect(await screen.findByText('Magpie')).toBeTruthy();
  expect(screen.getByText(/模型或路由组 · demo\/A/)).toBeTruthy();
  expect(screen.getByText(/127\.0\.0\.1/)).toBeTruthy();
  expect(actions.some(a => a.action === 'run')).toBe(false);
  setModel('demo/B');
  await click('允许并运行');
  expect(await screen.findByRole('alert')).toBeTruthy();
  expect(screen.queryByText('Demo · test/repo')).toBeNull();
});

it('discovers four official packages offline, guides first configuration and keeps one row per ID', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  render(<><PluginsRow /><PluginCommands {...source} /></>);
  await click('管理');
  expect((await screen.findByRole('tab', { name: '发现' })).getAttribute('aria-selected')).toBe('true');
  expect(screen.getAllByText('官方')).toHaveLength(4);
  expect(screen.getAllByText(/Magpie/i).length).toBeGreaterThan(0);
  expect(snapshot().runtime.state).toBe('missing');
  expect(actions.every(a => a.action === 'snapshot')).toBe(true);
  await click('安装 · Magpie');
  const disclosure = await screen.findByLabelText('数据访问');
  expect(disclosure.textContent).toContain('127.0.0.1');
  expect(disclosure.textContent).toContain('ai.chat');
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
  expect(screen.getAllByText('Magpie')).toHaveLength(1);
  expect(screen.queryByRole('button', { name: '安装 · Magpie' })).toBeNull();
  await click('安装 · 要点提炼');
  await click('信任并安装');
  const toggle = await screen.findByRole('switch', { name: '要点提炼', checked: false });
  fireEvent.click(toggle);
  await click('设置 · 要点提炼');
  expect(await screen.findByRole('combobox', { name: 'AI 对话提供方' })).toBeTruthy();
  await click('卸载');
  await click('确认');
  fireEvent.click(await screen.findByRole('tab', { name: '发现' }));
  expect(await screen.findByRole('button', { name: '安装 · 要点提炼' })).toBeTruthy();
  expect(snapshot().plugins[demoOffers[2].package.manifest.id].settings.model).toBe('demo/B');
});

it('localizes the package purpose and enum labels while keeping stable setting values', async () => {
  await i18n.changeLanguage('en-US');
  demo = createPluginDemo(undefined, demoOffers);
  render(<PluginsRow />);
  await click('Manage');
  await click('Install · Translate');
  expect(await screen.findByText(/Translate READMEs and release notes/)).toBeTruthy();
  fireEvent.click(screen.getByRole('checkbox'));
  await click(i18n.t('plugins.trust'));
  await click('Settings · Translate');
  const target = await screen.findByRole<HTMLSelectElement>('combobox', { name: 'Target language' });
  expect(target.selectedOptions[0].textContent).toBe('Follow app language');
  expect(target.value).toBe('auto');
  fireEvent.change(target, { target: { value: 'zh-CN' } });
  expect(target.selectedOptions[0].textContent).toBe('Simplified Chinese');
  expect(screen.queryByRole('combobox', { name: 'Model or route group' })).toBeNull();
  await click('Save');
  expect(actions.find(a => a.action === 'configure')).toMatchObject({ settings: { target: 'zh-CN' } });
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
  await click('安装 · Magpie');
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

it('explains the command, changed selection cap and extra fields before upgrade approval', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  const candidate = structuredClone(demoOffers[0].package);
  const row = candidate.manifest;
  const selection = (max: number, fields: api.Field[]): api.Package['manifest']['commands'] => [{
    id: 'compare', location: 'app.detail.actions', title: '对比',
    input: { kind: 'catalog.selection', min: 2, max, fields }, result: 'table',
  }];
  row.commands = selection(4, ['license', 'platforms']);
  const previous = structuredClone(candidate);
  previous.manifest.commands = selection(2, ['license']);
  dispatch = action => action.action === 'bundled'
    ? { id: row.id, token: 'review', package: candidate, settings: {},
        current: { package: previous, enabled: true, generation: 'before', grants: [], settings: {} },
        changes: ['selection_range', 'selection_fields'] }
    : demo.dispatch(action);
  render(<PluginsRow />);
  await click('管理');
  await click('安装 · 基础翻译');
  const summary = await screen.findByLabelText('权限变化');
  expect(summary.textContent).toContain('选择数量');
  expect(summary.textContent).toContain('读取字段');
  expect(summary.textContent).toContain('2 → 2–4');
  expect(summary.textContent).toContain('许可证 → 许可证、已知支持平台');
  const facts = screen.getAllByLabelText('数据访问');
  expect(facts[1].textContent).toContain('共选 2 款');
  expect(facts[0].textContent).toContain('共选 2 至 4 款');
  expect(facts[0].textContent).toContain('应用详情');
  expect(facts[0].textContent).toContain('表格');
  expect(facts[0].textContent).toContain('平台');
  expect(actions.some(a => a.action === 'install')).toBe(false);
});

it('filters offline offers locally and a late search cannot replace a different selection', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  const late = deferred<api.Snapshot>();
  dispatch = a => a.action === 'discover' && a.query === 'translate' ? late.promise : demo.dispatch(a);
  render(<PluginsRow />);
  await click('管理');
  const search = await screen.findByRole('textbox', { name: '搜索插件或发布者' });
  expect(screen.queryByRole('button', { name: '刷新市场' })).toBeNull();
  fireEvent.change(search, { target: { value: 'translate' } });
  await waitFor(() => expect(actions).toContainEqual({ action: 'discover', query: 'translate' }));
  fireEvent.change(search, { target: { value: 'YeZi  digest' } });
  await click('安装 · 要点提炼');
  await act(async () => late.resolve(snapshot()));
  expect(screen.queryByText('基础翻译')).toBeNull();
  expect(screen.getByText('要点提炼')).toBeTruthy();
  expect(actions.some(a => ['download', 'refresh_market', 'run', 'install'].includes(a.action))).toBe(false);
});

function signedSnapshot(): api.Snapshot {
  const data = snapshot();
  const old = structuredClone(demoOffers[0]);
  const latest = structuredClone(demoOffers[0]);
  latest.package.source = 'market';
  latest.package.manifest.version = '1.1.0';
  latest.package.digest = 'a'.repeat(64);
  latest.action = 'update';
  const key = old.package.manifest.id;
  data.plugins[key] = { generation: 'before', enabled: true, settings: {}, grants: [], package: old.package };
  data.discovery = [latest, structuredClone(demoOffers[1])];
  data.market = {
    state: 'verified', sequence: 1, refreshing: false, verified_at: 1700000000,
    publications: { [key]: { official: true, notes: 'Release notes', app: '>=0.4.2', target: 'windows-x86_64', bytes: 800 } },
    reviews: [], downloads: {}, installed: {}, rollback: {}, notices: {
      'example.another': { name: '未知能力', name_en: 'New capability', publisher: 'Example Studio', version: '2.1.0',
        reason: 'unsupported_capability', api: 2, requires: ['asset.write'] },
    },
  };
  return data;
}

it('shows signed updates, cancels a download and discards its late preview after opening settings', async () => {
  const data = signedSnapshot();
  const key = data.discovery[0].package.manifest.id;
  const late = deferred<api.Preview>();
  dispatch = action => {
    if (action.action === 'snapshot') return structuredClone(data);
    if (action.action === 'download') {
      data.market.downloads[key] = { request: action.request, received: 200, total: 800 };
      data.revision++;
      publish();
      return late.promise;
    }
    if (action.action === 'cancel') {
      delete data.market.downloads[key];
      data.revision++;
      publish();
      return;
    }
    if (action.action === 'refresh_market') return;
    throw Error('Unexpected ' + action.action);
  };
  render(<PluginsRow />);
  await click('管理');
  expect(await screen.findByText('未知能力')).toBeTruthy();
  expect(screen.getByText(/Example Studio/)).toBeTruthy();
  expect(screen.getByText(/asset\.write/)).toBeTruthy();
  expect(screen.getByText(/已验证/)).toBeTruthy();
  expect(screen.getByText(/2023/)).toBeTruthy();
  await click('刷新市场');
  expect(actions.some(a => a.action === 'refresh_market')).toBe(true);
  const tab = await screen.findByRole('tab', { name: /可更新/ });
  expect(tab.querySelector('.count-badge')?.textContent).toBe('1');
  fireEvent.click(tab);
  expect(screen.queryByText('要点提炼')).toBeNull();
  expect(screen.getByText('Release notes')).toBeTruthy();
  await click('更新 · 基础翻译');
  const request = actions.find(a => a.action === 'download')!;
  expect(request).toMatchObject({ id: key, digest: 'a'.repeat(64) });
  expect((await screen.findByRole<HTMLProgressElement>('progressbar')).position).toBe(.25);
  await click('取消下载');
  expect(actions).toContainEqual({ action: 'cancel', request: request.request });
  fireEvent.click(screen.getByRole('tab', { name: /已安装/ }));
  await click('设置 · 基础翻译');
  await act(async () => late.resolve({ id: key, token: 'late', package: data.discovery[0].package, settings: {} }));
  expect(screen.queryByText('信任并安装')).toBeNull();
  expect(button('卸载')).toBeTruthy();
});

it.each(['expired', 'offline', 'history'] as const)('keeps installed management available during %s', async state => {
  const data = signedSnapshot();
  data.market.state = state;
  data.discovery = [];
  const key = demoOffers[0].package.manifest.id;
  data.plugins[key].enabled = false;
  data.plugins[key].paused = 'Revoked';
  data.market.installed[key] = { reason: 'revoked', blocked: true };
  dispatch = () => data;
  render(<PluginsRow />);
  await click('管理');
  await screen.findByText(new RegExp(state === 'expired' ? '快照已过期' : state === 'offline' ? '市场暂不可用' : '信任记录损坏'));
  fireEvent.click(screen.getByRole('tab', { name: /已安装/ }));
  expect(screen.getByText(/已撤销/)).toBeTruthy();
  expect(screen.queryByRole('button', { name: /恢复运行/ })).toBeNull();
  await click('设置 · 基础翻译');
  expect(button('卸载')).toBeTruthy();
  expect(actions.every(a => a.action === 'snapshot')).toBe(true);
});

it.each([
  ['download', '插件下载失败'], ['timeout', '插件下载失败'], ['integrity', '无法验证该插件'], ['signature', '签名验证失败'],
  ['delisted', '已下架，无法继续安装'],
] as const)('explains market %s independently of runtime repair', async (reason, expected) => {
  const data = signedSnapshot();
  dispatch = action => {
    if (action.action === 'download') throw reason;
    if (action.action === 'snapshot') return data;
    throw Error(action.action);
  };
  render(<PluginsRow />);
  await click('管理');
  await click('更新 · 基础翻译');
  expect((await screen.findByRole('alert')).textContent).toContain(expected);
  expect(screen.queryByText(/修复 Bun/)).toBeNull();
});

it('withdraws the install action when an open upgrade loses its signed review', async () => {
  const data = signedSnapshot();
  const pkg = data.discovery[0].package;
  const key = pkg.manifest.id;
  dispatch = action => {
    if (action.action === 'snapshot') return structuredClone(data);
    if (action.action === 'download') {
      data.market.reviews = [action.request];
      data.revision++;
      return { id: key, token: 'upgrade', package: pkg, current: data.plugins[key], changes: [], settings: {} };
    }
  };
  render(<PluginsRow />);
  await click('管理');
  await click('更新 · 基础翻译');
  await waitFor(() => expect(button('信任并替换').disabled).toBe(false));
  const warning = screen.getByText(/以当前用户权限运行/);
  const firstCard = document.querySelector('.plugin-disclosure')!;
  expect(warning.compareDocumentPosition(firstCard) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  await act(async () => {
    Object.assign(data.market, { reviews: [], state: 'expired' });
    data.revision++;
    publish();
  });
  expect(screen.queryByRole('button', { name: '信任并替换' })).toBeNull();
  expect(screen.getByText(/预览已失效/)).toBeTruthy();
  expect(actions.some(a => a.action === 'install')).toBe(false);
});

it('keeps search counts aligned with the visible list and withholds badges while searching or on error', async () => {
  const data = signedSnapshot();
  const result = deferred<api.Snapshot>();
  dispatch = action => {
    if (action.action === 'snapshot') return data;
    if (action.action === 'discover' && action.query === 'none') return result.promise;
    throw 'invalid_input';
  };
  render(<PluginsRow />);
  await click('管理');
  const search = await screen.findByRole('textbox', { name: '搜索插件或发布者' });
  function counts() {
    return ['已安装', '可更新'].map(name => screen.getByRole('tab', { name: new RegExp(name) })
      .querySelector('.count-badge')?.textContent);
  }
  expect(counts()).toEqual(['1', '1']);
  fireEvent.change(search, { target: { value: 'none' } });
  expect(counts()).toEqual([undefined, undefined]);
  await act(async () => result.resolve({ ...data, plugins: {}, discovery: [], market: { ...data.market, notices: {} } }));
  await screen.findByText('没有匹配的插件');
  expect(counts()).toEqual(['0', '0']);
  fireEvent.change(search, { target: { value: 'invalid' } });
  await screen.findByText(/无法读取本地插件列表/);
  expect(counts()).toEqual([undefined, undefined]);
});

it('explains a blocked higher release beside the compatible offer without duplicating the plugin', async () => {
  const data = signedSnapshot();
  const id = data.discovery[0].package.manifest.id;
  data.market.notices[id] = { ...data.market.notices['example.another'], api: 3, version: '2.5.0',
    requires: ['library.personal'], reason: 'unsupported_api', target: 'linux-x86_64', app: '>=17.0.0' };
  dispatch = () => data;
  render(<PluginsRow />);
  await click('管理');
  const card = await screen.findByRole('article', { name: '基础翻译' });
  for (const word of ['>=0.4.2', '2.5.0', 'API v3', '>=17.0.0', 'linux-x86_64', 'library.personal']) {
    expect(card.textContent).toContain(word);
  }
  expect(button('更新 · 基础翻译')).toBeTruthy();
});

it('keeps market replacement explicit through delayed commit, disable, rollback, re-enable and complete removal', async () => {
  const data = signedSnapshot();
  const remote = data.discovery[0];
  const id = remote.package.manifest.id;
  const previous = data.plugins[id];
  const save = deferred<void>();
  dispatch = async a => {
    switch (a.action) {
      case 'snapshot': return structuredClone(data);
      case 'discover': return structuredClone(data);
      case 'download':
        data.market.reviews = [a.request];
        data.revision++;
        return { id, package: remote.package, token: 'reviewed', current: previous, settings: {}, changes: ['source'] };
      case 'install':
        data.market.reviews = [];
        data.revision++;
        publish();
        await save.promise;
        data.plugins[id] = { ...previous, generation: 'new', package: remote.package, previous: previous.package };
        remote.action = 'installed';
        break;
      case 'enable':
        data.plugins[id].enabled = a.enabled;
        break;
      case 'rollback':
        data.plugins[id] = { ...previous, enabled: false, generation: 'rollback', previous: remote.package };
        remote.action = 'update';
        break;
      case 'remove':
        delete data.plugins[id];
        remote.action = 'install';
        break;
      default: throw Error('Unexpected ' + a.action);
    }
    data.revision++;
  };
  render(<PluginsRow />);
  await click('管理');
  await click('更新 · 基础翻译');
  await screen.findByText('所选版本');
  expect(actions.some(a => a.action === 'install')).toBe(false);
  await click('信任并替换');
  await waitFor(() => expect(button('返回').disabled).toBe(true));
  expect(screen.queryByRole('button', { name: '取消' })).toBeNull();
  fireEvent.keyDown(document, { key: 'Escape' });
  expect(screen.getByRole('dialog')).toBeTruthy();
  expect(actions.filter(a => a.action === 'install')).toEqual([{ action: 'install', token: 'reviewed', enable: false }]);
  await act(async () => save.resolve());
  fireEvent.click(await screen.findByRole('switch', { name: '基础翻译', checked: true }));
  await screen.findByRole('switch', { name: '基础翻译', checked: false });
  await click('设置 · 基础翻译');
  await click('回退');
  expect(actions.some(a => a.action === 'rollback')).toBe(false);
  await click('确认');
  const toggle = await screen.findByRole('switch', { name: '基础翻译', checked: false });
  const search = screen.getByRole('textbox', { name: '搜索插件或发布者' });
  fireEvent.change(search, { target: { value: 'YeZi' } });
  await waitFor(() => expect(toggle.isConnected).toBe(false));
  fireEvent.click(await screen.findByRole('switch', { name: '基础翻译', checked: false }));
  await screen.findByRole('switch', { name: '基础翻译', checked: true });
  expect(search).toHaveProperty('value', '');
  await click('设置 · 基础翻译');
  await click('卸载');
  fireEvent.click(screen.getByRole('checkbox'));
  await click('确认');
  await screen.findByText('还没有安装插件');
  expect(actions.filter(a => ['enable', 'rollback', 'remove'].includes(a.action))).toEqual([
    { action: 'enable', id, enabled: false }, { action: 'rollback', id },
    { action: 'enable', id, enabled: true }, { action: 'remove', id, purge: true },
  ]);
  expect(actions.some(a => ['run', 'authorize', 'options', 'cancel'].includes(a.action))).toBe(false);
});

it('withdraws an open rollback when only the previous release is revoked', async () => {
  const data = signedSnapshot();
  const { package: pkg } = data.discovery[0];
  const id = pkg.manifest.id;
  const plugin = data.plugins[id];
  plugin.previous = plugin.package;
  plugin.package = pkg;
  data.discovery[0].action = 'installed';
  dispatch = () => structuredClone(data);
  render(<PluginsRow />);
  await click('管理');
  await click('管理 · 基础翻译');
  await click('回退');
  expect(button('确认')).toBeTruthy();
  await act(async () => {
    data.market.rollback[id] = 'revoked';
    data.revision++;
    publish();
  });
  expect(screen.queryByRole('button', { name: '确认' })).toBeNull();
  expect(screen.queryByRole('button', { name: '回退' })).toBeNull();
  expect(screen.getByText(/旧版已撤销/)).toBeTruthy();
  expect(button('卸载')).toBeTruthy();
  expect(actions.some(a => a.action === 'rollback')).toBe(false);
});

async function openDirectSettings() {
  demo = createPluginDemo(undefined, demoOffers);
  render(<PluginsRow />);
  await click('管理');
  await click('安装 · OpenAI 兼容服务');
  fireEvent.click(await screen.findByRole('checkbox'));
  await click('信任并安装');
  return screen.findByLabelText<HTMLInputElement>('API 密钥');
}

it.each([false, true])('retains a replacement key on failed save with prior key %s', async saved => {
  let key = await openDirectSettings();
  if (saved) {
    fireEvent.change(key, { target: { value: 'fixture-original' } });
    fireEvent.change(screen.getByLabelText('模型 ID'), { target: { value: 'first' } });
    await click('保存');
    await click('设置 · OpenAI 兼容服务');
    key = await screen.findByLabelText<HTMLInputElement>('API 密钥');
  }
  const model = screen.getByLabelText('模型 ID');
  fireEvent.change(key, { target: { value: 'fixture-replacement' } });
  fireEvent.change(model, { target: { value: 'm'.repeat(1025) } });
  dispatch = a => {
    if (a.action === 'configure_endpoint' && a.settings.model.length > 1024) throw 'invalid_setting';
    return demo.dispatch(a);
  };
  await click('保存');
  await screen.findByRole('alert');
  expect(key.value).toBe('fixture-replacement');
  fireEvent.change(model, { target: { value: 'corrected' } });
  await click('测试连接并获取模型');
  await screen.findByLabelText('可用模型');
  expect(actions.find(a => a.action === 'probe_models')?.apiKey).toBe('fixture-replacement');
  await click('保存');
  await waitFor(() => expect(snapshot().plugins['dev.yezi.openai'].settings.model).toBe('corrected'));
  expect(actions.filter(a => a.action === 'configure_endpoint').slice(-1)[0]?.apiKey).toBe('fixture-replacement');
});

it('discards the replacement on clear, keeps the saved key when unchecked and cancels a pending probe on save', async () => {
  const key = await openDirectSettings();
  fireEvent.change(key, { target: { value: 'fixture-original' } });
  fireEvent.change(screen.getByLabelText('模型 ID'), { target: { value: 'first' } });
  await click('保存');
  await click('设置 · OpenAI 兼容服务');
  const input = await screen.findByLabelText<HTMLInputElement>('API 密钥');
  fireEvent.change(input, { target: { value: 'fixture-replacement' } });
  const clear = screen.getByRole('switch', { name: '清除已保存的密钥' });
  fireEvent.click(clear);
  fireEvent.click(clear);
  expect(input.value).toBe('');
  const pending = deferred<api.Choice[]>();
  dispatch = a => a.action === 'probe_models' ? pending.promise : demo.dispatch(a);
  await click('测试连接并获取模型');
  await screen.findByText('正在测试连接…');
  fireEvent.change(screen.getByLabelText('模型 ID'), { target: { value: 'manual' } });
  await click('保存');
  await waitFor(() => expect(snapshot().plugins['dev.yezi.openai'].settings.model).toBe('manual'));
  expect(actions.filter(a => a.action === 'configure_endpoint').slice(-1)[0]?.apiKey).toBeUndefined();
  expect(actions).toContainEqual({ action: 'cancel', request: actions.find(a => a.action === 'probe_models')?.request });
  await act(async () => pending.resolve(['stale']));
  await click('设置 · OpenAI 兼容服务');
  expect(await screen.findByLabelText('模型 ID')).toHaveProperty('value', 'manual');
  expect(screen.queryByLabelText('可用模型')).toBeNull();
});

it('highlights the new chat dependency separately from command routes', () => {
  const pkg = demoOffers[0].package;
  const previous = structuredClone(pkg);
  previous.manifest.requires = previous.manifest.requires.filter(c => c !== 'ai.chat');
  previous.manifest.version = '1.0.0';
  const current = { package: previous, enabled: true, generation: 'v1', settings: {}, grants: [] };
  render(<InstallReview preview={{ id: pkg.manifest.id, token: 'preview', current,
    package: pkg, settings: {}, changes: ['chat'] }} />);
  const row = screen.getByText('AI 对话（ai.chat）').closest('.plugin-change');
  expect(row?.textContent).toContain(i18n.t('plugins.chat_transfer'));
});

it('offers models for the draft without overwriting a manual ID or saving credentials', async () => {
  const key = await openDirectSettings();
  const model = screen.getByLabelText<HTMLInputElement>('模型 ID');
  const endpoint = screen.getByLabelText('API 地址');
  fireEvent.change(endpoint, { target: { value: 'https://example.org/custom/v1' } });
  fireEvent.change(key, { target: { value: 'draft-key' } });
  fireEvent.change(model, { target: { value: 'manual' } });
  expect(actions.some(a => a.action === 'probe_models')).toBe(false);
  await click('测试连接并获取模型');
  const list = await screen.findByLabelText('可用模型');
  expect(actions.find(a => a.action === 'probe_models')).toMatchObject({
    endpoint: 'https://example.org/custom/v1', apiKey: 'draft-key',
  });
  expect(snapshot().plugins['dev.yezi.openai'].has_api_key).toBeFalsy();
  expect(model.value).toBe('manual');
  fireEvent.change(list, { target: { value: 'demo/fast' } });
  expect(model.value).toBe('demo/fast');
  fireEvent.change(model, { target: { value: 'private/alias' } });
  expect(list).toHaveProperty('value', '');
  fireEvent.change(endpoint, { target: { value: 'https://example.org/v2' } });
  expect(screen.queryByLabelText('可用模型')).toBeNull();
  await click('保存');
  await waitFor(() => expect(snapshot().plugins['dev.yezi.openai'].settings.model).toBe('private/alias'));
});

it('discards delayed model results after key changes and allows manual setup on failure', async () => {
  const key = await openDirectSettings();
  const pending = deferred<api.Choice[]>();
  dispatch = a => a.action === 'probe_models' ? pending.promise : demo.dispatch(a);
  await click('测试连接并获取模型');
  await screen.findByText('正在测试连接…');
  fireEvent.change(key, { target: { value: 'new-key' } });
  await act(async () => pending.resolve([{ value: 'late', label: 'late' }]));
  expect(actions.some(a => a.action === 'cancel')).toBe(true);
  expect(screen.queryByLabelText('可用模型')).toBeNull();
  dispatch = a => {
    if (a.action === 'probe_models') throw 'models_unavailable';
    return demo.dispatch(a);
  };
  await click('测试连接并获取模型');
  await screen.findByText(/服务未提供可用的模型列表/);
  fireEvent.change(screen.getByLabelText('模型 ID'), { target: { value: 'manual' } });
  await click('保存');
  await waitFor(() => expect(snapshot().plugins['dev.yezi.openai'].settings.model).toBe('manual'));
});

it('configures a direct provider with a write-only key and clears it independently of the model', async () => {
  const key = await openDirectSettings();
  expect(key.type).toBe('password');
  expect(button('保存').disabled).toBe(true);
  fireEvent.change(screen.getByLabelText('API 地址'), { target: { value: 'https://example.org/v1' } });
  fireEvent.change(screen.getByLabelText('模型 ID'), { target: { value: 'custom/chat' } });
  fireEvent.change(key, { target: { value: 'fake-key-for-test' } });
  await click('保存');
  const action = actions.find(a => a.action === 'configure_endpoint')!;
  expect(action.apiKey).toBe('fake-key-for-test');
  expect(action.settings).toEqual({ endpoint: 'https://example.org/v1', model: 'custom/chat' });
  expect(JSON.stringify(snapshot())).not.toContain('fake-key-for-test');
  await click('设置 · OpenAI 兼容服务');
  expect((await screen.findByLabelText<HTMLInputElement>('API 密钥')).value).toBe('');
  fireEvent.click(screen.getByRole('switch', { name: '清除已保存的密钥' }));
  await click('保存');
  await waitFor(() => expect(snapshot().plugins['dev.yezi.openai'].has_api_key).toBe(false));
  expect(snapshot().plugins['dev.yezi.openai'].settings.model).toBe('custom/chat');
  expect(actions.some(a => a.action === 'run' || a.action === 'options')).toBe(false);
});
