import { CMD, tauriInvoke } from './commands';

export interface CatalogList {
  revision: number;
  primary: 'official' | 'custom' | 'disabled';
  sources: string[] | null;
}

export interface SyncReport {
  source_revision: number;
  count: number;
  updated: boolean;
  failures: { index: number; reason: 'address' | 'manifest' | 'license' }[];
  all_failed: boolean;
  failed_sources: number;
  graduated: string[];
  documents_only: boolean;
}

export const catalogSourcesApi = {
  list: () => tauriInvoke<CatalogList>(CMD.catalogSources, 5000),
  save: (revision: number, sources: string[], confirmed: boolean) =>
    tauriInvoke<CatalogList>(CMD.saveCatalogSources, null, { revision, sources, confirmed }),
  pick: () => tauriInvoke<string | null>(CMD.pickCatalogDocument, null),
  acknowledge: (token: number) => tauriInvoke<boolean>(CMD.acknowledgeCatalog, 3000, { token }),
};
