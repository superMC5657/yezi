import { CMD, tauriInvoke, type CatalogRow } from './commands';

export interface Home {
  featured: CatalogRow[];
  recent: CatalogRow[];
  fallback: boolean;
}

export type ApkExclusion = 'not_apk' | 'bundle' | 'split' | 'checksum' | 'debug' | 'companion'
  | 'ambiguous_abi' | 'unsupported_abi' | 'device_unknown' | 'invalid_asset';

export interface ApkOptions {
  revision: string | null;
  abis: string[];
  system_version: string | null;
  package_name: string | null;
  package_source: 'official' | 'local' | null;
  recommended: string | null;
  candidates: { key: string; name: string; abi: string | null }[];
  excluded: { name: string; abi: string | null; reason: ApkExclusion }[];
  incomplete: boolean;
}

export interface Detail {
  app_id: string;
  release_repo: string;
  catalog_version?: string | null;
  catalog_released_at?: string | null;
  description: string;
  description_en?: string;
  version: string | null;
  released_at: string | null;
  changelog: string;
  status: 'uncached' | 'empty' | 'available' | 'unavailable';
  has_apk: boolean | null;
  apk?: ApkOptions | null;
  is_stale: boolean;
  cached_at: number | null;
}

export function usableApk(detail?: Detail) {
  if (detail?.status !== 'available' || detail.is_stale || detail.apk?.incomplete) return;
  return detail.apk?.revision ? detail.apk : undefined;
}

export const catalog = {
  home: (visitSeed: number) => tauriInvoke<Home>(CMD.home, 10_000, { visitSeed }),
  favorites: () => tauriInvoke<CatalogRow[]>(CMD.favorites, 10_000),
  toggle: (appId: string) => tauriInvoke<boolean>(CMD.toggle, null, { appId }),
  detail: (appId: string, mode: 'cached' | 'normal' | 'refresh') =>
    tauriInvoke<Detail>(CMD.detail, mode === 'cached' ? 10_000 : 32_000, { appId, mode }),
  icon: (appId: string, online: boolean) =>
    tauriInvoke<string | null>(CMD.icon, 18_000, { appId, online }),
};

/** The coordinates alone, for a repository whose details were read under another account. */
export function withoutDetails({ id, forge }: CatalogRow): CatalogRow {
  return { id, name: id.split('/').pop()!, description: '', source: 'unknown', cataloged: false, needs_card: true, forge };
}
