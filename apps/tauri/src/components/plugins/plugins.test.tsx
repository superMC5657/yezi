import { webcrypto } from 'node:crypto';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import i18n from '../../i18n';
import { createPluginDemo, checkDemoReference, demoOffers } from '../../demo/handlers/runtime';
import { marketSamples } from '../../demo/handlers/pluginCatalog';
import * as client from '../../services/api/client';
import * as api from '../../services/api/plugins';
import { ChangelogDrawer } from '../../views/InstalledView/ChangelogDrawer';
import { AppActionsContext } from '../../app/AppContext';
import { PluginCommands } from './Commands';
import { PluginPage } from './PluginPage';
import { forget } from './useLibrary';
import { InstallReview } from './UpgradeReview';

type Action = api.Action;
const source = { appId: 'test/repo', language: 'zh-CN', kind: 'readme', text: 'secret-marker' } as const;
const id = 'example.preview';
const command = '示例插件 · 示例';
const direct = 'dev.yezi.openai';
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
async function toggle(name: string) {
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>('switch', { name }).disabled).toBe(false));
  fireEvent.click(screen.getByRole('switch', { name }));
}
async function openTab(name: string) {
  fireEvent.click(await screen.findByRole('tab', { name: new RegExp(name) }));
}
/** Text fields save when they lose focus. */
async function fill(label: string, value: string) {
  const field = await screen.findByLabelText<HTMLInputElement>(label);
  await waitFor(() => expect(field.disabled).toBe(false));
  fireEvent.change(field, { target: { value } });
  fireEvent.blur(field);
  return field;
}
const snapshot = () => demo.dispatch({ action: 'snapshot' }) as api.Snapshot;

beforeEach(() => {
  vi.stubGlobal('crypto', webcrypto);
  forget(id);
  forget(direct);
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
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(screen.getByRole('group', { name: command }).contains(document.activeElement)).toBe(true);
  expect(document.activeElement).not.toBe(button('允许并运行'));
  expect(screen.getByRole('status').textContent).toBe('允许 示例插件 读取这篇 README？');
  expect(screen.getByText('没有声明外部服务')).toBeTruthy();
  expect(screen.queryByText(/SHA-256/)).toBeNull();
  await click('详情');
  expect(screen.getByText(/当前账户下所有已核实公开的仓库/)).toBeTruthy();
  expect(screen.getByText(/SHA-256/)).toBeTruthy();
  expect(screen.getByText(/Worker 无法隔离数据/)).toBeTruthy();
  expect(screen.getByText(/Demo · test\/repo · 示例 · README/)).toBeTruthy();
  await click('详情');
  expect(actions.some(a => a.action === 'run')).toBe(false);
  const auth = actions.find(a => a.action === 'authorize')!;
  expect(auth.reference).toEqual({ appId: source.appId, language: source.language, kind: source.kind, digest: expect.stringMatching(/^[0-9a-f]{64}$/) });
  expect(JSON.stringify(vi.mocked(client.tauriInvoke).mock.calls)).not.toContain(source.text);
  fireEvent.change(select, { target: { value: access } });
  expect(!!screen.queryByText(/当前账户下所有已核实公开的仓库/)).toBe(access !== 'once');
  await click('允许并运行');
  expect(await screen.findByText('Demo · test/repo')).toBeTruthy();
  expect(screen.getByRole('status').textContent).toBe('「示例」已完成');
  expect(actions.find(a => a.action === 'run')).toMatchObject({ access });
  await click('收起');
  expect(document.activeElement).toBe(button(command));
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
  render(<><PluginPage /><PluginCommands {...source} /></>);
  await openTab('已安装');
  await click('从文件安装');
  expect(await screen.findByText(/Worker 无法隔离数据/)).toBeTruthy();
  expect(screen.getByRole<HTMLInputElement>('checkbox').checked).toBe(false);
  expect(screen.getByRole('button', { name: '信任并安装' }).closest('.modal-footer')).toBeTruthy();
  expect(actions.every(a => a.action === 'snapshot')).toBe(true);
  await click('信任并安装');
  await togglePlugin(false);
  expect(await screen.findByRole('button', { name: command })).toBeTruthy();
  await click('查看 示例插件');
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
  await waitFor(() => expect(snapshot().plugins[id].settings.format).toBe('Markdown'));
  expect(await screen.findByText('已保存')).toBeTruthy();
  await togglePlugin(true);
  await waitFor(() => expect(screen.queryByRole('button', { name: command })).toBeNull());
  await click('卸载');
  fireEvent.click(screen.getByRole('checkbox'));
  await click('确认');
  expect(await screen.findByText('还没有安装其他插件')).toBeTruthy();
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
  expect(screen.queryByRole('group', { name: command })).toBeNull();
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
  const unsafe = '<script>bad()</script>\n\n<img src="https://invalid.example">\n\n[x](javascript:void(0))';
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
  expect(await screen.findByText('<script>bad()</script>')).toBeTruthy();
  const result = screen.getByRole('group', { name: 'Sample plugin · Preview' });
  expect(result.textContent).toContain('<img src="https://invalid.example">');
  expect(result.querySelector('script,img,a')).toBeNull();
  const body = screen.getByText(update.changelog).closest('.readme-markdown-body')!;
  expect(body.hasAttribute('hidden')).toBe(true);
  fireEvent.click(screen.getByRole('tab', { name: 'Original' }));
  expect(body.hasAttribute('hidden')).toBe(false);
  expect(screen.queryByText('<script>bad()</script>')).toBeNull();
  fireEvent.click(screen.getByRole('tab', { name: 'Result' }));
  expect(body.hasAttribute('hidden')).toBe(true);
  await click('Collapse');
  expect(body.hasAttribute('hidden')).toBe(false);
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
  const outside = vi.fn();
  window.addEventListener('keydown', outside);
  fireEvent.keyDown(document.activeElement!, { key: 'Escape' });
  window.removeEventListener('keydown', outside);
  expect(outside).not.toHaveBeenCalled();
  expect(screen.queryByRole('combobox')).toBeNull();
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
  await screen.findByRole('button', { name: command });
  await act(async () => old.resolve(empty));
  expect(button(command)).toBeTruthy();
});

