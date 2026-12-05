/**
 * 趋势榜榜单定义、数据源抓取与 L1/L2 索引缓存读取。
 */

import type { FetchTrendsOptions, TrendBoardId, TrendRepo, TrendsResult } from '../../types';
import { getDoforceUrl } from '../../config/projectConfig';
import { tauriApi } from '../api';
import { zlogWarn } from '../../lib/z-log';
import {
  buildDoforceCacheKey,
  buildTrendsCacheKey,
  getDbTrendCache,
  getDoforceInflight,
  readDoforceShared,
  readTrendsCache,
  saveDbTrendCache,
  setDoforceInflight,
  sweepExpiredTrendsCache,
  writeDoforceShared,
  writeTrendsCache,
} from './cache';
import { sweepExpiredTrendEnrichCache } from './enrich';
import {
  classifyTrendsError,
  compareStarsGainedDesc,
  doforceRetryDelayMs,
  errorStatusOf,
  mapDoforceItem,
  mapGitHubSearchItem,
  parseTrendingHtml,
  sortByHealthyScore,
} from './parse';

type TimeBoardId = 'daily' | 'weekly' | 'monthly';
type TrendGainKey = 'today' | 'week' | 'month';

/** Board → trending `?since=` 参数的单一映射（SSOT）。 */
const TRENDING_SINCE: Record<TimeBoardId, 'daily' | 'weekly' | 'monthly'> = {
  daily: 'daily',
  weekly: 'weekly',
  monthly: 'monthly',
};

/** 当前合法 6 榜全集。 */
export const TREND_BOARD_IDS: readonly TrendBoardId[] = [
  'daily',
  'weekly',
  'monthly',
  'new',
  'rising',
  'healthy',
];

const BOARD_GAIN_KEY: Record<TrendBoardId, TrendGainKey> = {
  daily: 'today',
  weekly: 'week',
  monthly: 'month',
  new: 'week',
  rising: 'week',
  healthy: 'week',
};

/** gain 文案口径查询（BOARD_GAIN_KEY 的唯一出口）。 */
export function boardGainKey(board: TrendBoardId): TrendGainKey {
  return BOARD_GAIN_KEY[board];
}

function isTimeBoard(board: string): board is TimeBoardId {
  return board in TRENDING_SINCE;
}

/** 榜单名校验：仅接受当前合法 6 榜；非法输入返回 undefined（调用方拒绝）。 */
export function resolveTrendBoard(board: string): TrendBoardId | undefined {
  if (!(TREND_BOARD_IDS as readonly string[]).includes(board)) {
    return undefined;
  }
  return board as TrendBoardId;
}

/** 构造 trending 抓取 URL（language 走 `/trending/<lang>` 路径段，始终直连）。 */
function buildTrendingUrl(board: TimeBoardId, opts: FetchTrendsOptions = {}): string {
  const since = TRENDING_SINCE[board];
  const lang = opts.language?.trim();
  return lang && lang.toLowerCase() !== 'all'
    ? `https://github.com/trending/${encodeURIComponent(lang)}?since=${since}`
    : `https://github.com/trending?since=${since}`;
}

/** daily/weekly/monthly 主源：trending HTML（Rust 侧抓取，10s 超时）。 */
async function fetchTrendingRepos(
  board: TimeBoardId,
  opts: FetchTrendsOptions = {},
): Promise<TrendRepo[]> {
  const html = await tauriApi.fetchTrendsText(buildTrendingUrl(board, opts));
  return parseTrendingHtml(html);
}

/** doforce 主源：支持纯数组或 `{items|data|repos}` 包装结构。 */
async function fetchDoforceRepos(): Promise<TrendRepo[]> {
  const text = await tauriApi.fetchTrendsText(getDoforceUrl());
  const json: unknown = JSON.parse(text);
  const items = Array.isArray(json)
    ? json
    : (json as Record<string, unknown>)?.items ??
      (json as Record<string, unknown>)?.data ??
      (json as Record<string, unknown>)?.repos;
  if (!Array.isArray(items) || items.length === 0) {
    return [];
  }
  return items
    .map((it: Record<string, unknown>) => mapDoforceItem(it))
    .filter((item): item is TrendRepo => item !== null);
}

