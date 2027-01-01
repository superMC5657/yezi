// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { CatalogSources } from '../src/CatalogSources';
import { useStartup } from '../src/useStartup';
import type { SyncReport } from '../src/catalogSourcesApi';
import { browseAndroid, installAndroid, ios } from './platforms';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const documentKey = 'document:' + 'f'.repeat(64);
const url = 'https://extra.test/catalog.json';
const synced: SyncReport = {
  source_revision: 1,
  count: 129, updated: true, failures: [], all_failed: false, failed_sources: 0, graduated: [], documents_only: false,
};
const startup = vi.fn<() => Promise<unknown>>();
const save = vi.fn<(...args: unknown[]) => Promise<unknown>>();
const read = vi.fn<() => Promise<unknown>>();
const refresh = vi.fn<(...args: unknown[]) => Promise<unknown>>();
const pick = vi.fn<() => Promise<unknown>>();
const ack = vi.fn<(...args: unknown[]) => Promise<unknown>>();

beforeEach(() => {
  vi.resetAllMocks();
  startup.mockResolvedValue({ generation: 1, apps: [], capabilities: installAndroid });
  read.mockResolvedValue({ revision: 1, primary: 'official', sources: [] });
  pick.mockResolvedValue(documentKey);
  refresh.mockResolvedValue(synced);
  ack.mockResolvedValue(true);
  vi.mocked(invoke).mockImplementation(async (name, args) => {
    switch (name) {
      case 'get_startup_snapshot': return startup();
      case 'device_info': return null;
      case 'refresh_catalog': return refresh(args);
      case 'catalog_sources': return read();
      case 'save_catalog_sources': return save(args);
      case 'pick_catalog_document': return pick();
      case 'acknowledge_catalog': return ack(args);
      default: throw new Error(name);
    }
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function Harness() {
  return <CatalogSources startup={useStartup()} />;
}

const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => fireEvent.click(button(name));
const expand = async () => {
  render(<Harness />);
  click('展开收录清单');
  await screen.findByText(/官方源/);
};

it('requires trust for newly edited URLs, blocks duplicates and preserves a rejected draft', async () => {
  read.mockResolvedValue({ revision: 1, sources: [url] });
  save.mockRejectedValueOnce('local_failed').mockResolvedValueOnce({ revision: 2, sources: [url, url + '2'] });
  await expand();
  click('添加源');
  const input = screen.getByLabelText('额外源地址 2');
  fireEvent.change(input, { target: { value: 'file:///private.json' } });
  expect(button('保存并同步').hasAttribute('disabled')).toBe(true);
  fireEvent.change(input, { target: { value: url } });
  expect(screen.getByRole('alert').textContent).toContain('重复');
  fireEvent.change(input, { target: { value: url + '1' } });
  click('保存并同步');
  expect(screen.getByText(/不受官方审核/)).toBeTruthy();
  expect(save).not.toHaveBeenCalled();
  fireEvent.change(input, { target: { value: url + '2' } });
  expect(screen.queryByText(/不受官方审核/)).toBeNull();
  click('保存并同步');
  click('确认保存');
  await screen.findByText(/未保存/);
  expect(screen.getByDisplayValue(url + '2')).toBeTruthy();
  expect(refresh).toHaveBeenCalledTimes(1);
  click('确认保存');
  await waitFor(() => expect(refresh).toHaveBeenCalledTimes(2));
  expect(save).toHaveBeenLastCalledWith({ revision: 1, sources: [url, url + '2'], confirmed: true });
  expect(refresh).toHaveBeenLastCalledWith({ reason: 'manual' });
});

it('resets only an explicitly damaged list and preserves unavailable reads', async () => {
  read.mockRejectedValueOnce('db').mockResolvedValue({ revision: 8, sources: null });
  save.mockResolvedValue({ revision: 9, sources: [] });
  render(<Harness />);
  click('展开收录清单');
  await screen.findByText(/暂时无法读取/);
  expect(screen.queryByText('重置额外源')).toBeNull();
  click('重试');
  await screen.findByText(/列表损坏/);
  click('重置额外源');
  await screen.findByText('添加源');
  expect(save).toHaveBeenCalledWith({ revision: 8, sources: [], confirmed: false });
});

it('handles picker cancellation, revoked grants, same-document renewal and offline-only sync', async () => {
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
  pick.mockResolvedValueOnce(null).mockRejectedValueOnce('document_unavailable');
  save.mockResolvedValue({ revision: 2, sources: [documentKey] });
  refresh.mockResolvedValueOnce({ ...synced, source_revision: 2, failed_sources: 1, failures: [{ index: 1, reason: 'address' }],
    documents_only: true, all_failed: true }).mockResolvedValue({ ...synced, source_revision: 2, documents_only: true });
  await expand();
  await act(async () => { click('选择文档'); });
  expect(screen.queryByText('保存并同步')).toBeNull();
  click('选择文档');
  await screen.findByText(/无法读取文档/);
  click('选择文档');
  await screen.findByText(/本地文档/);
  click('保存并同步');
  click('确认保存');
  await screen.findByText(/恢复授权/);
  expect(save).toHaveBeenCalledWith({ revision: 1, sources: [documentKey], confirmed: true });
  expect(refresh).toHaveBeenCalledWith({ reason: 'documents' });
  click('重新选择文档 1');
  await screen.findByText(/同步完成/);
  expect(refresh).toHaveBeenCalledTimes(2);
  expect(save).toHaveBeenCalledTimes(1);
  expect(pick).toHaveBeenCalledTimes(4);
});

it('removes without re-confirming and shows partial results without repeating the sync', async () => {
  read.mockResolvedValue({ revision: 1, sources: [url, documentKey] });
  save.mockResolvedValue({ revision: 2, sources: [url] });
  let finish!: () => void;
  refresh.mockResolvedValueOnce(synced).mockImplementationOnce(() => new Promise(resolve => {
    finish = () => resolve({ ...synced, source_revision: 2, failed_sources: 1, failures: [{ index: 1, reason: 'manifest' }] });
  }));
  await expand();
  click('移除第 2 个额外源');
  click('保存并同步');
  await screen.findByText('同步中...');
  click('收起收录清单');
  click('展开收录清单');
  expect(save).toHaveBeenCalledWith({ revision: 1, sources: [url], confirmed: false });
  expect(button('同步中...').hasAttribute('disabled')).toBe(true);
  await act(async () => finish());
  expect(screen.getByText(/请检查清单格式/)).toBeTruthy();
  expect(refresh).toHaveBeenCalledTimes(2);
});

it('does not let pre-import reads, saves or refresh receipts replace imported settings', async () => {
  read.mockResolvedValueOnce({ revision: 1, sources: [url] }).mockResolvedValue({ revision: 3, sources: [url + '3'] });
  let finish!: () => void;
  save.mockImplementationOnce(() => new Promise(resolve => { finish = () => resolve({ revision: 2, sources: [] }); }));
  await expand();
  click('移除第 1 个额外源');
  click('保存并同步');
  await act(async () => { window.dispatchEvent(new Event('yezi://settings-changed')); });
  await act(async () => finish());
  expect(screen.getByDisplayValue(url + '3')).toBeTruthy();
  expect(refresh).toHaveBeenCalledTimes(1);
  refresh.mockImplementationOnce(() => new Promise(resolve => { finish = () => resolve({ ...synced, count: 999 }); }));
  click('立即同步');
  await act(async () => { window.dispatchEvent(new Event('yezi://settings-changed')); });
  await act(async () => finish());
  expect(screen.queryByText(/999/)).toBeNull();
});

it('acknowledges only a usable current snapshot, ignoring delayed reads after an import', async () => {
  startup.mockResolvedValueOnce({ generation: 1, startup_catalog_sync_token: 3 })
    .mockResolvedValueOnce({ generation: 2, apps: [], startup_catalog_sync_token: 5 });
  await expand();
  expect(ack).not.toHaveBeenCalled();
  let finish!: () => void;
  startup.mockImplementationOnce(() => new Promise(resolve => {
    finish = () => resolve({ generation: 1, apps: [], startup_catalog_sync_token: 3 });
  }));
  await act(async () => { window.dispatchEvent(new Event('orientationchange')); });
  await act(async () => { window.dispatchEvent(new Event('yezi://settings-changed')); });
  await act(async () => finish());
  expect(ack).toHaveBeenCalledTimes(1);
  expect(ack).toHaveBeenCalledWith({ token: 5 });
});

it.each(['custom', 'disabled'])('does not promise an official seed for a %s primary catalog', async primary => {
  read.mockResolvedValue({ revision: 1, primary, sources: [] });
  render(<Harness />);
  click('展开收录清单');
  await screen.findByText(primary === 'custom' ? '自定义主清单' : '主清单已关闭');
  expect(screen.queryByText(/内置种子/)).toBeNull();
});

it.each(['before', 'after', 'current', 'failure'])('syncs the newly saved list once when reconnect finishes %s', async order => {
  const online = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
  let commit!: () => void;
  let receive!: () => void;
  save.mockImplementationOnce(() => new Promise(resolve => {
    commit = () => resolve({ revision: 2, primary: 'official', sources: [url] });
  }));
  refresh.mockImplementationOnce(() => new Promise((resolve, reject) => {
    receive = () => order === 'failure' ? reject('old list') :
      resolve({ ...synced, source_revision: order === 'current' ? 2 : 1 });
  })).mockResolvedValue({ ...synced, source_revision: 2 });
  await expand();
  click('添加源');
  fireEvent.change(screen.getByLabelText('额外源地址 1'), { target: { value: url } });
  click('保存并同步');
  click('确认保存');
  online.mockReturnValue(true);
  fireEvent(window, new Event('online'));
  expect(refresh).toHaveBeenCalledWith({ reason: 'reconnect' });
  if (order === 'before') await act(async () => receive());
  await act(async () => commit());
  if (order !== 'before') await act(async () => receive());
  await screen.findByText(/同步完成/);
  expect(refresh).toHaveBeenCalledTimes(order === 'current' ? 1 : 2);
  if (order !== 'current') expect(refresh).toHaveBeenLastCalledWith({ reason: 'manual' });
});

it('counts the rendered draft rows and restores the saved count on cancel', async () => {
  read.mockResolvedValue({ revision: 1, primary: 'official', sources: [url] });
  await expand();
  const badge = () => document.querySelector('.count-badge')?.textContent;
  expect(badge()).toBe('1');
  click('移除第 1 个额外源');
  expect(badge()).toBeUndefined();
  click('取消');
  expect(badge()).toBe('1');
  click('添加源');
  expect(badge()).toBe('2');
  click('取消');
  expect(badge()).toBe('1');
});

it.each([true, false])('checks a newly saved document offline after old reconnect succeeds=%s', async success => {
  const online = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
  let commit!: () => void;
  let receive!: () => void;
  save.mockImplementationOnce(() => new Promise(resolve => {
    commit = () => resolve({ revision: 2, primary: 'official', sources: [documentKey] });
  }));
  refresh.mockImplementationOnce(() => new Promise((resolve, reject) => {
    receive = () => success ? resolve(synced) : reject('offline');
  })).mockResolvedValue({ ...synced, source_revision: 2, documents_only: true });
  await expand();
  click('选择文档');
  await screen.findByText(/本地文档/);
  click('保存并同步');
  click('确认保存');
  online.mockReturnValue(true);
  fireEvent(window, new Event('online'));
  await act(async () => commit());
  online.mockReturnValue(false);
  fireEvent(window, new Event('offline'));
  await act(async () => receive());
  await screen.findByText(/离线，仅同步本地文档/);
  expect(refresh.mock.calls).toEqual([[{ reason: 'reconnect' }], [{ reason: 'documents' }]]);
});

it('manages remote sources without document access, retaining existing opaque entries', async () => {
  startup.mockResolvedValue({ generation: 1, apps: [], capabilities: ios });
  read.mockResolvedValue({ revision: 1, sources: [documentKey] });
  save.mockResolvedValue({ revision: 2, sources: [documentKey, url] });
  await expand();
  expect(screen.queryByText('选择文档')).toBeNull();
  expect(screen.queryByLabelText('重新选择文档 1')).toBeNull();
  expect(screen.getByText('此设备无法读取本地文档')).toBeTruthy();
  expect(document.body.innerHTML).not.toContain('ffffffff');
  click('添加源');
  fireEvent.change(screen.getByLabelText('额外源地址 2'), { target: { value: url } });
  click('保存并同步');
  click('确认保存');
  await waitFor(() => expect(refresh).toHaveBeenCalledTimes(2));
  expect(save).toHaveBeenCalledWith({ revision: 1, sources: [documentKey, url], confirmed: true });
  expect(pick).not.toHaveBeenCalled();
});

it.each([browseAndroid, installAndroid])('drops a stale picker receipt after replacing sources ($install)', async capabilities => {
  startup.mockResolvedValue({ generation: 1, apps: [], capabilities });
  read.mockResolvedValueOnce({ revision: 1, sources: [documentKey] }).mockResolvedValue({ revision: 2, sources: [url] });
  let finish!: () => void;
  pick.mockImplementationOnce(() => new Promise(resolve => { finish = () => resolve(documentKey); }));
  await expand();
  expect(document.body.innerHTML).not.toContain('ffffffff');
  click('重新选择文档 1');
  await act(async () => { window.dispatchEvent(new Event('yezi://catalog-changed')); });
  await act(async () => finish());
  expect(screen.getByDisplayValue(url)).toBeTruthy();
  expect(screen.queryByText(/本地文档/)).toBeNull();
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(save).not.toHaveBeenCalled();
});

it('keeps a retry when a stale picker reply is followed by a failed re-read', async () => {
  read.mockResolvedValueOnce({ revision: 1, sources: [documentKey] })
    .mockRejectedValueOnce('private')
    .mockResolvedValue({ revision: 2, sources: [url] });
  pick.mockRejectedValueOnce('sources_changed');
  await expand();
  click('重新选择文档 1');
  await screen.findByText(/暂时无法读取/);
  click('重试');
  await screen.findByDisplayValue(url);
  expect(screen.queryByText(/private|ffffffff/)).toBeNull();
  expect(save).not.toHaveBeenCalled();
});
