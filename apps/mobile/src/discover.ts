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

export interface BrowsePage {
  items: CatalogRow[];
  total: number;
  has_more: boolean;
  /** Totals before the platform filter, so the panel stays stable while it is open. */
  matched: number;
  platform_counts: PlatformCounts;
}

export interface Categories {
  groups: { id: string; count: number; top: CatalogRow[] }[];
  total: number;
  matched: number;
  platform_counts: PlatformCounts;
}

export type OnlineError = 'rate_limited' | 'network' | 'unavailable';

export interface OnlinePage {
  items: CatalogRow[];
  page: number;
  has_more: boolean;
  /** Matches left out because the local results already list them. */
  duplicates: number;
  stale: boolean;
  cached_at: number | null;
  error: OnlineError | null;
}

export type BoardError = 'network' | 'timeout' | 'rate-limited' | 'unavailable';

export interface TrendRow extends CatalogRow {
  stars_gained?: number;
  needs_card: boolean;
}

export interface TrendBoard {
  board: Board;
  status: 'ok' | 'empty' | 'error';
  error_kind: BoardError | null;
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
  browse: (filter: LocalFilter & { page: number }) => tauriInvoke<BrowsePage>(CMD.browse, 10_000, { filter }),
  categories: (platforms: PlatformId[]) => tauriInvoke<Categories>(CMD.categories, 10_000, { platforms }),
  history: (change?: HistoryChange) => tauriInvoke<string[]>(CMD.searchHistory, null, { change: change ?? null }),
  online: (query: string, page: number, force: boolean) =>
    tauriInvoke<OnlinePage>(CMD.searchOnline, 42_000, { query, page, force }),
  board: (board: Board | undefined, language: string, force: boolean) =>
    tauriInvoke<TrendBoard>(CMD.trendBoard, 78_000, { board: board ?? null, language: language || null, force }),
  cards: (board: Board, appIds: string[], force: boolean) =>
    tauriInvoke<(CatalogRow | null)[]>(CMD.trendCards, 48_000, { board, appIds, force }),
  platforms: (appIds: string[], force: boolean) =>
    tauriInvoke<PlatformRow[]>(CMD.platforms, 48_000, { appIds, force }),
};

export function onlineError(error: unknown): OnlineError {
  return error === 'rate_limited' || error === 'network' ? error
    : error instanceof Error ? 'network' : 'unavailable';
}

const unconfirmed = (row: CatalogRow) => row.platform_state === 'unknown';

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

export function addCounts(a: PlatformCounts, b: PlatformCounts) {
  const sum: PlatformCounts = {};
  for (const id of PLATFORM_IDS) sum[id] = (a[id] ?? 0) + (b[id] ?? 0);
  return sum;
}