it('shows migrated settings and offers a purge retry only after the initial operation finishes', async () => {
  seed();
  demo.dispatch({ action: 'configure', id, settings: { format: 'Markdown' } });
  render(<PluginPage />);
  await openTab('已安装');
  await click('从文件安装');
  await screen.findByText('所选版本');
  expect(screen.getAllByText(/格式 · Markdown/)).toHaveLength(2);
  expect(document.querySelector('.modal-fill-height')).toBeTruthy();
  await click('取消');
  await click('查看 示例插件');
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
  await waitFor(() => expect(button('确认').disabled).toBe(true));
  expect(button('取消').disabled).toBe(true);
  await act(async () => pending.resolve());
  await screen.findByRole('alert');
  await click('重试清除插件数据');
  await screen.findByText('还没有安装其他插件');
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
  render(<PluginPage />);
  await screen.findByText('插件运行环境');
  expect(screen.queryByText(/Bun/)).toBeNull();
  expect(screen.queryByRole('button', { name: '开发者工具' })).toBeNull();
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
  render(<PluginPage />);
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
  render(<PluginPage />);
  await click('插件运行环境 按需下载');
  await click('诊断');
  expect(screen.getByText(/load · 12 ms/)).toBeTruthy();
  expect(screen.queryByText('选择目录')).toBeNull();
});

it('groups loading and diagnostics behind the debug-only tools button', async () => {
  dispatch = a => a.action === 'snapshot' ? { ...snapshot(), development: true } : demo.dispatch(a);
  render(<PluginPage />);
  await screen.findByRole('button', { name: '开发者工具' });
  expect(screen.queryByText('选择目录')).toBeNull();
  await click('开发者工具');
  expect(screen.getByText('暂无诊断记录')).toBeTruthy();
  await click('选择目录');
  await screen.findByText('信任并安装');
  expect(client.tauriInvoke).toHaveBeenCalledWith('plugin_preview', { development: true });
  await click('取消');
  expect(screen.queryByRole('dialog')).toBeNull();
});

it('dismisses a pending runtime confirmation on another operation, including a cancelled picker', async () => {
  seed();
  demo.dispatch({ action: 'repair', request: 'fixture' });
  render(<PluginPage />);
  await openTab('已安装');
  await click('插件运行环境 已就绪');
  await click('清理运行环境');
  await togglePlugin(true);
  await screen.findByRole('switch', { checked: false });
  expect(screen.queryByText('确认清理')).toBeNull();
  await click('修复');
  vi.spyOn(api, 'choosePlugin').mockResolvedValueOnce(null);
  await click('从文件安装');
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
  render(<PluginPage />);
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
  await openTab('已安装');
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
  render(<PluginPage />);
  await openTab('已安装');
  await screen.findByText('已暂停 · ' + expected);
  expect(button('恢复')).toBeTruthy();
  expect(screen.queryByRole('button', { name: '开发者工具' })).toBeNull();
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
  await waitFor(() => expect(actions.filter(a => a.action === 'configure')).toEqual([
    { action: 'configure', id, settings: { route: 'group/B' } }, { action: 'configure', id, settings: { compact: 'true' } }]));
  await click('完成');
  expect(screen.queryByRole('dialog')).toBeNull();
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
  await click('收起');
  expect(screen.queryByRole('table')).toBeNull();
});

it('keeps the previous result until a new run succeeds and drops everything when the text changes', async () => {
  seed();
  let fail = false;
  let count = 0;
  dispatch = a => {
    if (a.action !== 'run') return demo.dispatch(a);
    if (fail) throw 'gateway_timeout';
    return { type: 'markdown', content: '## Run ' + ++count };
  };
  const replace = vi.fn();
  const view = render(<PluginCommands {...source} onReplace={replace} />);
  await click(command);
  await click('允许并运行');
  await screen.findByRole('heading', { name: 'Run 1' });
  expect(replace).toHaveBeenLastCalledWith(true);
  await click('重新运行');
  await screen.findByRole('combobox');
  expect(screen.getByRole('heading', { name: 'Run 1' })).toBeTruthy();
  expect(actions.filter(a => a.action === 'run')).toHaveLength(1);
  await click('取消');
  expect(screen.queryByRole('combobox')).toBeNull();
  expect(screen.getByRole('heading', { name: 'Run 1' })).toBeTruthy();
  await click('重新运行');
  fail = true;
  await click('允许并运行');
  expect((await screen.findByRole('alert')).textContent).toContain('服务响应超时');
  expect(screen.getByRole('heading', { name: 'Run 1' })).toBeTruthy();
  fail = false;
  await click('重试');
  await click('允许并运行');
  await screen.findByRole('heading', { name: 'Run 2' });
  view.rerender(<PluginCommands {...source} language="en-US" onReplace={replace} />);
  expect(screen.queryByRole('heading', { name: 'Run 2' })).toBeNull();
  expect(replace).toHaveBeenLastCalledWith(false);
});

it('leads to the plugin page when no plugin offers a command here', async () => {
  const onOpenPlugins = vi.fn();
  render(<AppActionsContext.Provider value={{ onOpenPlugins }}><PluginCommands {...source} /></AppActionsContext.Provider>);
  await click('用插件翻译或提炼要点');
  expect(onOpenPlugins).toHaveBeenCalledTimes(1);
  await act(async () => { seed(); publish(); });
  expect(await screen.findByRole('button', { name: command })).toBeTruthy();
  expect(screen.queryByRole('button', { name: '用插件翻译或提炼要点' })).toBeNull();
});

