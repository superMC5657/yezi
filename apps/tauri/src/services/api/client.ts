import { hasTauriBridge } from '../tauriRuntime';
import { Channel, invoke } from '@tauri-apps/api/core';
import { zlogError } from '../../lib/z-log';

export const isTauri = hasTauriBridge();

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

/** Construct the IPC progress receiver at the same boundary as invoke. */
export function createIpcChannel<T>(onMessage: (event: T) => void) {
  return new Channel<T>(onMessage);
}
