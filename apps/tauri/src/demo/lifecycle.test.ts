import { expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { installDemoMock } from './tauri-mock';
import { demoStore, resetDemoStore } from './demoState';
import type { InstalledApp } from '../types';
import type { ActionPreview, UninstallOutcome } from '../services/api/installer';

it('demo keeps the file name on update and rejects revoked or replayed tokens', async () => {
  installDemoMock();
  resetDemoStore();
  vi.useFakeTimers();
  try {
    const appId = 'sample/tool';
    const install = invoke<InstalledApp>('install_app', {
      appId, assetName: 'tool.zip', customInstallDir: '/demo/bin', placement: 'shared',
    });
    await vi.runAllTimersAsync();
    expect((await install).install_path).toBe('/demo/bin/tool.exe');
    const plan = await invoke<ActionPreview>('preview_action', { id: appId, action: 'path_add' });
    await invoke('revoke_review', { token: plan.token });
    await expect(invoke('apply_action', { token: plan.token })).rejects.toBeTruthy();
    expect(await invoke('tool_options', { appId })).toEqual({ terminal: true, actions: ['path_add'] });
    const command = await invoke<ActionPreview>('preview_action', { id: appId, action: 'path_add' });
    await invoke('apply_action', { token: command.token });
    expect(await invoke('tool_options', { appId })).toEqual({ terminal: true, actions: ['path_remove'] });
    const old = await invoke<ActionPreview>('uninstall_app', { appId });
    const upgrade = invoke<InstalledApp>('install_app', { appId, mode: 'update' });
    await vi.runAllTimersAsync();
    expect((await upgrade).install_path).toBe('/demo/bin/tool.exe');
    expect(await invoke('tool_options', { appId })).toEqual({ terminal: true, actions: ['path_remove'] });
    const detach = await invoke<ActionPreview>('preview_action', { id: appId, action: 'path_remove' });
    await invoke('apply_action', { token: detach.token });
    expect(await invoke('tool_options', { appId })).toEqual({ terminal: true, actions: ['path_add'] });
    await expect(invoke('uninstall_app', { appId, token: old.token })).rejects.toBeTruthy();
    const preview = await invoke<UninstallOutcome>('uninstall_app', { appId });
    expect(preview.kind).toBe('confirm');
    if (preview.kind !== 'confirm') throw new Error('preview required');
    await expect(invoke('open_leftover_directory', { token: preview.token, id: 0 }))
      .rejects.toThrow('No demo leftover scan');
    const confirmation = { appId, token: preview.token, purge: false };
    expect(await invoke('uninstall_app', confirmation)).toMatchObject({ kind: 'done', candidates: [] });
    await expect(invoke('uninstall_app', confirmation)).rejects.toBeTruthy();
    expect(await invoke('uninstall_history_page', { offset: 0, count: 20 })).toEqual([
      expect.objectContaining({ app_id: appId, target: '/demo/bin/tool.exe', action: 'uninstall' }),
      expect.objectContaining({ target: '/demo/bin/tool.exe', action: 'update', status: 'completed' }),
      expect.objectContaining({ target: '/demo/bin/tool.exe', action: 'install', status: 'completed' }),
    ]);
  } finally {
    vi.useRealTimers();
  }
});

it('requests separate file permissions and never uninstalls when applying a grant', async () => {
  installDemoMock();
  resetDemoStore();
  const appId = 'org/tool';
  demoStore().installed = [{
    app_id: appId, app_name: 'Tool', version: '1', installed_at: 1,
    install_method: 'portable_binary', install_scope: 'external_inplace',
    install_path: '/demo/bin/tool.exe', asset_name: 'tool', asset_sha256: '',
  }];
  const preview = (action: string) => invoke<ActionPreview | null>('preview_file_consent', { appId, action });
  const onlyRemoval = await preview('allow_removal');
  await invoke('apply_action', { token: onlyRemoval!.token });
  expect(await invoke('tool_options', { appId })).toEqual({
    terminal: false, actions: ['bind_file', 'revoke_removal'],
  });
  const undo = await invoke<ActionPreview>('preview_action', { id: appId, action: 'revoke_removal' });
  await invoke('apply_action', { token: undo.token });
  const binding = await preview('bind_file');
  expect(binding?.target).toBe('/demo/bin/tool.exe');
  await invoke('apply_action', { token: binding!.token });
  expect(await preview('bind_file')).toBeNull();
  await expect(invoke('uninstall_app', { appId })).rejects.toThrow('Permission required');
  const grant = await preview('allow_removal');
  await invoke('apply_action', { token: grant!.token });
  expect(await preview('allow_removal')).toBeNull();
  expect(await invoke('uninstall_app', { appId })).toMatchObject({
    kind: 'confirm', external_single_file: true, target: '/demo/bin/tool.exe',
  });
  expect(demoStore().installed).toHaveLength(1);
  const revoke = await invoke<ActionPreview>('preview_action', { id: appId, action: 'revoke_removal' });
  await invoke('apply_action', { token: revoke.token });
  expect(await preview('bind_file')).toBeNull();
  expect(await preview('allow_removal')).toBeTruthy();
});

it('demo uses the shared update IPC shape and cancels, retries and restarts without system actions', async () => {
  installDemoMock();
  const { checkClientUpdate, cancelClientUpdate, downloadClientUpdate, restartClientUpdate } =
    await import('../services/clientUpdate');
  const fetch = vi.fn();
  vi.stubGlobal('fetch', fetch);
  vi.useFakeTimers();
  try {
    const reply = await checkClientUpdate();
    if (reply.kind !== 'core' || reply.result.kind !== 'available') throw new Error('Demo update missing');
    const id = reply.result.id;
    const first = downloadClientUpdate(id, () => undefined);
    expect(await cancelClientUpdate(id + 1)).toBe(false);
    expect(await cancelClientUpdate(id)).toBe(true);
    await vi.runAllTimersAsync();
    expect(await first).toEqual({ kind: 'cancelled' });
    const progress: number[] = [];
    const retry = downloadClientUpdate(id, event => progress.push(event.downloaded));
    await vi.runAllTimersAsync();
    expect(await retry).toEqual({ kind: 'ready' });
    expect(progress).toEqual([0, 256, 512, 768, 1024]);
    await restartClientUpdate();
    expect(await checkClientUpdate()).toMatchObject({ kind: 'core', result: { kind: 'latest' } });
    expect(fetch).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  }
});
