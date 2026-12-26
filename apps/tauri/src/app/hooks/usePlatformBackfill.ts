import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { AppSummary } from '../../types';
import { tauriApi } from '../../services/api';
import { subscribePrivateStarredClear } from '../../services/starred/starredMemory';
import { patchRowsPlatforms } from '../../services/search/onlineRows';
import { patchSearchListCacheRows } from '../../services/search/searchListCache';
import {
  isSharedRepoConfirmedOther,
  recordSharedConfirmedOthers,
  recordSharedPrivateRepos,
  recordSharedRepoPlatforms,
} from '../../services/repoEnrichCache';
import {
  createInflightGuard,
  createSeqGuard,
  normalizeLoadingKey,
  runLiteBatch,
  selectListLiteTargets,
  updateTemporaryOther,
  unionConfirmedSets,
  type InflightGuard,
  type SeqGuard,
} from '../../lib/platformFilter';

import type { CatalogListsStore } from './useCatalogLists';

interface UsePlatformBackfillParams {
  catalogLists: Pick<
    CatalogListsStore,
    'apps' | 'patchPlatforms'
  >;
  searchSeqRef: React.MutableRefObject<number>;
}

function mergeConfirmedIds(prev: Set<string>, ids: readonly string[]): Set<string> {
  let changed = false;
  const next = new Set(prev);
  for (const raw of ids) {
    const k = normalizeLoadingKey(raw);
    if (k && !next.has(k)) {
      next.add(k);
      changed = true;
    }
  }
  return changed ? next : prev;
}

/** 未收录行（只有这些行进三链路共享富卡池；收录行平台以收录库为准）。 */
function isUncatalogedRow(s: AppSummary): boolean {
  return s.is_cataloged !== true;
}

/** 失败行仅参与展示和筛选，手动刷新时只跳过已确认的空结果。 */
function usePlatformFallback(
  confirmed: ReadonlySet<string>,
  setConfirmed: React.Dispatch<React.SetStateAction<Set<string>>>,
) {
  const cycleRef = useRef<ReturnType<typeof backfillCycle> | null>(null);
  const [failed, setFailed] = useState(new Set<string>());
  useEffect(() => {
    const clear = () => {
      cycleRef.current = null;
      setFailed(new Set());
    };
    window.addEventListener('yezi:oauth-changed', clear);
    return () => window.removeEventListener('yezi:oauth-changed', clear);
  }, []);
  useEffect(() => subscribePrivateStarredClear(ids => {
    if (!ids.size) return;
    cycleRef.current = null;
    setConfirmed(prev => {
      const next = new Set(prev);
      for (const id of ids) next.delete(id);
      return next.size === prev.size ? prev : next;
    });
  }), [setConfirmed]);
  const displayed = useMemo(() => unionConfirmedSets(confirmed, failed), [confirmed, failed]);
  const settle = useCallback((outcome: Awaited<ReturnType<typeof runLiteBatch>>) => {
    setFailed(prev => updateTemporaryOther(prev, outcome));
  }, []);
  return { displayed, settle, cycleRef };
}

