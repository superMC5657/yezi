import { expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { installDemoMock } from './tauri-mock';
import { resetDemoStore } from './demoState';
import type { InstalledApp } from '../types';
import type { ActionPreview, UninstallOutcome } from '../services/api/installer';

it('demo keeps the file name on update and rejects revoked or replayed tokens', async () => {
  installDemoMock();
  resetDemoStore();
  vi.useFakeTimers();
  try {
    const appId = 'sample/tool';
    const install = invoke<InstalledApp>('install_app', {
      appId, assetName: 'tool.zip', customInstallDir: '/demo/bin', singleFileName: 'jg',
    });
    await vi.runAllTimersAsync();
    expect((await install).install_path).toBe('/demo/bin/jg');
    const plan = await invoke<ActionPreview>('preview_action', { id: appId, action: 'path_add' });
    await invoke('revoke_review', { token: plan.token });
    await expect(invoke('apply_action', { token: plan.token })).rejects.toBeTruthy();
    const old = await invoke<ActionPreview>('uninstall_app', { appId });
    const upgrade = invoke<InstalledApp>('install_app', { appId, mode: 'update' });
    await vi.runAllTimersAsync();
    expect((await upgrade).install_path).toBe('/demo/bin/jg');
    await expect(invoke('uninstall_app', { appId, token: old.token })).rejects.toBeTruthy();
    const preview = await invoke<UninstallOutcome>('uninstall_app', { appId });
    expect(preview.kind).toBe('confirm');
    if (preview.kind !== 'confirm') throw new Error('preview required');
    await expect(invoke('open_leftover_directory', { token: preview.token, id: 0 }))
      .rejects.toThrow('No demo leftover scan');
    const confirmation = { appId, token: preview.token, purge: false };
    expect(await invoke('uninstall_app', confirmation)).toMatchObject({ kind: 'done', candidates: [] });
    await expect(invoke('uninstall_app', confirmation)).rejects.toBeTruthy();
    expect(await invoke('uninstall_history_page', { offset: 0, count: 20 })).toContainEqual(
      expect.objectContaining({ app_id: appId, target: '/demo/bin/jg' }),
    );
  } finally {
    vi.useRealTimers();
  }
});