it('returns to the text after setting up a missing AI service in a dialog', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  demo.dispatch({ action: 'enable', id: 'dev.yezi.translate', enabled: true });
  render(<PluginCommands {...source} />);
  await click('基础翻译 · 翻译 README');
  expect((await screen.findByRole('alert')).textContent).toContain('provider_required');
  await click('去接入');
  expect(await screen.findByRole('dialog', { name: 'AI 服务' })).toBeTruthy();
  await click('关闭');
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(button('基础翻译 · 翻译 README')).toBeTruthy();
  expect(actions.some(a => a.action === 'run')).toBe(false);
});

it('can clear an unavailable optional dynamic setting after an empty response', async () => {
  seed();
  const state = snapshot();
  const p = state.plugins[id];
  p.package.manifest.api = 2;
  p.needs_configuration = ['format'];
  dispatch = a => a.action === 'snapshot' ? state : a.action === 'options' ? [] : null;
  render(<PluginPage />);
  await openTab('已安装');
  await click('查看 示例插件');
  await click('读取选项');
  expect(await screen.findByText('暂无可用选项')).toBeTruthy();
  await click('清除选择');
  await waitFor(() => expect(actions).toContainEqual({ action: 'configure', id, settings: { format: '' } }));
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
  render(<PluginPage />);
  await openTab('已安装');
  await click('查看 示例插件');
  await click('插件详情');
  expect(await screen.findByText(/network.https/)).toBeTruthy();
  await click('读取选项');
  expect((await screen.findByRole('alert')).textContent).toContain('插件任务繁忙');
});

it('keeps identity and editable controls visible while secondary package details are collapsed', async () => {
  seed();
  render(<PluginPage />);
  await openTab('已安装');
  await click('查看 示例插件');
  expect(await screen.findByRole('heading', { name: '示例插件' })).toBeTruthy();
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(screen.getByText('每次运行时询问')).toBeTruthy();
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
  expect((await screen.findAllByText('把这篇 README 发给 Magpie？')).length).toBeGreaterThan(0);
  expect(screen.getByText('127.0.0.1 · demo/A · 可能转发正文 · 可能产生费用')).toBeTruthy();
  await click('详情');
  expect(screen.getByText('Magpie')).toBeTruthy();
  expect(screen.getByText(/模型或路由组 · demo\/A/)).toBeTruthy();
  expect(screen.getAllByText(/127\.0\.0\.1/)).toHaveLength(2);
  expect(actions.some(a => a.action === 'run')).toBe(false);
  setModel('demo/B');
  await click('允许并运行');
  expect(await screen.findByRole('alert')).toBeTruthy();
  expect(screen.queryByText('Demo · test/repo')).toBeNull();
});

it('turns on built-in plugins with one switch, guides configuration and never installs separately', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  render(<><PluginPage /><PluginCommands {...source} /></>);
  expect((await screen.findByRole('tab', { name: '内置' })).getAttribute('aria-selected')).toBe('true');
  expect(screen.getAllByRole('switch').map(row => row.getAttribute('aria-label')))
    .toEqual(['基础翻译', '要点提炼', 'Magpie', 'OpenAI 兼容服务']);
  expect(screen.getAllByRole('switch', { checked: false })).toHaveLength(4);
  expect(screen.queryByRole('button', { name: /安装/ })).toBeNull();
  expect(actions.every(a => a.action === 'snapshot')).toBe(true);
  await toggle('Magpie');
  const select = await screen.findByRole<HTMLSelectElement>('combobox', { name: '模型或路由组' });
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(actions.filter(a => a.action !== 'snapshot')).toEqual([{ action: 'enable', id: 'dev.yezi.magpie', enabled: true }]);
  expect(select.value).toBe('');
  expect(screen.queryByRole('button', { name: '保存' })).toBeNull();
  expect(screen.getByText('本机的 Magpie 127.0.0.1，再由它转发')).toBeTruthy();
  expect(snapshot().runtime.state).toBe('missing');
  await click('读取选项');
  await screen.findByRole('option', { name: 'Demo · demo/B' });
  fireEvent.change(select, { target: { value: 'demo/B' } });
  expect(await screen.findByText('已保存')).toBeTruthy();
  await click('插件');
  await openTab('已安装');
  expect(screen.getByRole('tab', { name: /已安装/ }).querySelector('.count-badge')?.textContent).toBe('0');
  expect(await screen.findByText('还没有安装其他插件')).toBeTruthy();
  await openTab('内置');
  await toggle('要点提炼');
  await screen.findByRole('switch', { name: '要点提炼', checked: true });
  await click('查看 要点提炼');
  expect(await screen.findByRole('combobox', { name: 'AI 对话提供方' })).toBeTruthy();
  expect(screen.queryByRole('button', { name: '卸载' })).toBeNull();
  expect(snapshot().plugins[demoOffers[2].package.manifest.id].settings.model).toBe('demo/B');
});

it('clears a built-in plugin back to off after a confirmation and forgets its settings', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  const key = 'dev.yezi.openai';
  demo.dispatch({ action: 'enable', id: key, enabled: true });
  demo.dispatch({ action: 'configure_endpoint', id: key, generation: snapshot().plugins[key].generation,
    settings: { endpoint: 'https://example.org/v1', model: 'kept' }, apiKey: 'fixture' });
  render(<PluginPage />);
  await click('查看 OpenAI 兼容服务');
  await click('清除设置和数据');
  expect(document.activeElement).toBe(button('取消'));
  expect(actions.some(a => a.action === 'remove')).toBe(false);
  await click('确认清除');
  await screen.findByRole('switch', { name: 'OpenAI 兼容服务', checked: false });
  expect(actions).toContainEqual({ action: 'remove', id: key, purge: true });
  expect(screen.getByText('打开开关后可以填写设置。')).toBeTruthy();
  await toggle('OpenAI 兼容服务');
  expect(await screen.findByLabelText('模型 ID')).toHaveProperty('value', '');
  expect(snapshot().plugins[key].has_api_key).toBeFalsy();
});