/** 批量执行列表平台轻量回填，并同步结果至列表、列表缓存与共享富卡池。 */
async function executeLiteBackfillBatch(opts: {
  summaries: readonly AppSummary[];
  seq: number;
  forceRefresh: boolean;
  inflight: InflightGuard;
  seqGuard: SeqGuard;
  resolvedOther: ReadonlySet<string>;
  attempted?: Set<string>;
  settle: (outcome: Awaited<ReturnType<typeof runLiteBatch>>) => void;
  onPatched: (patched: Map<string, string[]>) => void;
  onConfirmedEmpty: (confirmedEmpty: string[]) => void;
  onSettled?: () => void;
}): Promise<void> {
  const candidates = opts.attempted
    ? opts.summaries.filter((s) => {
        const k = normalizeLoadingKey(s.id);
        return k !== '' && !opts.attempted!.has(k);
      })
    : opts.summaries;
  const preConfirmedEmpty: string[] = [];
  const preConfirmedSet = new Set<string>();
  if (!opts.forceRefresh) {
    for (const s of candidates) {
      if (s.platforms && s.platforms.length > 0) continue;
      if (!isUncatalogedRow(s)) continue;
      const k = normalizeLoadingKey(s.id);
      if (!k || opts.resolvedOther.has(k) || preConfirmedSet.has(k)) continue;
      if (isSharedRepoConfirmedOther(k)) {
        preConfirmedSet.add(k);
        preConfirmedEmpty.push(k);
      }
    }
  }
  if (preConfirmedEmpty.length > 0) {
    opts.onConfirmedEmpty(preConfirmedEmpty);
  }
  const liteCandidates =
    preConfirmedSet.size > 0
      ? candidates.filter((s) => !preConfirmedSet.has(normalizeLoadingKey(s.id)))
      : candidates;
  const targets = selectListLiteTargets(liteCandidates, {
    resolved: opts.resolvedOther,
    inflight: opts.inflight,
  });
  if (targets.length === 0) return;
  const claimed = new Set(opts.inflight.take(targets.map((t) => t.key)));
  const runTargets = targets.filter((t) => claimed.has(t.key));
  if (runTargets.length === 0) return;
  if (opts.attempted) {
    for (const t of runTargets) opts.attempted.add(t.key);
  }
  try {
    const outcome = await runLiteBatch(
      runTargets,
      (ids) => tauriApi.getPlatformsLiteBatch(ids, opts.forceRefresh),
      () => opts.seqGuard.isStale(opts.seq),
    );
    if (opts.seqGuard.isStale(opts.seq)) return;
    recordSharedPrivateRepos([...outcome.privateIds]);
    opts.settle(outcome);
    const { patched, confirmedEmpty } = outcome;
    const uncatalogedKeys = new Set(
      opts.summaries.filter(isUncatalogedRow).map((s) => normalizeLoadingKey(s.id)),
    );
    if (patched.size > 0) {
      patchSearchListCacheRows((prev) => patchRowsPlatforms(prev, patched));
      recordSharedRepoPlatforms(opts.summaries.filter(isUncatalogedRow), patched);
      opts.onPatched(patched);
    }
    if (confirmedEmpty.length > 0) {
      recordSharedConfirmedOthers(confirmedEmpty.filter((k) => uncatalogedKeys.has(normalizeLoadingKey(k))));
      opts.onConfirmedEmpty(confirmedEmpty);
    }
  } finally {
    opts.inflight.release(runTargets.map((t) => t.key));
    opts.onSettled?.();
  }
}

// 新查询可以立即认领同一仓库，旧请求的 finally 只释放自己的在途集合。
function backfillCycle(seq: number) {
  return { seq, keys: new Set<string>(), inflight: createInflightGuard() };
}

export function usePlatformBackfill({
  catalogLists,
  searchSeqRef,
}: UsePlatformBackfillParams) {
  const { apps, patchPlatforms } = catalogLists;
  const [confirmed, setPlatformResolvedOtherIds] = useState<Set<string>>(() => new Set());
  const { displayed: platformResolvedOtherIds, settle, cycleRef } = usePlatformFallback(confirmed, setPlatformResolvedOtherIds);
  const resolvedRef = useRef({ confirmed, platformResolvedOtherIds });
  resolvedRef.current = { confirmed, platformResolvedOtherIds };
  const seqGuardRef = useRef<SeqGuard | null>(null);
  if (!seqGuardRef.current) seqGuardRef.current = createSeqGuard(() => searchSeqRef.current);

  const confirmPlatformOtherIds = useCallback((ids: readonly string[]) => {
    if (ids.length === 0) return;
    setPlatformResolvedOtherIds((prev) => mergeConfirmedIds(prev, ids));
  }, []);

  // 平台懒回填：对未落定的行分批调用轻量接口补全平台信息；过期 seq 整批丢弃。
  const lazyBackfillPlatforms = useCallback((summaries: AppSummary[], seq: number, forceRefresh = false) => {
    const guard = seqGuardRef.current;
    if (!guard || guard.isStale(seq)) return;
    if (cycleRef.current?.seq !== seq) cycleRef.current = backfillCycle(seq);
    const { inflight, keys } = cycleRef.current;
    if (forceRefresh) keys.clear();
    void executeLiteBackfillBatch({
      summaries,
      seq,
      forceRefresh,
      inflight,
      seqGuard: guard,
      resolvedOther: forceRefresh ? resolvedRef.current.confirmed : resolvedRef.current.platformResolvedOtherIds,
      settle,
      attempted: keys,
      onPatched: patchPlatforms,
      onConfirmedEmpty: confirmPlatformOtherIds,
    });
  }, [confirmPlatformOtherIds, patchPlatforms, settle, cycleRef]);

  // 主列表变化时自动触发首绘平台回填
  useEffect(() => {
    if (apps.length === 0) return;
    lazyBackfillPlatforms(apps, searchSeqRef.current);
  }, [apps, lazyBackfillPlatforms, searchSeqRef]);

  return {
    platformResolvedOtherIds,
    setPlatformResolvedOtherIds,
    confirmPlatformOtherIds,
    lazyBackfillPlatforms,
  };
}

