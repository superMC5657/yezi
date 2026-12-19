/** 趋势域公开门面：统一导出抓榜、会话控制与缓存清理接口（富卡池本体见 `repoEnrichCache`）。 */

export {
  TREND_BOARD_IDS,
  boardGainKey,
  createTrendBoardSession,
  fetchTrendsResult,
  resolveTrendBoard,
  subscribeBoardHydrated,
  type DisplayTrendItem,
  type TrendBoardSession,
  type TrendBoardSessionOptions,
  type TrendMirrorState,
} from './trends/board';

export {
  clearTrendConfirmedOtherCache,
  clearTrendEnrichCache,
  formatStars,
  isPlaceholderDescription,
  buildTrendCatalogLookup,
  matchCatalogApp,
  putTrendEnrichMemory,
  snapshotTrendEnrichCache,
} from './trends/enrich';

export { clearTrendsCache } from './trends/cache';
