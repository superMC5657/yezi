import { CMD, tauriInvoke, type CatalogRow } from './commands';
import { PLATFORM_IDS, matchPlatformSet, type PlatformId } from '../../tauri/src/lib/platformFilter';

export const WINDOWS = ['days7', 'days30', 'days90', 'released'] as const;
export const BOARDS = ['daily', 'weekly', 'monthly', 'new', 'rising', 'healthy'] as const;
export type Window = typeof WINDOWS[number];
export type Board = typeof BOARDS[number];
export type PlatformCounts = Partial<Record<PlatformId, number>>;

export interface LocalFilter {
  query: string;
  category: string;
  platforms: PlatformId[];
  window?: Window;
  sort: 'default' | 'date' | 'stars';
  ascending: boolean;
}

/** Platforms looked up for a catalog entry after a list was shown. The core filters and counts with them. */
export type FoundPlatforms = Pick<PlatformRow, 'id' | 'platforms'>;

export interface BrowsePage {
  items: CatalogRow[];
  total: number;
  has_more: boolean;
  /** Totals before the platform filter, so the panel stays stable while it is open. */
  matched: number;
  platform_counts: PlatformCounts;
  /** Entries whose platforms are still unknown. They count for no platform and stay in every selection. */
  unconfirmed: number;
}

export interface Categories {
  groups: { id: string; count: number; top: CatalogRow[] }[];
  total: number;
  matched: number;
  platform_counts: PlatformCounts;
}

/**
 * `cached` may answer with an older page and ask for a `revalidate`. `force` is an explicit new search.
 * `stored` only reads the cache, so restoring a page never starts a search.
 */
export type OnlineMode = 'cached' | 'revalidate' | 'force' | 'stored';
/** Why a remote read failed, as the core reports it for searches, boards and repository cards. */
export type FetchError = 'network' | 'timeout' | 'rate-limited' | 'unavailable';

export interface OnlinePage {
  items: CatalogRow[];
  page: number;
  has_more: boolean;
  /** Matches left out because the local results already list them. */
  duplicates: number;
  stale: boolean;
  /** Shown first from the cache. The caller should fetch it again. */
  revalidate: boolean;
  cached_at: number | null;
  error: FetchError | null;
}

export type CardError = FetchError | 'not-found';
/** A failed refresh may still return the card saved earlier. */
export interface CardReply {
  card?: CatalogRow;
  error?: CardError;
}

export interface TrendRow extends CatalogRow {
  stars_gained?: number;
  needs_card: boolean;
  /** The saved card is due for a check. It stays on screen meanwhile. */
  card_expired: boolean;
  /** Why the card could not be loaded or refreshed. */
  card_error?: CardError;
}

export interface TrendBoard {
  board: Board;
  /** The period `stars_gained` covers. The core knows it from the source of each board. */
  growth_period: 'today' | 'week' | 'month';
  status: 'ok' | 'empty' | 'error';
  error_kind: FetchError | null;
  stale: boolean;
  cached_at: number | null;
  items: TrendRow[];
}

export interface PlatformRow {
  id: string;
  state: NonNullable<CatalogRow['platform_state']>;
  platforms: string[];
}

export type HistoryChange = { record: string } | { remove: string } | 'clear';

export const discover = {
  browse: (filter: LocalFilter & { page: number; found: FoundPlatforms[] }) =>
    tauriInvoke<BrowsePage>(CMD.browse, 10_000, { filter }),
  categories: (platforms: PlatformId[], found: FoundPlatforms[]) =>
    tauriInvoke<Categories>(CMD.categories, 10_000, { platforms, found }),
  history: (change?: HistoryChange) => tauriInvoke<string[]>(CMD.searchHistory, null, { change: change ?? null }),
  online: (query: string, page: number, mode: OnlineMode) =>
    tauriInvoke<OnlinePage>(CMD.searchOnline, 42_000, { query, page, mode }),
  board: (board: Board | undefined, language: string, force: boolean) =>
    tauriInvoke<TrendBoard>(CMD.trendBoard, 78_000, { board: board ?? null, language: language || null, force }),
  cards: (board: Board, appIds: string[], force: boolean) =>
    tauriInvoke<CardReply[]>(CMD.trendCards, 48_000, { board, appIds, force }),
  platforms: (appIds: string[], force: boolean) =>
    tauriInvoke<PlatformRow[]>(CMD.platforms, 48_000, { appIds, force }),
};

const FETCH_ERRORS: FetchError[] = ['network', 'timeout', 'rate-limited', 'unavailable'];

/** A rejected call names its reason. An IPC timeout means the same to the user as a slow server. */
export function fetchError(error: unknown): FetchError {
  return error instanceof Error ? 'timeout' : FETCH_ERRORS.find(kind => kind === error) ?? 'unavailable';
}

/** Repositories outside the catalog form a group of their own. */
export const categoryOf = (row: CatalogRow) => row.cataloged === false ? 'uncataloged' : row.category;

export const unconfirmed = (row: CatalogRow) => row.platform_state === 'unknown';

/** A row without confirmed platforms stays visible and labelled unless nothing is selected. */
export function inPlatforms(row: CatalogRow, selected: ReadonlySet<PlatformId>) {
  return selected.size > 0 && (unconfirmed(row) || matchPlatformSet(row, selected));
}

/** Counts of the rows on the page. Unconfirmed platforms are never guessed. */
export function countPlatforms(rows: CatalogRow[]) {
  const counts: PlatformCounts = {};
  for (const id of PLATFORM_IDS) {
    counts[id] = rows.filter(row => !unconfirmed(row) && matchPlatformSet(row, new Set([id]))).length;
  }
  return counts;
}

export interface PlatformTotals {
  total: number;
  counts: PlatformCounts;
  unconfirmed: number;
}

/** Platform totals the core counted for the local results plus the remote rows. */
export function platformTotals(local: BrowsePage | undefined, remote: CatalogRow[]): PlatformTotals {
  const more = countPlatforms(remote);
  const counts: PlatformCounts = {};
  for (const id of PLATFORM_IDS) counts[id] = (local?.platform_counts[id] ?? 0) + (more[id] ?? 0);
  return {
    total: (local?.matched ?? 0) + remote.length, counts,
    unconfirmed: (local?.unconfirmed ?? 0) + remote.filter(unconfirmed).length,
  };
}