interface UseListPlatformBackfillParams {
  rows: readonly AppSummary[];
  setRows: React.Dispatch<React.SetStateAction<AppSummary[]>>;
  seqRef: React.MutableRefObject<number>;
  sharedResolvedOtherIds: ReadonlySet<string>;
  onConfirmOtherIds?: (ids: readonly string[]) => void;
  forceRefresh?: boolean;
}

/** 独立分页列表的平台回填 Hook。 */
export function useListPlatformBackfill({
  rows,
  setRows,
  seqRef,
  sharedResolvedOtherIds,
  onConfirmOtherIds,
  forceRefresh = false,
}: UseListPlatformBackfillParams): { resolvedOtherIds: ReadonlySet<string> } {
  const rowsRef = useRef<readonly AppSummary[]>(rows);
  rowsRef.current = rows;
  const [localResolvedOtherIds, setLocalResolvedOtherIds] = useState<Set<string>>(() => new Set<string>());
  const [drainTick, setDrainTick] = useState(0);
  const seqGuardRef = useRef<SeqGuard | null>(null);
  if (!seqGuardRef.current) seqGuardRef.current = createSeqGuard(() => seqRef.current);
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const confirmed = useMemo(
    () =>
      localResolvedOtherIds.size === 0
        ? sharedResolvedOtherIds
        : unionConfirmedSets(sharedResolvedOtherIds, localResolvedOtherIds),
    [sharedResolvedOtherIds, localResolvedOtherIds],
  );
  const { displayed: resolvedOtherIds, settle, cycleRef } = usePlatformFallback(confirmed, setLocalResolvedOtherIds);
  const resolvedOtherRef = useRef<ReadonlySet<string>>(resolvedOtherIds);
  resolvedOtherRef.current = resolvedOtherIds;

  const confirmOtherIds = useCallback(
    (ids: readonly string[]) => {
      if (ids.length === 0) return;
      if (onConfirmOtherIds) {
        onConfirmOtherIds(ids);
        return;
      }
      setLocalResolvedOtherIds((prev) => mergeConfirmedIds(prev, ids));
    },
    [onConfirmOtherIds],
  );

  useEffect(() => {
    if (rows.length === 0) return;
    const guard = seqGuardRef.current;
    if (!guard) return;
    const seq = guard.capture();
    if (cycleRef.current?.seq !== seq) cycleRef.current = backfillCycle(seq);
    const { inflight, keys: attempted } = cycleRef.current;
    void executeLiteBackfillBatch({
      summaries: rows,
      seq,
      forceRefresh,
      inflight,
      seqGuard: guard,
      resolvedOther: forceRefresh
        ? new Set([...confirmed].filter((id) => localResolvedOtherIds.has(id) || isSharedRepoConfirmedOther(id)))
        : resolvedOtherRef.current,
      settle,
      attempted,
      onPatched: (patched) => {
        if (!mountedRef.current) return;
        setRows((prev) => patchRowsPlatforms(prev, patched));
      },
      onConfirmedEmpty: (confirmedEmpty) => {
        if (!mountedRef.current) return;
        confirmOtherIds(confirmedEmpty);
      },
      onSettled: () => {
        if (!mountedRef.current || guard.isStale(seq) || cycleRef.current?.inflight !== inflight) return;
        const remaining = rowsRef.current.filter((s) => {
          const k = normalizeLoadingKey(s.id);
          return k !== '' && !attempted.has(k);
        });
        const nextTargets = selectListLiteTargets(remaining, {
          resolved: resolvedOtherRef.current,
          inflight,
        });
        if (nextTargets.length > 0) {
          setDrainTick((n) => n + 1);
        }
      },
    });
  }, [rows, drainTick, forceRefresh, rowsRef, setRows, confirmOtherIds, settle, cycleRef, confirmed, localResolvedOtherIds]);

  return { resolvedOtherIds };
}
