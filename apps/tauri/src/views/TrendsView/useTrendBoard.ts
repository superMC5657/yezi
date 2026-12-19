import { useCallback, useEffect, useRef, useState } from 'react';
import type { Dispatch, SetStateAction } from 'react';
import { createUiPreference, readLegacyPreference } from '../../services/uiPreferences';
import {
  boardGainKey,
  fetchTrendsResult,
  resolveTrendBoard,
  subscribeBoardHydrated,
} from '../../services/trends';
import type {
  TrendBoardId,
  TrendsErrorKind,
  TrendsResult,
} from '../../types';

/** 趋势榜选项卡记忆键（localStorage 同步读写，首绘即恢复）。 */
export const TREND_BOARD_STORAGE_KEY = 'yezi.trends.opts';

/** 同步读上次选中的榜单：信封 `{ board: string }` 解析；缺失/损坏/非法一律 undefined（经 SSOT resolve）。 */
function parseTrendBoard(raw: string | null): TrendBoardId | undefined {
  try {
    if (!raw) return undefined;
    let candidate: unknown;
    try {
      candidate = JSON.parse(raw);
    } catch {
      return undefined;
    }
    // JSON-string 形 '"weekly"'：已 parse 一层得 board 字符串；若该字符串自身仍是 JSON
    //（双重编码信封），再 parse 一层后按信封检查；裸数组等非信封一律拒绝。
    if (typeof candidate === 'string') {
      const s = candidate;
      try {
        const inner: unknown = JSON.parse(s);
        if (inner && typeof inner === 'object' && !Array.isArray(inner)) {
          const b = (inner as { board?: unknown }).board;
          if (typeof b === 'string' && b) return resolveTrendBoard(b);
          return undefined;
        }
      } catch {
        // 非 JSON 字符串：按 board 名直判（合法即接受，非法即 undefined）。
      }
      return resolveTrendBoard(s);
    }
    if (candidate && typeof candidate === 'object' && !Array.isArray(candidate)) {
      const b = (candidate as { board?: unknown }).board;
      if (typeof b === 'string' && b) return resolveTrendBoard(b);
    }
    return undefined;
  } catch {
    return undefined;
  }
}

const trendPreference = createUiPreference('ui.trends.opts', TREND_BOARD_STORAGE_KEY, () => {
  const board = parseTrendBoard(readLegacyPreference(TREND_BOARD_STORAGE_KEY));
  return board ? JSON.stringify({ board }) : null;
});

export function loadPersistedTrendBoard(): TrendBoardId | undefined {
  return parseTrendBoard(trendPreference.read());
}

export function persistTrendBoard(board: TrendBoardId): void {
  trendPreference.write(JSON.stringify({ board: resolveTrendBoard(board) ?? 'weekly' }));
}

