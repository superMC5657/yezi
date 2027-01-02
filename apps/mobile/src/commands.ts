import { invoke } from '@tauri-apps/api/core';

export interface CatalogRow {
  id: string;
  name: string;
  description: string;
  description_en?: string;
  source: string;
  latest_version?: string;
  released_at?: string | null;
  platforms?: string[];
  /** `none` is confirmed to ship no packages, `unknown` has not been looked up. */
  platform_state?: 'known' | 'none' | 'unknown';
  added_at?: string;
  category?: string;
  stars?: number;
  cataloged?: boolean;
  /** The repository card has not arrived, so an empty description says nothing yet. */
  needs_card?: boolean;
  forge?: string;
  /** Commercial product this app replaces, when that is why it matched. */
  alternative?: string;
}

export type Capabilities = Readonly<{
  platform: 'android' | 'ios';
  device: boolean;
  apk_download: boolean;
  query: boolean;
  install: 'unsupported' | 'global' | 'source' | 'failed';
  uninstall: boolean;
  system_theme: boolean;
  system_proxy: boolean;
  documents: boolean;
  copy_verification: boolean;
  open_verification: boolean;
  export_files: boolean;
  open_links: boolean;
  clipboard: boolean;
}>;

export interface StartupSnapshot {
  readonly capabilities: Capabilities;
  generation: number;
  appearance?: import('./appearance').Appearance;
  startup_catalog_sync_token?: number | null;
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
  categories: 'browse_categories',
  searchHistory: 'search_history',
  searchOnline: 'search_online',
  trendBoard: 'trend_board',
  trendCards: 'trend_cards',
  platforms: 'app_platforms',
  favorites: 'favorite_apps',
  toggle: 'toggle_favorite',
  detail: 'browse_detail',
  actions: 'app_actions',
  icon: 'catalog_icon',
  confirmedIcons: 'confirmed_icons',
  iconSource: 'icon_source',
  similar: 'similar_apps',
  recentViews: 'recent_views',
  readme: 'readme_page',
  prepareReadme: 'prepare_readme',
  readmeImage: 'readme_image',
  handOff: 'hand_off',
  exports: 'file_exports',
  startExport: 'start_file_export',
  cancelExport: 'cancel_file_export',
  stopSaving: 'stop_saving_export',
  saveExport: 'save_file_export',
  downloads: 'apk_downloads',
  startDownload: 'start_apk_download',
  cancelDownload: 'cancel_apk_download',
  installs: 'apk_installs',
  previewInstall: 'preview_apk_install',
  previewLink: 'preview_apk_link',
  manage: 'manage_apk',
  checkUpdates: 'check_apk_updates',
  saveAppearance: 'save_appearance',
  settingsAnchor: 'settings_anchor',
  applyTheme: 'apply_theme',
  networkSettings: 'network_settings',
  switchMirror: 'switch_mirror',
  testProxy: 'test_proxy',
  catalogSources: 'catalog_sources',
  saveCatalogSources: 'save_catalog_sources',
  pickCatalogDocument: 'pick_catalog_document',
  acknowledgeCatalog: 'acknowledge_catalog',
  install: 'install_apk',
  installSettings: 'install_settings',
  installPermission: 'install_permission',
  account: 'mobile_account',
  accountAction: 'account_action',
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

// A read started before a write settled may still carry a pre-commit value.
let appearanceRevision = 0;
let settingsGeneration = 0;

export const commands = {
  get appearanceRevision() { return appearanceRevision; },
  settingsImported() {
    settingsGeneration++;
  },
  async startup() {
    const before = appearanceRevision;
    const generation = settingsGeneration;
    const snapshot = await tauriInvoke<StartupSnapshot>(CMD.startup, 12_000);
    return generation === settingsGeneration && before === appearanceRevision ? snapshot : { ...snapshot, appearance: undefined };
  },
  async saveAppearance(key: string, value: string) {
    const generation = settingsGeneration;
    try {
      await tauriInvoke<void>(CMD.saveAppearance, null, { key, value });
    } finally {
      if (generation === settingsGeneration) appearanceRevision++;
    }
  },
  refresh: (reason: 'startup' | 'manual' | 'reconnect' | 'documents') =>
    tauriInvoke<import('./catalogSourcesApi').SyncReport | null>(CMD.refresh, 18_000, { reason }),
  device: () => tauriInvoke<DeviceInfo | null>(CMD.device, 4_000),
  listenCatalog(changed: () => void) {
    const event = 'yezi://catalog-changed';
    window.addEventListener(event, changed);
    return () => window.removeEventListener(event, changed);
  },
};
