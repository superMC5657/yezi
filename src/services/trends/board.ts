/**
 * 趋势榜单控制器与抓榜入口门面（对外统一导出抓取、镜像类型与会话控制器）。
 */

export {
  TREND_BOARD_IDS,
  boardGainKey,
  fetchTrendsResult,
  resolveTrendBoard,
  subscribeBoardHydrated,
} from './boardFetch';
export type { DisplayTrendItem } from './boardMirror';
export {
  createTrendBoardSession,
  type TrendBoardSession,
  type TrendBoardSessionOptions,
  type TrendMirrorState,
} from './boardSession';