/** new 榜主源：GitHub Search（created:>6个月）。 */
async function fetchGitHubNewRepos(): Promise<TrendRepo[]> {
  const since = new Date(Date.now() - 182 * 24 * 3600 * 1000).toISOString().slice(0, 10);
  const url =
    `https://api.github.com/search/repositories` +
    `?q=${encodeURIComponent(`created:>${since}`)}&sort=stars&order=desc&per_page=20`;

  const text = await tauriApi.fetchTrendsText(url);
  const json: unknown = JSON.parse(text);
  const items = (json as Record<string, unknown>)?.items;
  if (!Array.isArray(items) || items.length === 0) {
    return [];
  }
  return items
    .map((it: Record<string, unknown>) => mapGitHubSearchItem(it))
    .filter((item): item is TrendRepo => item !== null);
}

async function runBoardFetch(
  board: TrendBoardId,
  source: string,
  load: () => Promise<TrendRepo[]>,
): Promise<TrendsResult> {
  try {
    const repos = await load();
    if (repos.length === 0) return { repos: [], status: 'empty', stale: false };
    return { repos, status: 'ok', stale: false };
  } catch (err) {
    const errorKind = classifyTrendsError(err);
    zlogWarn(
      `[trends] board=${board} source=${source} error kind=${errorKind} ` +
        `status=${errorStatusOf(err) ?? '-'} msg=${String((err as { message?: unknown })?.message ?? err)}`,
    );
    return { repos: [], status: 'error', errorKind, stale: false };
  }
}

type BoardHydratedListener = (board: string, key: string) => void;
const boardHydratedListeners = new Set<BoardHydratedListener>();

/** board 就绪订阅口：L1/L2/网络三路径统一 emit（对称就绪）。 */
export function subscribeBoardHydrated(fn: BoardHydratedListener): () => void {
  boardHydratedListeners.add(fn);
  return () => {
    boardHydratedListeners.delete(fn);
  };
}

function emitBoardHydrated(board: string, key: string): void {
  if (boardHydratedListeners.size === 0) return;
  for (const fn of [...boardHydratedListeners]) {
    try {
      fn(board, key);
    } catch {
      // 订阅失败不影响榜单返回
    }
  }
}

async function fetchBoardWithL2(
  board: TrendBoardId,
  key: string,
  load: () => Promise<TrendsResult>,
  opts: FetchTrendsOptions = {},
): Promise<TrendsResult> {
  if (!opts.forceRefresh) {
    const hit = readTrendsCache(key, board);
    if (hit) {
      emitBoardHydrated(board, key);
      return { repos: hit, status: 'ok', stale: false };
    }

    const dbHit = await getDbTrendCache(key, board);
    if (dbHit && dbHit.length > 0) {
      writeTrendsCache(key, dbHit);
      emitBoardHydrated(board, key);
      return { repos: dbHit, status: 'ok', stale: false };
    }
  }

  const result = await load();
  if (result.status === 'ok') {
    writeTrendsCache(key, result.repos);
    await saveDbTrendCache(key, board, result.repos);
    emitBoardHydrated(board, key);
    return result;
  }
  if (result.status === 'error') {
    const staleHit = await getDbTrendCache(key, board, { allowStale: true });
    if (staleHit && staleHit.length > 0) {
      writeTrendsCache(key, staleHit);
      emitBoardHydrated(board, key);
      return { repos: staleHit, status: 'ok', stale: true };
    }
  }
  return result;
}

async function fetchTimeBoardResult(board: TimeBoardId, opts: FetchTrendsOptions): Promise<TrendsResult> {
  const key = buildTrendsCacheKey(board, opts);
  return fetchBoardWithL2(
    board,
    key,
    () => runBoardFetch(board, 'trending-html', () => fetchTrendingRepos(board, opts)),
    opts,
  );
}

