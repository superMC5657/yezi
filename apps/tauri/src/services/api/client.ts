import { Channel, invoke } from '@tauri-apps/api/core';
import { zlogError } from '../../lib/z-log';

export const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export async function tauriInvoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (import.meta.env.DEV) {
    for (const key of Object.keys(args ?? {})) {
      if (key.includes('_')) zlogError(`[ipc-args] snake_case key "${key}" for cmd "${cmd}" — use camelCase`);
    }
  }
  if (isTauri) {
    return invoke<T>(cmd, args);
  }
  throw new Error('Not in Tauri environment');
}

/** 官方插件命令（`plugin:*`）透传入口，保留 `isTauri` 守卫与 camelCase 键检查。 */
export async function tauriInvokePlugin<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  return tauriInvoke<T>(cmd, args);
}

/** Construct the IPC progress receiver at the same boundary as invoke. */
export function createIpcChannel<T>(onMessage: (event: T) => void) {
  return new Channel<T>(onMessage);
}
