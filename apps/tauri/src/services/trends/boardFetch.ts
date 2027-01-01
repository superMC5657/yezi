/**
 * 趋势榜榜单定义、后端抓取调度与 L1 内存缓存。
 */

import type {
  FetchTrendsOptions,
  TrendBoardId,
  TrendRepo,
  TrendRepoResponseItem,
  TrendsResult,
} from '../../types';
import { tauriApi } from '../api';
import { zlogWarn } from '../../lib/z-log';
import {
  buildTrendsCacheKey,
  readTrendsCache,
  sweepExpiredTrendsCache,
  writeTrendsCache,
} from './cache';
import { sweepExpiredTrendEnrichCache } from './enrich';

type TrendGainKey = 'today' | 'week' | 'month';

/** 当前合法 6 榜全集。 */
export const TREND_BOARD_IDS: readonly TrendBoardId[] = [
  'daily',
  'weekly',
  'monthly',
  'new',
  'rising',
  'healthy',
];

/** 上升最快和健康度的来源报告今日增量，与核心 `TrendBoardId::growth_period` 一致。 */
const BOARD_GAIN_KEY: Record<TrendBoardId, TrendGainKey> = {
  daily: 'today',
  weekly: 'week',
  monthly: 'month',
  new: 'week',
  rising: 'today',
  healthy: 'today',
};

/** gain 文案口径查询（BOARD_GAIN_KEY 的唯一出口）。 */
export function boardGainKey(board: TrendBoardId): TrendGainKey {
  return BOARD_GAIN_KEY[board];
}

/** 榜单名校验：仅接受当前合法 6 榜；非法输入返回 undefined（调用方拒绝）。 */
export function resolveTrendBoard(board: string): TrendBoardId | undefined {
  if (!(TREND_BOARD_IDS as readonly string[]).includes(board)) {
    return undefined;
  }
  return board as TrendBoardId;
}

type BoardHydratedListener = (board: string, key: string) => void;
const boardHydratedListeners = new Set<BoardHydratedListener>();

/** board 就绪订阅口：L1/后端统一 emit（对称就绪）。 */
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

function mapResponseRepo(item: TrendRepoResponseItem): TrendRepo {
  return {
    id: item.id,
    name: item.name,
    owner: item.owner,
    repo: item.repo,
    stars: item.stars,
    ...(item.stars_gained !== undefined ? { starsGained: item.stars_gained } : {}),
    ...(item.forks !== undefined ? { forks: item.forks } : {}),
    ...(item.description !== undefined ? { description: item.description } : {}),
    ...(item.url !== undefined ? { url: item.url } : {}),
  };
}

/** 趋势榜单唯一抓取入口（L1 命中 / 后端 `get_trend_board` 统一返回）。 */
export async function fetchTrendsResult(
  board: TrendBoardId,
  opts: FetchTrendsOptions = {},
): Promise<TrendsResult> {
  if (!resolveTrendBoard(board)) {
    throw new Error(`[trends] unknown board: ${String(board)}`);
  }
  sweepExpiredTrendsCache();
  sweepExpiredTrendEnrichCache();

  const key = buildTrendsCacheKey(board, opts);
  if (!opts.forceRefresh) {
    const hit = readTrendsCache(key, board);
    if (hit) {
      emitBoardHydrated(board, key);
      return { repos: hit, status: 'ok', stale: false };
    }
  }

  try {
    const res = await tauriApi.getTrendBoard(board, {
      ...(opts.language !== undefined ? { language: opts.language } : {}),
      ...(opts.category !== undefined ? { category: opts.category } : {}),
      ...(opts.forceRefresh ? { forceRefresh: true } : {}),
    });
    if (res.status === 'ok') {
      const repos = (res.repos ?? []).map(mapResponseRepo);
      if (repos.length === 0) {
        return { repos: [], status: 'empty', stale: false };
      }
      const stale = Boolean(res.stale);
      if (!stale) {
        writeTrendsCache(key, repos);
      }
      emitBoardHydrated(board, key);
      return { repos, status: 'ok', stale };
    }
    if (res.status === 'empty') {
      return { repos: [], status: 'empty', stale: false };
    }
    return {
      repos: [],
      status: 'error',
      errorKind: res.error_kind ?? 'unavailable',
      stale: false,
    };
  } catch (err) {
    zlogWarn(
      `[trends] board=${board} error msg=${String((err as { message?: unknown })?.message ?? err)}`,
    );
    return { repos: [], status: 'error', errorKind: 'unavailable', stale: false };
  }
}
