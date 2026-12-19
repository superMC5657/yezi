import { expect, it, vi } from 'vitest';
import { zlogError } from '../../lib/z-log';
import { tauriInvoke } from './client';

vi.mock('../../lib/z-log', () => ({ zlogError: vi.fn() }));

it('reports snake_case request keys in development but not valid camelCase keys', async () => {
  await expect(tauriInvoke('get_app', { appId: 'x' })).rejects.toThrow('Not in Tauri environment');
  expect(zlogError).not.toHaveBeenCalled();
  await expect(tauriInvoke('get_app', { app_id: 'x' })).rejects.toThrow('Not in Tauri environment');
  expect(zlogError).toHaveBeenCalledOnce();
  expect(zlogError).toHaveBeenCalledWith(expect.stringContaining('[ipc-args] snake_case key "app_id"'));
});
