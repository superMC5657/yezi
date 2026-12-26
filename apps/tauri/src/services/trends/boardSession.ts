import { isResolvedLocalAssetUrl } from '../localAssetUrl';
/**
 * 趋势榜 `TrendBoardSession` 会话控制器：管理抓榜水合、enrich/lite 补验、settle 兜底与事件同步。
 */

import type { AppSummary, TrendBoardId, TrendRepo, TrendsResult } from '../../types';
import { tauriApi } from '../api';
import {
  detailHealKeysFor,
  hydrateCardsByIds,
  isSharedPrivateRepo,
  isSharedRepoConfirmedOther,
  patchFreshRepoCard,
  peekFreshRepoCard,
  recordSharedPrivateRepos,
  subscribeRepoCardHeals,
} from '../repoEnrichCache';
import {
  advanceTrendIconGateOnRefresh,
  ensureIconReadySubscription,
  patchIconMirror,
  queueAssembledRowIcons,
  setActiveTrendIconGate,
  subscribeIconWrites,
} from '../iconStore';
import {
  createInflightGuard,
  createSeqGuard,
  runLiteBatch,
  LOADING_SETTLE_MS,
  updateTemporaryOther,
  unionConfirmedSets,
  type LiteBatchFetch,
} from '../../lib/platformFilter';
import { normalizeId } from '../normalizeId';
import { isPersistableIcon } from './cache';
import {
  enrichTrendRepos,
  snapshotTrendEnrichCache,
  snapshotTrendRepoCards,
  unmarkTrendConfirmedOthers,
} from './enrich';
import {
  addConfirmedMirror,
  applyRepoCardHealToMirror,
  boardRepoKeys,
  synthesizeSettleSummary,
  buildSwrFill,
  collectEmptyIconKeys,
  collectMissingEnrichRepos,
  collectUnmarkAliasKeys,
  confirmLiteEmpty,
  mergeDbIconsIntoMirror,
  mergeEnrichFoundMirror,
  mergeLitePatchedMirror,
  mergeSwrConfirmedMirror,
  mergeSwrEnrichedMirror,
  recordLitePatched,
  removeConfirmedForConcrete,
  selectLiteTargets,
  type DisplayTrendItem,
} from './boardMirror';

export interface TrendMirrorState {
  enrichedApps: Record<string, AppSummary>;
  confirmedOtherIds: Set<string>;
}

export interface TrendBoardSessionOptions {
  initialEnrichedApps?: Record<string, AppSummary>;
}

export interface TrendBoardSession {
  getSnapshot(): TrendMirrorState;
  subscribe(listener: (state: TrendMirrorState) => void): () => void;
  start(): void;
  dispose(): void;
  syncBoard(params: {
    trendResult: TrendsResult | null;
    activeBoard: TrendBoardId;
  }): void;
  resetLoadingBoard(activeBoard: TrendBoardId, trendResult: TrendsResult | null): void;
  syncEnrichment(params: {
    trendResult: TrendsResult | null;
    activeBoard: TrendBoardId;
    displayItems: ReadonlyArray<DisplayTrendItem>;
    boardReady: boolean;
    consumeForceEnrich: () => boolean;
  }): void;
  syncLiteVerify(params: {
    trendResult: TrendsResult | null;
    rawItems: ReadonlyArray<DisplayTrendItem>;
    activeBoard: TrendBoardId;
    globalConfirmed?: ReadonlySet<string>;
    fetchBatch: (ids: string[], force: boolean) => ReturnType<LiteBatchFetch>;
  }): void;
  scheduleSettle(params: {
    trendResult: TrendsResult | null;
    rawItems: ReadonlyArray<DisplayTrendItem>;
    globalConfirmed?: ReadonlySet<string>;
  }): () => void;
}

