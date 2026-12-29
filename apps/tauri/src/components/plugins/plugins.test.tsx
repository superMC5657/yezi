import { webcrypto } from 'node:crypto';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import i18n from '../../i18n';
import { createPluginDemo, checkDemoReference } from '../../demo/handlers/runtime';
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
  await click('选择本地 ZIP');
  expect(await screen.findByText(/Worker 无法隔离数据/)).toBeTruthy();
  expect(screen.getByRole<HTMLInputElement>('checkbox').checked).toBe(false);
  expect(actions.every(a => a.action === 'snapshot')).toBe(true);
  await click('信任并安装');
  await click('启用');
  expect(await screen.findByText(command)).toBeTruthy();
  await click('设置');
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
  await click('停用');
  await waitFor(() => expect(screen.queryByText(command)).toBeNull());
  await click('设置');
  await click('卸载');
  fireEvent.click(screen.getByRole('checkbox'));
  await click('确认');
  expect(await screen.findByText('未安装插件')).toBeTruthy();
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
  await click('选择本地 ZIP');
  await screen.findByText('所选版本');
  expect(screen.getAllByText(/格式 · Markdown/)).toHaveLength(2);
  expect(document.querySelector('.modal-fill-height')).toBeTruthy();
  await click('返回');
  await click('设置');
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
  await screen.findByText('未安装插件');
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
