import { isResolvedLocalAssetUrl } from '../localAssetUrl';
import type { FetchTrendsOptions, TrendBoardId, TrendsResult } from '../../types';
import { normalizeId } from '../normalizeId';
import { clearTrendEnrichCache } from './enrich';

export const CACHE_TTL_MS = 5 * 60 * 1000;
/** 榜缓存一级内存至多 200 条，写时 FIFO 删最旧。 */
export const TRENDS_CACHE_MAX_ENTRIES = 200;

type CachedTrends = Pick<TrendsResult, 'repos' | 'growthPeriod'>;

const trendsCache = new Map<string, { timestamp: number; data: CachedTrends }>();

/** 缓存键 = board + language + category（language 与 category 经 normalizeId 归一，读写同源）。 */
export function buildTrendsCacheKey(board: TrendBoardId, opts: FetchTrendsOptions = {}): string {
  const language = normalizeId(opts.language);
  const category = normalizeId(opts.category);
  return `${board}|${language}|${category}`;
}

/** 榜缓存 L1 内存 TTL：daily 1h，weekly/monthly/new 12h，其余 5min。 */
export function trendsBoardTtlMs(board: string): number {
  if (board === 'daily') return 60 * 60 * 1000;
  if (board === 'weekly' || board === 'monthly' || board === 'new') return 12 * 60 * 60 * 1000;
  return CACHE_TTL_MS;
}

export function readTrendsCache(key: string, board: string): CachedTrends | undefined {
  const hit = trendsCache.get(key);
  if (!hit) return undefined;
  // 时钟钳制：elapsed<0（系统时钟回拨/未来戳）按过期处理，不返回 stale。
  const elapsed = Date.now() - hit.timestamp;
  if (elapsed < 0) {
    trendsCache.delete(key);
    return undefined;
  }
  if (elapsed < trendsBoardTtlMs(board)) return hit.data;
  trendsCache.delete(key);
  return undefined;
}

export function writeTrendsCache(key: string, data: CachedTrends): void {
  // 刷新写序：已存在先删再插，使其成为最新；新插入触发 FIFO 裁剪时删最旧。
  if (trendsCache.has(key)) trendsCache.delete(key);
  trendsCache.set(key, { timestamp: Date.now(), data });
  while (trendsCache.size > TRENDS_CACHE_MAX_ENTRIES) {
    const oldest = trendsCache.keys().next().value as string | undefined;
    if (oldest === undefined || oldest === key) break;
    trendsCache.delete(oldest);
  }
}

/** 切榜 sweep 过期 L1 内存条目。 */
export function sweepExpiredTrendsCache(): void {
  const now = Date.now();
  for (const [k, v] of trendsCache) {
    const board = k.split('|')[0] ?? '';
    const elapsed = now - v.timestamp;
    if (elapsed < 0 || elapsed >= trendsBoardTtlMs(board)) trendsCache.delete(k);
  }
}

/** 判断图标是否为 `data:` 内联 URI（仅用于展示，不写入持久富卡池）。 */
export function isDataIcon(icon: unknown): boolean {
  return typeof icon === 'string' && isResolvedLocalAssetUrl(icon.trim());
}

/** 图标缺失判定：空串或 `data:` 视为缺失（重挂自愈共用）。 */
export function isMissingIconForDisplay(icon: unknown): boolean {
  if (typeof icon !== 'string') return true;
  if (icon.trim() === '') return true;
  return isDataIcon(icon);
}

/** 可入池图标判定：非缺失即实图。 */
export function isPersistableIcon(icon: unknown): boolean {
  return !isMissingIconForDisplay(icon);
}

/** 清空榜内存缓存与 enrich 记忆缓存。 */
export function clearTrendsCache(): void {
  trendsCache.clear();
  clearTrendEnrichCache();
}
