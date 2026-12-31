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

async function within<T>(request: Promise<T>, ms: number) {
  let timer: number | undefined;
  try {
    return await Promise.race([
      request,
      new Promise<never>((_, reject) => {
        timer = window.setTimeout(() => reject(new Error('IPC timeout')), ms);
      }),
    ]);
  } finally {
    window.clearTimeout(timer);
  }
}

export const commands = {
  startup: () => within(invoke<StartupSnapshot>('get_startup_snapshot'), 12_000),
  refresh: (forceRefresh: boolean) => within(invoke<void>('refresh_catalog', { forceRefresh }), 18_000),
  device: () => within(invoke<DeviceInfo | null>('device_info'), 4_000),
  listenCatalog(changed: () => void) {
    const event = 'yezi://catalog-changed';
    window.addEventListener(event, changed);
    return () => window.removeEventListener(event, changed);
  },
};