it('explains a missing AI service on the row and leads to the one that needs no other software', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  render(<PluginPage />);
  await toggle('基础翻译');
  expect(await screen.findByText('需要先接入 AI 服务')).toBeTruthy();
  await click('去接入');
  expect(await screen.findByRole('heading', { name: /OpenAI 兼容服务/ })).toBeTruthy();
  await click('插件');
  expect(document.activeElement?.getAttribute('data-plugin')).toBe('dev.yezi.openai');
});

it('restores the switch and explains the failure on that row only', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  const pending = deferred<void>();
  dispatch = async a => {
    if (a.action !== 'enable') return demo.dispatch(a);
    await pending.promise;
    throw 'bundle';
  };
  render(<PluginPage />);
  await toggle('基础翻译');
  const switches = screen.getAllByRole<HTMLButtonElement>('switch');
  expect(switches.every(row => row.disabled)).toBe(true);
  fireEvent.click(switches[0]);
  await act(async () => pending.resolve());
  const alert = await screen.findByRole('alert');
  expect(alert.closest('.plugin-row')?.textContent).toContain('基础翻译');
  expect(alert.textContent).toContain(i18n.t('plugins.bundle_error'));
  expect(alert.textContent).not.toContain('Bun');
  expect(screen.getByRole('switch', { name: '基础翻译', checked: false })).toHaveProperty('disabled', false);
  expect(actions.filter(a => a.action === 'enable')).toHaveLength(1);
});

it('shows a closed market without refresh or errors when none is configured', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  render(<PluginPage />);
  await openTab('发现');
  expect(await screen.findByText('插件市场还没有开放')).toBeTruthy();
  expect(button('从文件安装')).toBeTruthy();
  expect(screen.queryByRole('button', { name: '刷新市场' })).toBeNull();
  expect(screen.queryByRole('alert')).toBeNull();
});

it('localizes the package purpose and enum labels while keeping stable setting values', async () => {
  await i18n.changeLanguage('en-US');
  demo = createPluginDemo(undefined, demoOffers);
  render(<PluginPage />);
  expect(await screen.findByText(/Translate READMEs and release notes/)).toBeTruthy();
  await toggle('Translate');
  await click('View Translate');
  const target = await screen.findByRole<HTMLSelectElement>('combobox', { name: 'Target language' });
  expect(target.selectedOptions[0].textContent).toBe('Follow app language');
  expect(target.value).toBe('auto');
  fireEvent.change(target, { target: { value: 'zh-CN' } });
  expect(target.selectedOptions[0].textContent).toBe('Simplified Chinese');
  expect(screen.queryByRole('combobox', { name: 'Model or route group' })).toBeNull();
  await waitFor(() => expect(actions).toContainEqual({ action: 'configure', id: 'dev.yezi.translate', settings: { target: 'zh-CN' } }));
});

it('waits for the committed registration before guiding setup', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  let other: api.Snapshot | undefined;
  dispatch = a => {
    if (a.action === 'enable') {
      demo.dispatch({ action: 'repair', request: 'other-change' });
      other = snapshot();
    }
    if (a.action === 'snapshot' && other) return other;
    return demo.dispatch(a);
  };
  render(<PluginPage />);
  await toggle('Magpie');
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>('switch', { name: 'Magpie' }).disabled).toBe(false));
  expect(screen.queryByRole('combobox')).toBeNull();
  other = undefined;
  await act(async () => publish());
  expect(await screen.findByRole('combobox', { name: '模型或路由组' })).toBeTruthy();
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
  demo.dispatch({ action: 'enable', id: row.id, enabled: true });
  const upgradable = snapshot();
  upgradable.discovery[0].action = 'update';
  dispatch = action => action.action === 'snapshot' ? upgradable : action.action === 'bundled'
    ? { id: row.id, token: 'review', package: candidate, settings: {},
        current: { package: previous, enabled: true, generation: 'before', grants: [], settings: {} },
        changes: ['selection_range', 'selection_fields'] }
    : demo.dispatch(action);
  render(<PluginPage />);
  await click('更新 · 基础翻译');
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

