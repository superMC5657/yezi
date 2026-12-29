import { webcrypto } from 'node:crypto';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../../i18n';
import { createPluginDemo } from '../../demo/handlers/runtime';
import * as client from '../../services/api/client';
import * as api from '../../services/api/plugins';
import { CatalogCommands } from './Selection';

const a = { name: '甲', id: 'first/project' };
const b = { name: '乙', id: 'second/other' };
const c = { name: '丙', id: 'third/project' };
const command = '对比应用';
const id = 'test.catalog';
const plugin = createPluginDemo().choose().package;
plugin.manifest = {
  ...plugin.manifest, id, name: '对比工具', api: 2, settings: [], requires: ['catalog.selection', 'result.table'],
  permissions: { content: [], network: [] }, purpose: '比较公开信息', publisher: 'Studio',
  commands: [{ id: 'compare', title: command, location: 'app.detail.actions', result: 'table',
    input: { kind: 'catalog.selection', min: 2, max: 3, fields: ['license', 'latestVersion'] } }],
};
const current = { package: plugin, enabled: true, generation: 'generation', grants: [], settings: {} };
let snapshot: api.Snapshot;
let actions: api.Action[];
let onAction: (a: api.Action) => unknown;
let publish: () => void;

function dispatch(action: api.Action) {
  switch (action.action) {
    case 'snapshot': return structuredClone(snapshot);
    case 'catalog_context': return null;
    case 'catalog': return { current: a, items: [b, c], has_more: false };
    case 'select': return { plugin: current, command: 'compare', permit: 'once-only', granted: false, account: 'Demo', repo: '',
      selection: [
        { name: a.name, reference: 'r1', values: { license: 'MIT', latest_version: '2.1' } },
        { name: b.name, reference: 'r2', values: { license: 'MPL-2.0', latest_version: null } },
      ] };
    case 'run': return { type: 'table', receipt: 'result', valid_ms: 120000,
      columns: [{ key: 'version', title: '版本' }], rows: [
        { name: a.name, ref: 'r1', cells: { version: '2.1' } }, { name: b.name, ref: 'r2', cells: { version: null } },
      ] };
    case 'inspect': return action.reference
      ? { ...b, description: '乙的公开说明', release_repo: b.id, platforms: null, license: 'MPL-2.0', latest_version: null }
      : null;
    case 'cancel': return null;
    default: throw Error('Unexpected command');
  }
}
beforeEach(() => {
  vi.stubGlobal('crypto', webcrypto);
  actions = [];
  snapshot = createPluginDemo().dispatch({ action: 'snapshot' }) as api.Snapshot;
  snapshot.plugins[id] = structuredClone(current);
  onAction = dispatch;
  vi.spyOn(api, 'observePlugins').mockImplementation(async callback => { publish = callback; return () => {}; });
  vi.spyOn(client, 'tauriInvoke').mockImplementation(async (cmd, args = {}) => {
    if (cmd !== 'plugin_action') throw Error(cmd);
    const action = args.payload as api.Action;
    actions.push(action);
    return await onAction(action) as never;
  });
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const button = (name: string) => screen.getByRole<HTMLButtonElement>('button', { name });
async function click(name: string) {
  await waitFor(() => expect(button(name).disabled).toBe(false));
  button(name).focus();
  fireEvent.click(button(name));
}
async function open() {
  await click('插件');
  await click(command);
  await screen.findByRole('button', { name: '选择 · 乙' });
}

it('pins the current app and discloses only the requested fields before a one-time run', async () => {
  const view = render(<CatalogCommands current={a.id} />);
  await open();
  expect(button('预览分享内容').disabled).toBe(true);
  expect(screen.queryByRole('button', { name: '移除 · 甲' })).toBeNull();
  await click('选择 · 乙');
  await click('预览分享内容');
  expect(await screen.findByText('MPL-2.0')).toBeTruthy();
  expect(screen.getByText('暂无数据')).toBeTruthy();
  expect(screen.queryByRole('combobox')).toBeNull();
  expect(screen.queryByText('已知支持平台')).toBeNull();
  expect(screen.getByText('Studio')).toBeTruthy();
  const preview = actions.find(x => x.action === 'select')!;
  expect(preview.items).toEqual([a.id, b.id]);
  expect(actions.some(x => x.action === 'run')).toBe(false);
  await click('编辑选择');
  expect(button('移除 · 乙')).toBeTruthy();
  expect(actions).toContainEqual({ action: 'cancel', request: preview.request });
  await click('预览分享内容');
  await click('允许并运行');
  expect(await screen.findByRole('table')).toBeTruthy();
  expect(actions.filter(x => x.action === 'run')).toEqual([{ action: 'run', permit: 'once-only', access: 'once' }]);
  const owner = actions.filter(x => x.action === 'select').at(-1)!.request;
  expect(owner).not.toBe(preview.request);
  await click('查看详情 · 乙');
  expect(await screen.findByText('乙的公开说明')).toBeTruthy();
  expect(actions).toContainEqual({ action: 'inspect', request: owner, receipt: 'result', reference: 'r2' });
  await click('返回结果');
  await waitFor(() => expect(document.activeElement).toBe(button('查看详情 · 乙')));
  expect(actions).toContainEqual({ action: 'inspect', request: owner, receipt: 'result' });
  view.unmount();
  expect(actions).toContainEqual({ action: 'cancel', request: owner });
});

it('ignores stale local pages, preserves choices, and cancels late previews on account changes', async () => {
  let finish!: (v: unknown) => void;
  const slow = new Promise(resolve => { finish = resolve; });
  let deliver!: (v: unknown) => void;
  const late = new Promise(resolve => { deliver = resolve; });
  onAction = action => {
    if (action.action === 'select') return late;
    if (action.action !== 'catalog') return dispatch(action);
    if (action.query === 'slow') return slow;
    if (action.query === 'third') return { current: a, items: [c], has_more: false };
    return { current: a, items: action.page === 0 ? [b] : [c], has_more: action.page === 0 };
  };
  render(<CatalogCommands current={a.id} />);
  await open();
  await click('选择 · 乙');
  await click('下一页');
  await click('选择 · 丙');
  expect(button('移除 · 乙')).toBeTruthy();
  await click('移除 · 丙');
  const input = screen.getByRole('searchbox');
  fireEvent.change(input, { target: { value: 'slow' } });
  await waitFor(() => expect(actions).toContainEqual({ action: 'catalog', current: a.id, query: 'slow', page: 0 }));
  fireEvent.change(input, { target: { value: 'third' } });
  await screen.findByRole('button', { name: '选择 · 丙' });
  await act(async () => finish({ current: a, items: [], has_more: true }));
  expect(button('选择 · 丙')).toBeTruthy();
  await click('预览分享内容');
  const pending = actions.find(x => x.action === 'select')!;
  expect(pending.items).toEqual([a.id, b.id]);
  act(() => { window.dispatchEvent(new Event('yezi:oauth-changed')); });
  await act(async () => deliver(dispatch(pending)));
  expect(actions).toContainEqual({ action: 'cancel', request: pending.request });
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(actions.some(x => x.action === 'run')).toBe(false);
});

it('keeps an invalidated child from revealing a previous result and lets the user edit', async () => {
  onAction = action => {
    if (action.action === 'inspect' && !action.reference) throw 'expired';
    return dispatch(action);
  };
  render(<CatalogCommands current={a.id} />);
  await open();
  await click('选择 · 乙');
  await click('预览分享内容');
  await click('允许并运行');
  await click('查看详情 · 乙');
  await click('返回结果');
  expect((await screen.findByRole('alert')).textContent).toContain('重新预览');
  expect(screen.queryByRole('table')).toBeNull();
  await click('编辑选择');
  expect(button('移除 · 乙')).toBeTruthy();
  await click('预览分享内容');
  await click('允许并运行');
  await screen.findByRole('table');
  snapshot.plugins[id].generation = 'replaced';
  await act(async () => { await publish(); });
  await waitFor(() => expect(screen.queryByRole('table')).toBeNull());
  expect(button(command)).toBeTruthy();
});

it('preserves result focus when the clipboard falls back just as a detail opens', async () => {
  let fail!: () => void;
  const denied = new Promise<void>((_, reject) => { fail = () => reject(new Error('clipboard unavailable')); });
  vi.stubGlobal('navigator', { clipboard: { writeText: () => denied } });
  const legacy = document.execCommand;
  document.execCommand = () => { document.querySelector('textarea')?.focus(); return true; };
  try {
    render(<CatalogCommands current={a.id} />);
    await open();
    await click('选择 · 乙');
    await click('预览分享内容');
    await click('允许并运行');
    expect((await screen.findByRole('button', { name: '复制' })).closest('.modal-footer')).toBeTruthy();
    await click('复制');
    await click('查看详情 · 乙');
    await screen.findByText('乙的公开说明');
    const child = document.activeElement;
    await act(async () => { fail(); });
    expect(document.activeElement).toBe(child);
    expect(document.querySelector('textarea')).toBeNull();
    await click('返回结果');
    await waitFor(() => expect(document.activeElement).toBe(button('查看详情 · 乙')));
  } finally {
    document.execCommand = legacy;
  }
});

it('checks public provenance on menu open and ignores a previous application’s late reply', async () => {
  let release!: () => void;
  const first = new Promise<void>(resolve => { release = resolve; });
  onAction = action => {
    if (action.action === 'catalog_context') {
      if (action.current === a.id) return first;
      throw 'missing_evidence';
    }
    return dispatch(action);
  };
  const view = render(<CatalogCommands current={a.id} />);
  await click('插件');
  expect(button(command).disabled).toBe(true);
  view.rerender(<CatalogCommands current={b.id} />);
  await click('插件');
  expect((await screen.findByRole('alert')).textContent).toContain('无法核实');
  await act(async () => release());
  expect(button(command).disabled).toBe(true);
  expect(actions.some(x => ['catalog', 'select', 'run'].includes(x.action))).toBe(false);
});

it('keeps a failed second page, and disables execution on unsupported targets', async () => {
  let retries = 0;
  onAction = action => {
    if (action.action !== 'catalog') return dispatch(action);
    if (action.page === 1 && !retries++) throw 'io';
    return { current: a, items: action.page === 0 ? [b] : [c], has_more: action.page === 0 };
  };
  snapshot.runtime.state = 'unsupported';
  render(<CatalogCommands current={a.id} />);
  await open();
  await click('选择 · 乙');
  await click('下一页');
  await click('重试');
  expect(await screen.findByRole('button', { name: '选择 · 丙' })).toBeTruthy();
  await click('预览分享内容');
  expect((await screen.findByRole<HTMLButtonElement>('button', { name: '允许并运行' })).disabled).toBe(true);
  expect(actions.some(x => x.action === 'run')).toBe(false);
});