export function useTrendBoard(initialBoard: TrendBoardId = 'weekly') {
  // 从 localStorage 同步恢复上次选中的榜单，确保首绘不闪切
  const [board, setBoardState] = useState<TrendBoardId>(() => {
    const persisted = loadPersistedTrendBoard();
    if (persisted !== undefined) return persisted;
    return resolveTrendBoard(initialBoard) ?? 'weekly';
  });
  const boardRef = useRef(board);
  const userSelected = useRef(false);
  useEffect(() => {
    let active = true;
    void trendPreference.hydrate().then(() => {
      if (!active || userSelected.current || !trendPreference.isReady()) return;
      const next = loadPersistedTrendBoard() ?? resolveTrendBoard(initialBoard) ?? 'weekly';
      boardRef.current = next;
      setBoardState(next);
    });
    return () => { active = false; };
  }, [initialBoard]);

  // null = 加载中；非 null 按 status 分流：error → 错误面板，empty/ok → 列表或空状态。
  const [resolved, setResolved] = useState<{ board: TrendBoardId; result: TrendsResult } | null>(null);
  // 重试计数：递增即重触发抓取 effect。
  const [retryCount, setRetryCount] = useState(0);
  // 手动刷新态：与首载 isLoading 分离，刷新期间保留旧榜（SWR  stale 展），仅按钮转圈 + 禁用。
  const [isRefreshing, setIsRefreshing] = useState(false);
  const refreshSeqRef = useRef(0);
  // 刷新链 enrich 强制标记：手动 Refresh 成功落定后，跟随的 enrich effect 消费一次
  // （读后即清零），透传后端 force_refresh 做网络重拉；其余 effect 抓取均为缓存允许路径。
  const refreshEnrichForceRef = useRef(false);
  // 首屏就绪标记：由榜单水合订阅与抓取落定共同置位
  const [boardReady, setBoardReady] = useState(false);

  // 经 trends SSOT 归一（非法输入边界回落 weekly，仅此一处回落语义）。
  const activeBoard: TrendBoardId = resolveTrendBoard(board) ?? 'weekly';

  const trendResult = resolved?.board === activeBoard ? resolved.result : null;
  const gainKey = boardGainKey(activeBoard);
  const isLoading = trendResult === null;
  // 仅 status==='error' 才展示错误文案； genuine empty（status==='empty'）绝不走错误面板。
  const errorKind: TrendsErrorKind | undefined =
    trendResult?.status === 'error' ? (trendResult.errorKind ?? 'unavailable') : undefined;

  // 一榜一源：board / 重试任一变化均触发重抓。
  // 就绪订阅单 emit 源单订阅（L1/L2/网络三路径统一 emit，不双订）。
  useEffect(() => {
    return subscribeBoardHydrated(() => {
      setBoardReady(true);
    });
  }, []);

  // 挂载、切换子榜或重试时拉取榜单（SWR/缓存优先）
  useEffect(() => {
    let isMounted = true;
    refreshSeqRef.current += 1;
    refreshEnrichForceRef.current = false;
    setIsRefreshing(false);
    setResolved(null);
    // 现状：读盘前未就绪，View 裸行直展不拦榜（门信号仅供升级判定）。
    setBoardReady(false);

    fetchTrendsResult(activeBoard)
      .then((res) => {
        if (!isMounted) return;
        setResolved({ board: activeBoard, result: res });
        // 幂等兜底：boards 内三路径已统一 emit（订阅置位），此处直接置位防事件竞态漏置。
        setBoardReady(true);
      })
      .catch(() => {
        // service 按契约应总 resolve；此处兜底未知异常，归为 unavailable。
        if (!isMounted) return;
        setResolved({ board: activeBoard, result: { repos: [], status: 'error', errorKind: 'unavailable', stale: false } });
        setBoardReady(true);
      });

    return () => {
      isMounted = false;
    };
  }, [activeBoard, retryCount]);

  const handleRetry = () => setRetryCount((c) => c + 1);

  // 手动刷新：直抓远端覆盖当前榜单（刷新期间保留旧榜，seq 守卫丢弃过期落定）
  const activeBoardRef = useRef(activeBoard);
  activeBoardRef.current = activeBoard;
  const handleRefresh = useCallback(() => {
    const seq = refreshSeqRef.current + 1;
    refreshSeqRef.current = seq;
    const boardAtClick = activeBoardRef.current;
    setIsRefreshing(true);
    fetchTrendsResult(boardAtClick, { forceRefresh: true })
      .then((res) => {
        if (seq !== refreshSeqRef.current) return;
        if (activeBoardRef.current !== boardAtClick) return;
        // 刷新链 enrich 跟随强制：board 落定后 effect 内消费一次。
        refreshEnrichForceRef.current = true;
        setResolved({ board: boardAtClick, result: res });
      })
      .catch(() => {
        // service 按契约应总 resolve；此处兜底未知异常，归为 unavailable。
        if (seq !== refreshSeqRef.current) return;
        if (activeBoardRef.current !== boardAtClick) return;
        setResolved({ board: boardAtClick, result: { repos: [], status: 'error', errorKind: 'unavailable', stale: false } });
      })
      .finally(() => {
        if (seq === refreshSeqRef.current) setIsRefreshing(false);
      });
  }, []);

  const setBoard: Dispatch<SetStateAction<TrendBoardId>> = useCallback((next) => {
    const resolved = resolveTrendBoard(typeof next === 'function' ? next(boardRef.current) : next) ?? 'weekly';
    userSelected.current = true;
    boardRef.current = resolved;
    persistTrendBoard(resolved);
    setBoardState(resolved);
  }, []);

  return {
    board,
    setBoard,
    activeBoard,
    trendResult,
    gainKey,
    isLoading,
    boardReady,
    errorKind,
    handleRetry,
    isRefreshing,
    handleRefresh,
    refreshEnrichForceRef,
  };
}
