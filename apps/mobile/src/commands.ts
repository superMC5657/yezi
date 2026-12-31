import { invoke } from '@tauri-apps/api/core';

export interface CatalogRow {
  id: string;
  name: string;
  description: string;
  source: string;
  latest_version?: string;
  released_at?: string | null;
  platforms?: string[];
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

export const CMD = {
  startup: 'get_startup_snapshot',
  refresh: 'refresh_catalog',
  device: 'device_info',
  home: 'browse_home',
  browse: 'browse_apps',
  favorites: 'favorite_apps',
  toggle: 'toggle_favorite',
  detail: 'browse_detail',
  icon: 'catalog_icon',
  downloads: 'apk_downloads',
  startDownload: 'start_apk_download',
  cancelDownload: 'cancel_apk_download',
  installs: 'apk_installs',
  previewInstall: 'preview_apk_install',
  previewLink: 'preview_apk_link',
  manage: 'manage_apk',
  checkUpdates: 'check_apk_updates',
  install: 'install_apk',
  installSettings: 'install_settings',
  installPermission: 'install_permission',
} as const;

export async function tauriInvoke<T>(command: typeof CMD[keyof typeof CMD], ms: number | null, args?: Record<string, unknown>) {
  // A local transaction must settle before the next write for this app.
  if (ms === null) return invoke<T>(command, args);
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
  refresh: (reason: 'startup' | 'manual' | 'reconnect') =>
    tauriInvoke<void>(CMD.refresh, 18_000, { reason }),
  device: () => tauriInvoke<DeviceInfo | null>(CMD.device, 4_000),
  listenCatalog(changed: () => void) {
    const event = 'yezi://catalog-changed';
    window.addEventListener(event, changed);
    return () => window.removeEventListener(event, changed);
  },
};