it('searches and filters only the discover tab, and a late search cannot replace a newer one', async () => {
  const samples = marketSamples;
  demo = createPluginDemo(undefined, [...demoOffers, ...samples]);
  demo.openMarket({});
  const late = deferred<api.Snapshot>();
  dispatch = a => a.action === 'discover' && a.query === 'license' ? late.promise : demo.dispatch(a);
  render(<PluginPage />);
  await openTab('发现');
  expect(await screen.findByText('对比应用')).toBeTruthy();
  expect(screen.queryByText('基础翻译')).toBeNull();
  const search = await screen.findByRole('textbox', { name: '搜索插件或发布者' });
  fireEvent.change(search, { target: { value: 'license' } });
  await waitFor(() => expect(actions).toContainEqual({ action: 'discover', query: 'license' }));
  fireEvent.change(search, { target: { value: 'Demo  compare' } });
  await screen.findByRole('button', { name: '安装 · 对比应用' });
  await act(async () => late.resolve(snapshot()));
  expect(screen.queryByText('按许可证分组')).toBeNull();
  const filter = (name: string) => screen.getByRole('tab', { name: new RegExp('^' + name) });
  expect(filter('应用对比').querySelector('.count-badge')?.textContent).toBe('1');
  fireEvent.click(filter('README'));
  expect(await screen.findByText('没有匹配的插件')).toBeTruthy();
  fireEvent.click(filter('应用对比'));
  fireEvent.click(screen.getByRole('button', { name: '对比应用' }));
  expect(await screen.findByRole('heading', { name: '对比应用' })).toBeTruthy();
  await click('插件');
  expect(screen.getByRole('tab', { name: /发现/ }).getAttribute('aria-selected')).toBe('true');
  expect(screen.getByRole('textbox')).toHaveProperty('value', 'Demo  compare');
  expect(filter('应用对比').getAttribute('aria-selected')).toBe('true');
  expect(document.activeElement).toBe(button('对比应用'));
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
  data.shelves = { builtin: [key, demoOffers[1].package.manifest.id], discover: ['example.another'], installed: [] };
  data.updates = [key];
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

it('keeps a download running across pages, lets it be cancelled and never opens a late preview', async () => {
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
  const view = render(<PluginPage />);
  await openTab('发现');
  expect(await screen.findByText('未知能力')).toBeTruthy();
  expect(screen.getByText(/Example Studio/)).toBeTruthy();
  expect(screen.getByText(/asset\.write/)).toBeTruthy();
  expect(screen.getByText(/已验证/)).toBeTruthy();
  expect(screen.getByText(/2023/)).toBeTruthy();
  await click('刷新市场');
  expect(actions.some(a => a.action === 'refresh_market')).toBe(true);
  await openTab('内置');
  expect(screen.getByRole('tab', { name: /内置/ }).querySelector('[aria-label="有更新"]')).toBeTruthy();
  expect(screen.getByText('v1.1.0 → v1.1.0')).toBeTruthy();
  await click('更新 · 基础翻译');
  const request = actions.find(a => a.action === 'download')!;
  expect(request).toMatchObject({ id: key, digest: 'a'.repeat(64) });
  expect((await screen.findByRole<HTMLProgressElement>('progressbar')).position).toBe(.25);
  view.unmount();
  expect(actions.some(a => a.action === 'cancel')).toBe(false);
  render(<PluginPage />);
  expect((await screen.findByRole<HTMLProgressElement>('progressbar')).position).toBe(.25);
  expect(button('更新 · 基础翻译').disabled).toBe(true);
  await click('取消下载');
  expect(actions).toContainEqual({ action: 'cancel', request: request.request });
  await click('查看 基础翻译');
  await act(async () => late.resolve({ id: key, token: 'late', package: data.discovery[0].package, settings: {} }));
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(button('清除设置和数据')).toBeTruthy();
});

it('keeps a finished download ready for a click after the user has moved on', async () => {
  const data = signedSnapshot();
  const pkg = data.discovery[0].package;
  pkg.digest = 'b'.repeat(64);
  const key = pkg.manifest.id;
  const arriving = deferred<void>();
  dispatch = async action => {
    if (action.action === 'snapshot') return structuredClone(data);
    if (action.action !== 'download') throw Error(action.action);
    await arriving.promise;
    data.market.reviews = [action.request];
    data.revision++;
    return { id: key, token: 'waiting', package: pkg, current: data.plugins[key], changes: [], settings: {} };
  };
  render(<PluginPage />);
  await click('更新 · 基础翻译');
  await openTab('发现');
  await act(async () => arriving.resolve());
  expect(screen.queryByRole('dialog')).toBeNull();
  await openTab('内置');
  expect(await screen.findByText('已下载，确认后安装')).toBeTruthy();
  await click('更新 · 基础翻译');
  expect(await screen.findByRole('button', { name: '信任并替换' })).toBeTruthy();
  expect(actions.filter(a => a.action === 'download')).toHaveLength(1);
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
  render(<PluginPage />);
  await openTab('发现');
  await screen.findByText(new RegExp(state === 'expired' ? '快照已过期' : state === 'offline' ? '市场暂不可用' : '信任记录损坏'));
  await openTab('内置');
  expect(screen.getByText(/已撤销/)).toBeTruthy();
  expect(screen.queryByRole('button', { name: '恢复' })).toBeNull();
  await click('查看 基础翻译');
  expect(button('清除设置和数据')).toBeTruthy();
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
  render(<PluginPage />);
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
  render(<PluginPage />);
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

it('counts every installed plugin while searching and withholds filter counts until results arrive', async () => {
  seed();
  const data = snapshot();
  const result = deferred<api.Snapshot>();
  dispatch = action => {
    if (action.action === 'snapshot') return data;
    if (action.action === 'discover' && action.query === 'none') return result.promise;
    throw 'invalid_input';
  };
  render(<PluginPage />);
  await openTab('已安装');
  const search = await screen.findByRole('textbox', { name: '搜索插件或发布者' });
  const count = () => screen.getByRole('tab', { name: /已安装/ }).querySelector('.count-badge')?.textContent;
  expect(count()).toBe('1');
  fireEvent.change(search, { target: { value: 'none' } });
  await screen.findByText('正在处理…');
  await act(async () => result.resolve({ ...data, plugins: {}, shelves: { builtin: [], discover: [], installed: [] } }));
  await screen.findByText('没有匹配的插件');
  expect(count()).toBe('1');
  fireEvent.change(search, { target: { value: 'invalid' } });
  await screen.findByText(/无法读取本地插件列表/);
});

it('explains a blocked higher release beside the compatible offer without duplicating the plugin', async () => {
  const data = signedSnapshot();
  const id = 'example.compare';
  data.discovery.push({ ...structuredClone(marketSamples[0]), action: 'install' });
  data.shelves.discover = [id, 'example.another'];
  data.market.publications[id] = { official: false, notes: 'Initial release', app: '>=0.4.2', target: 'windows-x86_64', bytes: 9 };
  data.market.notices[id] = { ...data.market.notices['example.another'], api: 3, version: '2.5.0',
    requires: ['library.personal'], reason: 'unsupported_api', target: 'linux-x86_64', app: '>=17.0.0' };
  dispatch = () => data;
  render(<PluginPage />);
  await openTab('发现');
  const card = await screen.findByRole('article', { name: '对比应用' });
  for (const word of ['2.5.0', 'API v3', '>=17.0.0', 'linux-x86_64', 'library.personal']) {
    expect(card.textContent).toContain(word);
  }
  expect(button('安装 · 对比应用')).toBeTruthy();
  fireEvent.click(button('对比应用'));
  expect(await screen.findByText('Initial release')).toBeTruthy();
  expect(screen.getByText(/>=0\.4\.2/)).toBeTruthy();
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
  render(<PluginPage />);
  await click('更新 · 基础翻译');
  await screen.findByText('所选版本');
  expect(actions.some(a => a.action === 'install')).toBe(false);
  await click('信任并替换');
  await waitFor(() => expect(button('信任并替换').disabled).toBe(true));
  expect(screen.queryByRole('button', { name: '取消' })).toBeNull();
  fireEvent.keyDown(document, { key: 'Escape' });
  expect(screen.getByRole('dialog')).toBeTruthy();
  expect(actions.filter(a => a.action === 'install')).toEqual([{ action: 'install', token: 'reviewed', enable: false }]);
  await act(async () => save.resolve());
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  await toggle('基础翻译');
  await screen.findByRole('switch', { name: '基础翻译', checked: false });
  await click('查看 基础翻译');
  await click('回退 · v1.1.0');
  expect(actions.some(a => a.action === 'rollback')).toBe(false);
  await click('确认');
  await waitFor(() => expect(actions.some(a => a.action === 'rollback')).toBe(true));
  await toggle('基础翻译');
  await screen.findByRole('switch', { name: '基础翻译', checked: true });
  await click('清除设置和数据');
  await click('确认清除');
  await screen.findByRole('switch', { name: '基础翻译', checked: false });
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
  render(<PluginPage />);
  await click('查看 基础翻译');
  await click('回退 · v1.1.0');
  expect(button('确认')).toBeTruthy();
  await act(async () => {
    data.market.rollback[id] = 'revoked';
    data.revision++;
    publish();
  });
  expect(screen.queryByRole('button', { name: '确认' })).toBeNull();
  expect(screen.queryByRole('button', { name: /回退/ })).toBeNull();
  expect(screen.getByText(/旧版已撤销/)).toBeTruthy();
  expect(button('清除设置和数据')).toBeTruthy();
  expect(actions.some(a => a.action === 'rollback')).toBe(false);
});

async function openDirectSettings() {
  demo = createPluginDemo(undefined, demoOffers);
  render(<PluginPage />);
  await toggle('OpenAI 兼容服务');
  return screen.findByLabelText<HTMLInputElement>('API 密钥');
}
const probes = () => actions.filter(a => a.action === 'probe_models');

it('keeps a rejected address and key in the form, then connects with the corrected address', async () => {
  const key = await openDirectSettings();
  const endpoint = screen.getByLabelText<HTMLInputElement>('API 地址');
  fireEvent.change(endpoint, { target: { value: 'http://example.org/v1' } });
  fireEvent.change(key, { target: { value: 'fixture-key' } });
  fireEvent.blur(key);
  expect(actions.some(a => a.action === 'configure_endpoint')).toBe(false);
  dispatch = a => {
    if (a.action === 'configure_endpoint' && a.settings.endpoint.startsWith('http:')) throw 'invalid_endpoint';
    return demo.dispatch(a);
  };
  await click('连接');
  expect((await screen.findByRole('alert')).closest('.plugin-section')).toBeTruthy();
  expect([endpoint.value, key.value]).toEqual(['http://example.org/v1', 'fixture-key']);
  expect(probes()).toHaveLength(0);
  fireEvent.change(endpoint, { target: { value: 'https://example.org/v1' } });
  await click('连接');
  await screen.findByLabelText('可用模型');
  expect(screen.queryByRole('alert')).toBeNull();
  expect(actions.filter(a => a.action === 'configure_endpoint').slice(-1)[0])
    .toMatchObject({ settings: { endpoint: 'https://example.org/v1' }, apiKey: 'fixture-key' });
  expect(probes()).toMatchObject([{ endpoint: 'https://example.org/v1' }]);
  expect(probes()[0]).not.toHaveProperty('apiKey');
  expect(key.value).toBe('');
});

it('keeps text that could not be saved and explains it on the row after leaving', async () => {
  await openDirectSettings();
  dispatch = a => {
    if (a.action === 'configure' && a.settings.model?.length > 1024) throw 'invalid_setting';
    return demo.dispatch(a);
  };
  const model = await fill('模型 ID', 'm'.repeat(1025));
  await screen.findByRole('alert');
  expect(model.value).toHaveLength(1025);
  await fill('模型 ID', 'corrected');
  await waitFor(() => expect(snapshot().plugins[direct].settings.model).toBe('corrected'));
  await waitFor(() => expect(screen.queryByRole('alert')).toBeNull());
  const late = deferred<void>();
  dispatch = async a => {
    if (a.action !== 'configure') return demo.dispatch(a);
    await late.promise;
    throw 'storage';
  };
  await fill('模型 ID', 'lost');
  await click('插件');
  await act(async () => late.resolve());
  expect((await screen.findByRole('alert')).closest('.plugin-row')?.textContent).toContain('OpenAI 兼容服务');
  expect(snapshot().plugins[direct].settings.model).toBe('corrected');
});

const long = 'm'.repeat(1025);
/** The core refuses this text at once, so the reason is there before the next click. */
function refuseLongModels() {
  dispatch = a => {
    if (a.action === 'configure' && (a.settings.model?.length ?? 0) > 1024) throw 'invalid_setting';
    return demo.dispatch(a);
  };
}

it.each(['row', 'view'] as const)('still explains a change that was refused before leaving the %s', async leaving => {
  await openDirectSettings();
  refuseLongModels();
  await fill('模型 ID', long);
  await screen.findByRole('alert');
  if (leaving === 'row') await click('插件');
  else { cleanup(); render(<PluginPage />); }
  expect((await screen.findByRole('alert')).closest('.plugin-row')?.textContent).toContain('OpenAI 兼容服务');
  await click('查看 OpenAI 兼容服务');
  expect((await screen.findByLabelText<HTMLInputElement>('模型 ID')).value).toBe('');
  expect(screen.queryByRole('alert')).toBeNull();
});

it('keeps the reason for one setting while another one is saved', async () => {
  await openDirectSettings();
  refuseLongModels();
  const model = await fill('模型 ID', long);
  await screen.findByRole('alert');
  fireEvent.click(screen.getByRole('switch', { name: '设为默认 AI 对话提供方' }));
  await screen.findByText('已保存');
  expect(snapshot().plugins[direct].settings['ai.default']).toBe('true');
  expect(screen.getByRole('alert')).toBeTruthy();
  expect(model.value).toBe(long);
});

it('keeps text that was sent with Enter when leaving the field before the save fails', async () => {
  await openDirectSettings();
  const late = deferred<void>();
  dispatch = async a => {
    if (a.action !== 'configure') return demo.dispatch(a);
    await late.promise;
    throw 'storage';
  };
  const model = await screen.findByLabelText<HTMLInputElement>('模型 ID');
  fireEvent.change(model, { target: { value: 'typed' } });
  fireEvent.keyDown(model, { key: 'Enter' });
  await act(async () => {});
  fireEvent.blur(model);
  await act(async () => late.resolve());
  await screen.findByRole('alert');
  expect(model.value).toBe('typed');
  expect(actions.filter(a => a.action === 'configure')).toHaveLength(1);
});

it('drops typed text on Escape and restores what is saved', async () => {
  const key = await openDirectSettings();
  const model = await fill('模型 ID', 'kept');
  await waitFor(() => expect(snapshot().plugins[direct].settings.model).toBe('kept'));
  await screen.findByText('已保存');
  refuseLongModels();
  await fill('模型 ID', long);
  await screen.findByRole('alert');
  fireEvent.keyDown(model, { key: 'Escape', isComposing: true });
  expect(model.value).toBe(long);
  fireEvent.keyDown(model, { key: 'Escape' });
  expect(model.value).toBe('kept');
  expect(screen.queryByRole('alert')).toBeNull();
  const sent = actions.filter(a => a.action.startsWith('configure')).length;
  const endpoint = screen.getByLabelText<HTMLInputElement>('API 地址');
  const before = endpoint.value;
  fireEvent.change(endpoint, { target: { value: 'https://second.example/v1' } });
  fireEvent.change(key, { target: { value: 'fixture-key' } });
  for (const field of [endpoint, key, model]) {
    fireEvent.keyDown(field, { key: 'Escape' });
    fireEvent.blur(field);
  }
  expect([endpoint.value, key.value]).toEqual([before, '']);
  await act(async () => {});
  expect(actions.filter(a => a.action.startsWith('configure'))).toHaveLength(sent);
});

it('keeps a newly typed address when the saved key is cleared for it', async () => {
  const key = await openDirectSettings();
  fireEvent.change(key, { target: { value: 'fixture-key' } });
  await click('连接');
  await screen.findByLabelText('可用模型');
  const endpoint = screen.getByLabelText<HTMLInputElement>('API 地址');
  fireEvent.change(endpoint, { target: { value: 'https://second.example/v1' } });
  await click('连接');
  await screen.findByRole('alert');
  await click('清除已保存的密钥');
  await waitFor(() => expect(snapshot().plugins[direct].has_api_key).toBe(false));
  await waitFor(() => expect(screen.queryByRole('alert')).toBeNull());
  expect(endpoint.value).toBe('https://second.example/v1');
});

it('says that a change stopped the models from loading', async () => {
  await openDirectSettings();
  const pending = deferred<void>();
  dispatch = async a => {
    if (a.action === 'configure') pending.resolve();
    if (a.action !== 'probe_models') return demo.dispatch(a);
    await pending.promise;
    throw 'cancelled';
  };
  await click('连接');
  await waitFor(() => expect(probes()).toHaveLength(1));
  await fill('模型 ID', 'manual');
  expect(await screen.findByText(/读取已中断/)).toBeTruthy();
  expect(snapshot().plugins[direct].settings.model).toBe('manual');
});

async function openTextSetup() {
  seed();
  const state = snapshot();
  const p = state.plugins[id];
  p.package.manifest.api = 2;
  p.package.manifest.settings = [{ id: 'label', title: '标签', kind: 'text', required: true, default: '', options: [] }];
  p.settings = { label: '' };
  p.needs_configuration = ['label'];
  const late = deferred<void>();
  dispatch = async a => {
    if (a.action === 'snapshot') return state;
    if (a.action !== 'configure') return null;
    await late.promise;
    throw 'storage';
  };
  render(<PluginCommands {...source} />);
  await click(command);
  return late;
}

it.each(['完成', '关闭插件管理'])('waits for the last change when the dialog closes with %s and shows once why it was refused', async close => {
  const late = await openTextSetup();
  const field = await fill('标签', 'typed');
  const leave = () => fireEvent.click(close === '完成' ? button('完成') : document.querySelector('.modal-close-btn')!);
  leave();
  expect(screen.getByRole('dialog')).toBeTruthy();
  await act(async () => late.resolve());
  expect((await screen.findByRole('alert')).textContent).toContain('storage');
  expect(field.value).toBe('typed');
  leave();
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

it('closes the dialog on Escape without saving what is typed', async () => {
  await openTextSetup();
  const field = await screen.findByLabelText('标签');
  act(() => field.focus());
  fireEvent.change(field, { target: { value: 'typed' } });
  fireEvent.keyDown(field, { key: 'Escape' });
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(actions.some(a => a.action === 'configure')).toBe(false);
});

it('saves changes one at a time and connects with the generation they produced', async () => {
  const key = await openDirectSettings();
  const first = deferred<void>();
  dispatch = async a => {
    if (a.action === 'configure' && a.settings.model) await first.promise;
    return demo.dispatch(a);
  };
  await fill('模型 ID', 'first');
  fireEvent.click(screen.getByRole('switch', { name: '设为默认 AI 对话提供方' }));
  expect(screen.getByRole('switch', { name: '设为默认 AI 对话提供方', checked: true })).toBeTruthy();
  fireEvent.change(key, { target: { value: 'fixture-key' } });
  await click('连接');
  expect(actions.filter(a => a.action.startsWith('configure'))).toHaveLength(1);
  await act(async () => first.resolve());
  await screen.findByLabelText('可用模型');
  expect(actions.filter(a => a.action.startsWith('configure')).map(a => 'settings' in a && Object.keys(a.settings)))
    .toEqual([['model'], ['ai.default'], ['endpoint']]);
  expect(probes()[0]).toMatchObject({ generation: snapshot().plugins[direct].generation });
  expect(snapshot().plugins[direct].settings).toMatchObject({ model: 'first', 'ai.default': 'true' });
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

it('offers models after connecting and applies a picked or typed one at once', async () => {
  const key = await openDirectSettings();
  const model = await fill('模型 ID', 'manual');
  await waitFor(() => expect(snapshot().plugins[direct].settings.model).toBe('manual'));
  expect(button('获取模型')).toBeTruthy();
  fireEvent.change(screen.getByLabelText('API 地址'), { target: { value: 'https://example.org/custom/v1' } });
  fireEvent.change(key, { target: { value: 'draft-key' } });
  expect(probes()).toHaveLength(0);
  await click('连接');
  const list = await screen.findByLabelText('可用模型');
  expect(snapshot().plugins[direct]).toMatchObject({ has_api_key: true, settings: { endpoint: 'https://example.org/custom/v1' } });
  expect(model.value).toBe('manual');
  fireEvent.change(list, { target: { value: 'demo/fast' } });
  expect(screen.getByLabelText('模型 ID')).toHaveProperty('value', 'demo/fast');
  await waitFor(() => expect(snapshot().plugins[direct].settings.model).toBe('demo/fast'));
  await fill('模型 ID', 'private/alias');
  await waitFor(() => expect(snapshot().plugins[direct].settings.model).toBe('private/alias'));
  expect(list).toHaveProperty('value', '');
  fireEvent.change(screen.getByLabelText('API 地址'), { target: { value: 'https://example.org/v2' } });
  expect(screen.queryByLabelText('可用模型')).toBeNull();
  await click('连接');
  expect((await screen.findByRole('alert')).textContent).toContain('请重新输入或清除已保存的密钥');
});

it('discards delayed model results after key changes and allows manual setup on failure', async () => {
  const key = await openDirectSettings();
  const pending = deferred<api.Choice[]>();
  dispatch = a => a.action === 'probe_models' ? pending.promise : demo.dispatch(a);
  await click('连接');
  await screen.findByText('正在测试连接…');
  await waitFor(() => expect(probes()).toHaveLength(1));
  fireEvent.change(key, { target: { value: 'new-key' } });
  await act(async () => pending.resolve([{ value: 'late', label: 'late' }]));
  expect(actions.some(a => a.action === 'cancel')).toBe(true);
  expect(screen.queryByLabelText('可用模型')).toBeNull();
  dispatch = a => {
    if (a.action === 'probe_models') throw 'models_unavailable';
    return demo.dispatch(a);
  };
  await click('连接');
  await screen.findByText(/服务未提供可用的模型列表/);
  await fill('模型 ID', 'manual');
  await waitFor(() => expect(snapshot().plugins[direct].settings.model).toBe('manual'));
});

it('configures a direct provider with a write-only key and clears it independently of the model', async () => {
  const key = await openDirectSettings();
  expect(key.type).toBe('password');
  fireEvent.change(screen.getByLabelText('API 地址'), { target: { value: 'https://example.org/v1' } });
  fireEvent.change(key, { target: { value: 'fake-key-for-test' } });
  await click('连接');
  await screen.findByText('已保存');
  await fill('模型 ID', 'custom/chat');
  await waitFor(() => expect(snapshot().plugins[direct].settings).toMatchObject({ endpoint: 'https://example.org/v1', model: 'custom/chat' }));
  expect(actions.find(a => a.action === 'configure_endpoint')?.apiKey).toBe('fake-key-for-test');
  expect(JSON.stringify(snapshot())).not.toContain('fake-key-for-test');
  expect(key.value).toBe('');
  await click('清除已保存的密钥');
  await waitFor(() => expect(snapshot().plugins[direct].has_api_key).toBe(false));
  expect(screen.queryByRole('button', { name: '清除已保存的密钥' })).toBeNull();
  expect(snapshot().plugins[direct].settings.model).toBe('custom/chat');
  expect(actions.some(a => a.action === 'run' || a.action === 'options')).toBe(false);
});

it('moves a failed runtime above the plugins and keeps it there while it is repaired', async () => {
  demo = createPluginDemo(undefined, demoOffers);
  const data = snapshot();
  Object.assign(data.runtime, { state: 'failed', error: 'download' });
  dispatch = () => structuredClone(data);
  render(<PluginPage />);
  const alert = await screen.findByRole('alert');
  const panel = () => document.querySelector('.plugin-runtime')!;
  const first = () => document.querySelector('.plugin-section')!.compareDocumentPosition(panel()) === Node.DOCUMENT_POSITION_PRECEDING;
  expect(panel().contains(alert)).toBe(true);
  expect(first()).toBe(true);
  expect(button('修复')).toBeTruthy();
  await act(async () => { data.runtime.state = 'preparing'; data.revision++; publish(); });
  expect(await screen.findByRole('progressbar')).toBeTruthy();
  expect(first()).toBe(true);
  await act(async () => { data.runtime.state = 'ready'; data.revision++; publish(); });
  await waitFor(() => expect(first()).toBe(false));
  expect(screen.getByRole('button', { name: /插件运行环境/ }).getAttribute('aria-expanded')).toBe('false');
});
