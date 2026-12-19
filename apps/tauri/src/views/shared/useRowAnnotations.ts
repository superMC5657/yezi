import { useCallback, useEffect, useMemo, useRef } from 'react';
import type { AppSummary } from '../../types';
import { annotateIsCataloged, buildCatalogIdSet, mergeLocalLookups } from '../../app/selectors';
import { normalizeId } from '../../services/normalizeId';
import { tauriApi } from '../../services/api';
import { admitIconCycleResult, queueAssembledRowIcons } from '../../services/iconStore';

/** 为后端回读行叠加收录/本地标注（蓝标优先），并将星数对齐当前目录值。 */
export function useRowAnnotator(
  apps: readonly AppSummary[],
  localApps?: readonly AppSummary[],
): (row: AppSummary) => AppSummary {
  const localRows = useMemo(
    () => apps.filter((a) => (a as { source?: unknown }).source === 'local'),
    [apps],
  );
  const localLookup = useMemo(() => mergeLocalLookups(localRows, localApps), [localRows, localApps]);
  const catalogIds = useMemo(() => buildCatalogIdSet(apps as AppSummary[]), [apps]);
  const starsById = useMemo(() => {
    const m = new Map<string, number>();
    for (const a of apps) {
      const k = normalizeId(a.id);
      if (k && !m.has(k)) m.set(k, a.stars);
    }
    return m;
  }, [apps]);
  return useCallback(
    (r: AppSummary): AppSummary => {
      let next = annotateIsCataloged(r, catalogIds, localLookup);
      const k = normalizeId(r.id);
      const wantStars = k ? starsById.get(k) : undefined;
      if (typeof wantStars === 'number' && next.stars !== wantStars) {
        next = { ...next, stars: wantStars };
      }
      return next;
    },
    [catalogIds, localLookup, starsById],
  );
}

const MAX_ROW_ICON_BACKFILLS = 4;
type BackfillJob = { id: string; owners: Set<Set<string>>; started: boolean };
const rowIconJobs = new Map<string, BackfillJob>();
const rowIconQueue = new Set<string>();
let rowIconInFlight = 0;

function drainRowIcons(): void {
  while (rowIconInFlight < MAX_ROW_ICON_BACKFILLS) {
    const key = rowIconQueue.values().next().value;
    if (key === undefined) return;
    rowIconQueue.delete(key);
    const job = rowIconJobs.get(key);
    if (!job || job.owners.size === 0) continue;
    job.started = true;
    for (const fetched of job.owners) fetched.add(key);
    rowIconInFlight += 1;
    void (async () => {
      try {
        const cycle = await tauriApi.restoreOrFetchIconCycle(job.id);
        admitIconCycleResult(job.id, cycle);
      } catch {
        // An individual failure doesn't block the pool or cause an automatic retry.
      } finally {
        rowIconJobs.delete(key);
        rowIconInFlight -= 1;
        drainRowIcons();
      }
    })();
  }
}

/** Limit row backfills across overlapping views; discard abandoned queued rows, not running IPCs. */
export function useRowIconBackfill(rows: readonly AppSummary[]): void {
  const fetchedRef = useRef(new Set<string>());
  useEffect(() => {
    const fetched = fetchedRef.current;
    const owned = new Set<string>();
    for (const row of rows) {
      if (typeof row.icon === 'string' && row.icon.trim() !== '') continue;
      const key = normalizeId(row.id);
      if (!key || fetched.has(key) || owned.has(key)) continue;
      const existing = rowIconJobs.get(key);
      if (existing?.started) {
        fetched.add(key);
      } else {
        const job = existing ?? { id: row.id, owners: new Set<Set<string>>(), started: false };
        job.owners.add(fetched);
        rowIconJobs.set(key, job);
        rowIconQueue.add(key);
        owned.add(key);
      }
    }
    drainRowIcons();
    if (rows.length > 0) queueAssembledRowIcons(rows);
    return () => {
      for (const key of owned) {
        const job = rowIconJobs.get(key);
        if (job && !job.started && job.owners.delete(fetched) && job.owners.size === 0) {
          rowIconJobs.delete(key);
          rowIconQueue.delete(key);
        }
      }
    };
  }, [rows]);
}