async function fetchNewBoardResult(opts: FetchTrendsOptions): Promise<TrendsResult> {
  const key = buildTrendsCacheKey('new', opts);
  return fetchBoardWithL2(
    'new',
    key,
    () => runBoardFetch('new', 'github-search', () => fetchGitHubNewRepos()),
    opts,
  );
}

const sleep = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

async function fetchDoforceWithRetry(): Promise<TrendRepo[]> {
  try {
    return await fetchDoforceRepos();
  } catch (err) {
    if (classifyTrendsError(err) !== 'rate-limited') throw err;
    const wait = doforceRetryDelayMs(err);
    if (wait === undefined) throw err;
    zlogWarn(`[trends] doforce 429 single retry after ${wait}ms`);
    await sleep(wait);
    return fetchDoforceRepos();
  }
}

async function fetchDoforceShared(opts: FetchTrendsOptions = {}): Promise<TrendRepo[]> {
  const forceRefresh = opts.forceRefresh;
  const key = buildDoforceCacheKey(opts);
  if (!forceRefresh) {
    const hit = readDoforceShared();
    if (hit) {
      emitBoardHydrated('doforce', key);
      return hit;
    }
    const inflight = getDoforceInflight();
    if (inflight) {
      return inflight;
    }
  }
  const slot: { current?: Promise<TrendRepo[]> } = {};
  slot.current = (async (): Promise<TrendRepo[]> => {
    try {
      if (!forceRefresh) {
        const dbHit = await getDbTrendCache(key, 'doforce');
        if (dbHit && dbHit.length > 0) {
          writeDoforceShared(dbHit);
          emitBoardHydrated('doforce', key);
          return dbHit;
        }
      }

      try {
        const repos = await fetchDoforceWithRetry();
        if (repos.length > 0) {
          writeDoforceShared(repos);
          await saveDbTrendCache(key, 'doforce', repos);
          emitBoardHydrated('doforce', key);
        }
        return repos;
      } catch (err) {
        const staleHit = await getDbTrendCache(key, 'doforce', { allowStale: true });
        if (staleHit && staleHit.length > 0) {
          writeDoforceShared(staleHit);
          emitBoardHydrated('doforce', key);
          return staleHit;
        }
        throw err;
      }
    } finally {
      if (getDoforceInflight() === slot.current) setDoforceInflight(undefined);
    }
  })();
  setDoforceInflight(slot.current);
  return slot.current;
}

async function fetchRisingBoardResult(opts: FetchTrendsOptions): Promise<TrendsResult> {
  return runBoardFetch('rising', 'doforce', async () => {
    const repos = await fetchDoforceShared(opts);
    if (repos.length === 0) return [];
    return [...repos].sort(compareStarsGainedDesc);
  });
}

async function fetchHealthyBoardResult(opts: FetchTrendsOptions): Promise<TrendsResult> {
  return runBoardFetch('healthy', 'doforce', async () => {
    const repos = await fetchDoforceShared(opts);
    if (repos.length === 0) return [];
    return sortByHealthyScore(repos);
  });
}

const STATIC_BOARD_FETCHERS: Record<string, (opts: FetchTrendsOptions) => Promise<TrendsResult>> = {
  new: fetchNewBoardResult,
  rising: fetchRisingBoardResult,
  healthy: fetchHealthyBoardResult,
};

/** 趋势榜单唯一抓取入口（L1/L2/网络三路径对称 emit `subscribeBoardHydrated`）。 */
export async function fetchTrendsResult(
  board: TrendBoardId,
  opts: FetchTrendsOptions = {},
): Promise<TrendsResult> {
  sweepExpiredTrendsCache();
  sweepExpiredTrendEnrichCache();
  if (isTimeBoard(board)) {
    return fetchTimeBoardResult(board, opts);
  }
  const fetcher = STATIC_BOARD_FETCHERS[board];
  if (fetcher) return fetcher(opts);
  throw new Error(`[trends] unknown board: ${String(board)}`);
}