/** 创建趋势榜会话控制器，管理抓榜、水合、enrich/lite 补验、settle 兜底与事件同步。 */
export function createTrendBoardSession(
  options: TrendBoardSessionOptions = {},
): TrendBoardSession {
  const privateKeys = new Set<string>();
  const privateInlineIcons = new Map<string, string>();
  let enrichedApps = containPrivateIcons(options.initialEnrichedApps ?? snapshotTrendEnrichCache());
  let confirmedOtherIds = new Set<string>();
  let failedPlatforms = new Set<string>();
  let manualLite = false;
  let incompleteAssets = new Set<string>();
  const listeners = new Set<(state: TrendMirrorState) => void>();

  let sessionEpoch = 0;
  let activeCleanups: Array<() => void> = [];
  let swrBackfillToken = 0;
  let lastSwrResult: TrendsResult | null = null;
  let currentActiveBoard: TrendBoardId = 'weekly';
  let currentTrendResult: TrendsResult | null = null;
  // 超时合成的卡片只参与展示，不能触发平台补查或进入共享缓存。
  let placeholders: Record<string, AppSummary> | undefined;

  const attemptedEnrichKeys = new Set<string>();
  const enrichCycle: {
    trendResult: TrendsResult | null;
    activeBoard: TrendBoardId;
    seq: number;
  } = {
    trendResult: null,
    activeBoard: 'weekly',
    seq: 0,
  };

  let boardSeq = 0;
  const liteSeqGuard = createSeqGuard(() => boardSeq);
  let liteInflight = createInflightGuard();
  let pendingEnrich: { resume?: () => void } | undefined;

  function advanceBoard() {
    boardSeq += 1;
    liteInflight = createInflightGuard();
    pendingEnrich = undefined;
    manualLite = false;
    incompleteAssets = new Set();
  }

  let lastTrustedResult: TrendsResult | null = null;
  let trustedConcreteCache = new Set<string>();
  /** 当前榜单的批量水合（`get_repo_cards_batch`）：enrich 决策等待其完成，避免重复请求。 */
  let hydration: { trendResult: TrendsResult; boardSeq: number; promise: Promise<void> } | null = null;

  function getSnapshot(): TrendMirrorState {
    const displayedOther = unionConfirmedSets(confirmedOtherIds, failedPlatforms);
    // 超时占位只参与展示和筛选，真实卡片到达后继续按其平台状态判定。
    if (placeholders) {
      for (const key of Object.keys(placeholders)) {
        if (!enrichedApps[key]) displayedOther.add(key);
      }
    }
    return {
      enrichedApps: placeholders ? { ...placeholders, ...enrichedApps } : enrichedApps,
      confirmedOtherIds: displayedOther,
    };
  }

  function notify(): void {
    const snap = getSnapshot();
    for (const fn of [...listeners]) {
      fn(snap);
    }
  }

  function updateEnrichedApps(
    updater:
      | Record<string, AppSummary>
      | ((prev: Record<string, AppSummary>) => Record<string, AppSummary>),
  ): void {
    const next = typeof updater === 'function' ? updater(enrichedApps) : updater;
    const safe = containPrivateIcons(next);
    if (safe === enrichedApps) return;
    enrichedApps = safe;
    notify();
  }

  function updateConfirmedOtherIds(
    updater: Set<string> | ((prev: Set<string>) => Set<string>),
  ): void {
    const next = typeof updater === 'function' ? updater(confirmedOtherIds) : updater;
    if (next === confirmedOtherIds) return;
    confirmedOtherIds = next;
    notify();
  }

  function getTrustedConcrete(trendResult: TrendsResult | null): Set<string> {
    if (lastTrustedResult !== trendResult) {
      lastTrustedResult = trendResult;
      trustedConcreteCache =
        trendResult?.status === 'ok' && trendResult.repos.length > 0
          ? buildSwrFill(trendResult.repos).trustedConcrete
          : new Set<string>();
    }
    return trustedConcreteCache;
  }

  function backfillDbIconsForEmptyKeys(emptyKeys: string[], isCancelled: () => boolean): void {
    if (emptyKeys.length === 0) return;
    void (async () => {
      let icons: (string | null)[];
      try {
        icons = await tauriApi.getConfirmedIconsBatch(emptyKeys);
      } catch {
        return;
      }
      if (isCancelled() || !Array.isArray(icons)) return;
      const iconMap = new Map<string, string>();
      emptyKeys.forEach((k, i) => {
        const icon = icons[i];
        if (typeof icon === 'string' && icon.trim() !== '') iconMap.set(k, icon);
      });
      if (iconMap.size === 0) return;
      const merged = mergeDbIconsIntoMirror(enrichedApps, iconMap, isPrivateRow);
      if (merged.patchedKeys.length === 0 || isCancelled()) return;
      updateEnrichedApps(merged.next);
      try {
        for (const k of merged.patchedKeys) {
          const row = merged.next[k];
          if (row && !isPrivateRow(k, row) && isPersistableIcon(row.icon)) patchFreshRepoCard(k, row);
        }
      } catch {
        // 内存同步失败不影响已呈现
      }
    })();
  }

  /** 订阅详情落定补丁：仅更新榜单镜像与已确认 Other 镜像（富卡池已由 `upsertRepoCardFromDetail` 写入）。 */
  function attachHealBus(): () => void {
    return subscribeRepoCardHeals((heal) => {
      const repoKeys = boardRepoKeys(currentTrendResult?.repos);
      for (const key of heal.keys) {
        if (isSharedPrivateRepo(key)) privateKeys.add(key);
      }
      updateEnrichedApps((prev) => applyRepoCardHealToMirror(prev, heal, repoKeys));
      if (heal.platforms && heal.platforms.length > 0) {
        updateConfirmedOtherIds((prev) => removeConfirmedForConcrete(prev, heal.keys));
      } else if (heal.confirmedOther) {
        const keySet = new Set(heal.keys.map((k) => k.trim().toLowerCase()).filter((k) => k.length > 0));
        const candidates = new Set<string>();
        let hasBoardConcrete = false;
        for (const k of keySet) {
          if (repoKeys.has(k) || Boolean(enrichedApps[k])) candidates.add(k);
        }
        for (const [mirrorKey, row] of Object.entries(enrichedApps)) {
          const nk = mirrorKey.trim().toLowerCase();
          const alias = String(row?.id ?? '').trim().toLowerCase();
          if (!keySet.has(nk) && (alias === '' || !keySet.has(alias))) continue;
          if (row?.platforms && row.platforms.length > 0) {
            hasBoardConcrete = true;
            break;
          }
          if (nk) candidates.add(nk);
          if (alias) candidates.add(alias);
        }
        if (!hasBoardConcrete) {
          const toConfirm = [...candidates].filter((k) => {
            const row = enrichedApps[k];
            return !(row?.platforms && row.platforms.length > 0);
          });
          if (toConfirm.length > 0) {
            updateConfirmedOtherIds((prev) => addConfirmedMirror(prev, toConfirm));
          }
        }
      }
    });
  }

  function isPrivateKey(key: string): boolean {
    return privateKeys.has(normalizeId(key)) || isSharedPrivateRepo(key);
  }

  function isPrivateRow(key: string, row: AppSummary): boolean {
    return isPrivateKey(key) || detailHealKeysFor(row.id, row.owner, row.repo).some(isPrivateKey);
  }

  function containPrivateIcons(rows: Record<string, AppSummary>): Record<string, AppSummary> {
    let next: Record<string, AppSummary> | undefined;
    for (const [key, row] of Object.entries(rows)) {
      if (!isPrivateRow(key, row)) continue;
      const scopedKey = normalizeId(key);
      privateKeys.add(scopedKey);
      for (const alias of detailHealKeysFor(row.id, row.owner, row.repo)) privateKeys.add(alias);
      const icon = privateInlineIcons.get(scopedKey) ?? '';
      if (row.icon !== icon) {
        next ??= { ...rows };
        next[key] = { ...row, icon };
      }
    }
    return next ?? rows;
  }

  /** enrich 批量取回后并入镜像（`enrichTrendRepos` 内已写富卡池，榜单 L2 不重写）。 */
  function runEnrichment(
    toEnrich: TrendRepo[],
    force: boolean,
    board: TrendBoardId,
    isStale: () => boolean,
  ): Promise<void> {
    return enrichTrendRepos(toEnrich, { forceRefresh: force, board, incomplete: incompleteAssets, isCurrent: () => !isStale() }).then((found) => {
      if (isStale() || found.size === 0) return;
      const empty = new Set([...found.keys()].filter(isSharedRepoConfirmedOther));
      if (incompleteAssets.size) {
        updateConfirmedOtherIds(prev => removeConfirmedForConcrete(prev, [...incompleteAssets]));
      }
      const { next, concreteKeys } = mergeEnrichFoundMirror(enrichedApps, found, unionConfirmedSets(empty, incompleteAssets));
      for (const key of [...empty, ...concreteKeys]) failedPlatforms.delete(key);
      if (empty.size) updateConfirmedOtherIds((prev) => addConfirmedMirror(prev, [...empty]));
      if (next !== enrichedApps) updateEnrichedApps(next);
      const freshRows = [...found].filter(([k]) => !isPrivateKey(k) && peekFreshRepoCard(k));
      queueAssembledRowIcons(freshRows.map(([, row]) => row));
      const remainingEmptyKeys = collectEmptyIconKeys(next).filter(
        (key) => !isPrivateKey(key) && peekFreshRepoCard(key),
      );
      if (remainingEmptyKeys.length > 0) backfillDbIconsForEmptyKeys(remainingEmptyKeys, isStale);
      if (concreteKeys.length > 0) {
        unmarkTrendConfirmedOthers(concreteKeys);
        updateConfirmedOtherIds((prev) => removeConfirmedForConcrete(prev, concreteKeys));
      }
    });
  }

  /** 批量水合未命中缓冲的榜单仓库，并按新鲜度标记交由后续 enrich 刷新。 */
  function ensureHydration(trendResult: TrendsResult): Promise<void> {
    const myBoardSeq = boardSeq;
    if (hydration?.trendResult === trendResult && hydration.boardSeq === myBoardSeq) return hydration.promise;
    const myEpoch = sessionEpoch;
    const myToken = swrBackfillToken;
    const isCancelled = (): boolean =>
      myEpoch !== sessionEpoch || myBoardSeq !== boardSeq || myToken !== swrBackfillToken;
    const snap = snapshotTrendRepoCards(trendResult.repos);
    for (const key of Object.keys(snap)) {
      if (isSharedPrivateRepo(key)) privateKeys.add(key);
    }
    const pending: string[] = [];
    for (const r of trendResult.repos) {
      const key = (r.id || '').trim().toLowerCase();
      if (!key || snap[key] || enrichedApps[key]) continue;
      pending.push(key);
    }
    const promise = (async (): Promise<void> => {
      if (pending.length > 0) {
        let hydrated: Awaited<ReturnType<typeof hydrateCardsByIds>> | null = null;
        try {
          hydrated = await hydrateCardsByIds(pending, { uncatalogedOnly: true, privateIconsInline: true, isCurrent: () => !isCancelled() });
        } catch {
          hydrated = null;
        }
        if (hydrated && !isCancelled()) {
          for (const [key, icon] of hydrated.privateInlineIcons) privateInlineIcons.set(key, icon);
          const found: Record<string, AppSummary> = {};
          for (const [k, card] of hydrated.byId) {
            if (card.is_cataloged === true) continue;
            found[k] = card;
            if (isSharedPrivateRepo(k)) privateKeys.add(k);
          }
          if (Object.keys(found).length > 0) {
            updateEnrichedApps((prev) => mergeSwrEnrichedMirror(prev, found, isPrivateRow));
            queueAssembledRowIcons(Object.entries(found).filter(([k, row]) => !isPrivateRow(k, row)).map(([, row]) => row));
          }
          if (hydrated.confirmedOtherIds.length > 0) {
            updateConfirmedOtherIds((prev) => addConfirmedMirror(prev, hydrated!.confirmedOtherIds));
          }
        }
      }
      if (isCancelled()) return;
      const emptyKeys = collectEmptyIconKeys(enrichedApps).filter((key) => !isPrivateKey(key));
      if (emptyKeys.length > 0) backfillDbIconsForEmptyKeys(emptyKeys, isCancelled);
    })();
    hydration = { trendResult, boardSeq: myBoardSeq, promise };
    return promise;
  }

  return {
    getSnapshot,

    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },

    start() {
      if (activeCleanups.length > 0) return;
      setActiveTrendIconGate({ board: currentActiveBoard });
      const releaseIconReady = ensureIconReadySubscription(tauriApi.onIconReady);
      const unsubHeal = attachHealBus();
      const unsubIconWrites = subscribeIconWrites(({ targets, icon }) => {
        const prevEnriched = enrichedApps;
        let next = prevEnriched;
        for (const t of targets) {
          if (!isPrivateKey(t)) next = patchIconMirror(next, t, icon);
        }
        if (next !== prevEnriched) {
          updateEnrichedApps(next);
          if (typeof icon === 'string' && !isResolvedLocalAssetUrl(icon)) {
            for (const k of Object.keys(next)) {
              if (next[k] !== prevEnriched[k] && !isPrivateKey(k)) patchFreshRepoCard(k, next[k]);
            }
          }
        }
      });
      const onOAuthChanged = (): void => {
        sessionEpoch += 1;
        placeholders = undefined;
        failedPlatforms.clear();
        swrBackfillToken += 1;
        advanceBoard();
        hydration = null;
        attemptedEnrichKeys.clear();
        const next = { ...enrichedApps };
        const confirmed = new Set(confirmedOtherIds);
        for (const k of new Set([...Object.keys(next), ...confirmed])) {
          if (!isPrivateKey(k)) continue;
          delete next[k];
          confirmed.delete(k);
        }
        privateKeys.clear();
        privateInlineIcons.clear();
        // 应用级订阅先按私有标记清理分页索引，再释放共享富卡。这里只清榜单镜像。
        updateEnrichedApps(next);
        updateConfirmedOtherIds(confirmed);
      };
      window.addEventListener('yezi:oauth-changed', onOAuthChanged);
      activeCleanups = [
        () => window.removeEventListener('yezi:oauth-changed', onOAuthChanged),
        releaseIconReady,
        unsubHeal,
        unsubIconWrites,
      ];
    },

    dispose() {
      sessionEpoch += 1;
      swrBackfillToken += 1;
      lastSwrResult = null;
      lastTrustedResult = null;
      trustedConcreteCache = new Set<string>();
      enrichCycle.trendResult = null;
      enrichCycle.seq += 1;
      attemptedEnrichKeys.clear();
      hydration = null;
      privateKeys.clear();
      privateInlineIcons.clear();
      advanceBoard();
      setActiveTrendIconGate(null);
      const cleanups = activeCleanups;
      activeCleanups = [];
      for (const cleanup of cleanups) cleanup();
    },

    syncBoard({ trendResult, activeBoard }) {
      currentActiveBoard = activeBoard;
      currentTrendResult = trendResult;
      setActiveTrendIconGate({ board: activeBoard });
      if (trendResult?.status !== 'ok' || trendResult.repos.length === 0) {
        if (lastSwrResult !== trendResult) {
          lastSwrResult = trendResult;
          swrBackfillToken += 1;
        }
        return;
      }
      if (lastSwrResult === trendResult) return;
      lastSwrResult = trendResult;
      swrBackfillToken += 1;

      const { snap, l2Confirmed } = buildSwrFill(trendResult.repos);
      if (l2Confirmed.length > 0) {
        updateConfirmedOtherIds((prev) => mergeSwrConfirmedMirror(prev, l2Confirmed, snap));
      }
      updateEnrichedApps(mergeSwrEnrichedMirror(enrichedApps, snap, isPrivateRow));
      queueAssembledRowIcons(Object.entries(snap).filter(([k, row]) => !isPrivateRow(k, row)).map(([, row]) => row));
      void ensureHydration(trendResult);
    },

    resetLoadingBoard(activeBoard, trendResult) {
      if (placeholders) {
        placeholders = undefined;
        notify();
      }
      currentActiveBoard = activeBoard;
      currentTrendResult = trendResult;
      advanceBoard();
      advanceTrendIconGateOnRefresh();
      setActiveTrendIconGate({ board: activeBoard });
    },

    syncEnrichment({ trendResult, activeBoard, displayItems, boardReady, consumeForceEnrich }) {
      if (trendResult?.status !== 'ok' || !boardReady ||
          currentActiveBoard !== activeBoard || currentTrendResult !== trendResult) return;
      const enrichForce = consumeForceEnrich();
      if (enrichForce) advanceTrendIconGateOnRefresh();
      if (
        enrichCycle.trendResult !== trendResult ||
        enrichCycle.activeBoard !== activeBoard ||
        enrichForce
      ) {
        enrichCycle.trendResult = trendResult;
        enrichCycle.activeBoard = activeBoard;
        enrichCycle.seq += 1;
        attemptedEnrichKeys.clear();
      }
      const seqAtStart = enrichCycle.seq;
      const boardSeqAtStart = boardSeq;
      const epochAtStart = sessionEpoch;
      const isStale = (): boolean => epochAtStart !== sessionEpoch ||
        boardSeqAtStart !== boardSeq || enrichCycle.seq !== seqAtStart ||
        currentActiveBoard !== activeBoard || currentTrendResult !== trendResult;
      // 冷启动：先等本榜批量水合落定，再判定真正缺失（或超 12h）的仓库，避免重复 enrich。
      // 同一轮的多次渲染只保留最后一次补验，等发布信息并入镜像后再选缺口。
      if (pendingEnrich && !enrichForce) return;
      const pending: { resume?: () => void } = {};
      pendingEnrich = pending;
      void ensureHydration(trendResult).then(() => {
        if (isStale()) return;
        const now = Date.now();
        const missing = collectMissingEnrichRepos(
          displayItems,
          (repo) => !enrichForce && !!(
            peekFreshRepoCard(repo.id, now) || peekFreshRepoCard(`${repo.owner}/${repo.repo}`, now)
          ),
        );
        if (missing.size === 0) return;
        const toEnrich: TrendRepo[] = [];
        for (const [key, repo] of missing) {
          if (isPrivateKey(key) || attemptedEnrichKeys.has(key)) continue;
          attemptedEnrichKeys.add(key);
          toEnrich.push(repo);
        }
        if (toEnrich.length === 0) return;
        return runEnrichment(toEnrich, enrichForce, activeBoard, isStale);
      }).finally(() => {
        if (pendingEnrich !== pending) return;
        pendingEnrich = undefined;
        if (isStale()) return;
        manualLite = enrichForce;
        pending.resume?.();
      });
    },

    syncLiteVerify: function verify(params) {
      const { trendResult, rawItems, globalConfirmed, fetchBatch } = params;
      if (trendResult?.status !== 'ok' || globalConfirmed === undefined) return;
      if (pendingEnrich) {
        pendingEnrich.resume = () => verify(params);
        return;
      }
      const liteInflightGuard = liteInflight;
      const force = manualLite;
      manualLite = false;
      const shared = force ? new Set([...globalConfirmed].filter(isSharedRepoConfirmedOther)) : globalConfirmed;
      const combinedConfirmed = unionConfirmedSets(shared, confirmedOtherIds, force ? undefined : failedPlatforms);
      for (const key of incompleteAssets) {
        if (!confirmedOtherIds.has(key) && (force || !failedPlatforms.has(key))) combinedConfirmed.delete(key);
      }
      const seq = liteSeqGuard.capture();
      const epochAtStart = sessionEpoch;
      const trusted = getTrustedConcrete(trendResult);
      const sel = selectLiteTargets({
        rawItems,
        enrichedApps,
        combinedConfirmed,
        inflight: liteInflightGuard.snapshot(),
        trusted,
      });
      if (sel.targets.length === 0) return;
      const claimed = new Set(liteInflightGuard.take(sel.targets.map((t) => t.key).filter((key) => !privateKeys.has(key))));
      const runTargets = sel.targets.filter((t) => claimed.has(t.key));
      if (runTargets.length === 0) return;
      void (async () => {
        try {
          const outcome = await runLiteBatch(
            runTargets,
            ids => fetchBatch(ids, force),
            () => epochAtStart !== sessionEpoch || liteSeqGuard.isStale(seq),
          );
          if (epochAtStart !== sessionEpoch || liteSeqGuard.isStale(seq)) return;
          recordSharedPrivateRepos([...outcome.privateIds]);
          for (const key of outcome.privateIds) privateKeys.add(normalizeId(key));
          const preLiteSnapshot = enrichedApps;
          const { patched, confirmedEmpty, failed } = outcome;
          failedPlatforms = updateTemporaryOther(failedPlatforms, outcome);
          if (failed.length) notify();
          if (patched.size > 0) {
            const aliasKeys = collectUnmarkAliasKeys(patched.keys(), preLiteSnapshot);
            if (aliasKeys.length > 0) unmarkTrendConfirmedOthers(aliasKeys);
            updateEnrichedApps((prev) => mergeLitePatchedMirror(prev, patched));
            updateConfirmedOtherIds((prev) =>
              removeConfirmedForConcrete(prev, [...patched.keys()]),
            );
            try {
              recordLitePatched(patched, preLiteSnapshot);
            } catch {
              // 镜像同步失败不影响内存落定
            }
          }
          if (confirmedEmpty.length > 0) {
            const aliasConfirmed = confirmLiteEmpty(confirmedEmpty, preLiteSnapshot);
            if (
              aliasConfirmed.length > 0 &&
              epochAtStart === sessionEpoch &&
              !liteSeqGuard.isStale(seq)
            ) {
              updateConfirmedOtherIds((prev) => addConfirmedMirror(prev, aliasConfirmed));
            }
          }
        } finally {
          liteInflightGuard.release(runTargets.map((t) => t.key));
        }
      })();
    },

    scheduleSettle({ trendResult, rawItems, globalConfirmed }) {
      if (globalConfirmed === undefined || trendResult?.status !== 'ok') return () => {};
      const seq = boardSeq;
      const missing = rawItems.flatMap(item => {
        if (item.type !== 'uncataloged') return [];
        const key = normalizeId(item.repo.id);
        return key && !enrichedApps[key] && !placeholders?.[key] && !globalConfirmed.has(key)
          ? [item.repo] : [];
      });
      if (!missing.length) return () => {};
      const timer = setTimeout(() => {
        if (seq !== boardSeq) return;
        let changed = false;
        for (const repo of missing) {
          const key = normalizeId(repo.id);
          if (enrichedApps[key] || confirmedOtherIds.has(key) || isPrivateKey(key)) continue;
          const card = synthesizeSettleSummary(repo);
          if (!card) continue;
          (placeholders ??= {})[key] = card;
          changed = true;
        }
        if (changed) notify();
      }, LOADING_SETTLE_MS);
      return () => clearTimeout(timer);
    },
  };
}
