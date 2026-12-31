import { invoke } from '@tauri-apps/api/core';

export interface CatalogRow {
  id: string;
  name: string;
  description: string;
  source: string;
}

export interface StartupSnapshot {
  generation: number;
  apps?: CatalogRow[] | null;
  host_quotas?: unknown[] | null;
}

export interface DeviceInfo {
  system_version: string;
  abis: string[];
}

const CMD = {
  startup: 'get_startup_snapshot',
  refresh: 'refresh_catalog',
  device: 'device_info',
} as const;

async function tauriInvoke<T>(command: typeof CMD[keyof typeof CMD], ms: number, args?: Record<string, unknown>) {
  let timer: number | undefined;
  try {
    return await Promise.race([
      invoke<T>(command, args),
      new Promise<never>((_, reject) => {
        timer = window.setTimeout(() => reject(new Error('IPC timeout')), ms);
      }),
    ]);
  } finally {
    window.clearTimeout(timer);
  }
}

export const commands = {
  startup: () => tauriInvoke<StartupSnapshot>(CMD.startup, 12_000),
  refresh: (reason: 'startup' | 'manual' | 'reconnect') => tauriInvoke<void>(CMD.refresh, 18_000,
    reason === 'reconnect' ? { forceRefresh: false, afterReconnect: true } : { forceRefresh: reason === 'manual' }),
  device: () => tauriInvoke<DeviceInfo | null>(CMD.device, 4_000),
  listenCatalog(changed: () => void) {
    const event = 'yezi://catalog-changed';
    window.addEventListener(event, changed);
    return () => window.removeEventListener(event, changed);
  },
};
