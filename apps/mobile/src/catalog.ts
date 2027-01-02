import { CMD, tauriInvoke, type CatalogRow } from './commands';
import type { FetchError } from './discover';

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

/** Facts about the repository itself. They do not depend on a release. */
export interface ProjectFacts {
  name: string;
  owner: string;
  repo: string;
  forge: string;
  forge_host: string;
  homepage: string | null;
  license: string;
  stars: number;
  forks: number;
  category: string;
  verified: boolean;
  cataloged: boolean;
  source: string | null;
  alternatives: string[];
  platforms: string[];
}

export interface ReleaseFile {
  /** Missing when the cached record cannot prove where the file comes from. */
  key: string | null;
  name: string;
  size: number | null;
  platform: string | null;
  arch: string | null;
  digest: 'published' | 'manifest' | 'absent' | 'conflict';
}

export interface ReleaseFiles {
  page: string | null;
  files: ReleaseFile[];
  incomplete: boolean;
  /** Where the host has transferred the release repository. Refreshing can't unlock its files. */
  moved_to?: string | null;
  /** Downloads carry no credentials, so these files are only on the release page. */
  private?: boolean;
}

/** `apk` suits this device, `export` can only be saved elsewhere. */
export type RowAction = 'apk' | 'export';

export interface Detail {
  app_id: string;
  project?: ProjectFacts | null;
  files?: ReleaseFiles | null;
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
  action?: RowAction | null;
  /** Why the host gave nothing newer. The rest is the copy on this device. */
  failure?: FetchError | null;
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
  actions: (appIds: string[]) => tauriInvoke<(RowAction | null)[]>(CMD.actions, 10_000, { appIds }),
  icon: (appId: string, online: boolean) =>
    tauriInvoke<string | null>(CMD.icon, 18_000, { appId, online }),
};

/**
 * What another account may keep of a row: everything for a catalog project, otherwise the coordinates alone.
 * A row that does not say whether it is in the catalog counts as outside it. So does the local library, which
 * may hold private repositories.
 */
export function bare(row: CatalogRow): CatalogRow {
  if (row.source !== 'local' && (row.cataloged === true || row.source === 'remote')) return row;
  const { id, forge } = row;
  const cataloged = row.source === 'local' ? undefined : row.cataloged;
  return { id, name: id.split('/').pop()!, description: '', source: 'unknown', cataloged, needs_card: true, forge };
}

/** Catalog projects are public, so their page survives an account change. */
export const isPublic = (row: CatalogRow) => bare(row) === row;
