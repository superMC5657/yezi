/**
 * 趋势专属 enrich 批处理（`enrich_trend_repos` IPC）与榜单辅助函数。
 * 共享富卡池本体位于 `services/repoEnrichCache.ts`，此处重导出其符号供趋势域沿用。
 */
import type { AppSummary, TrendRepo } from '../../types';
import { tauriApi } from '../api';
import { admitIconHit } from '../iconStore';
import { normalizeId } from '../normalizeId';
import { patchSearchListCacheRows } from '../search/searchListCache';
import {
  mergeIconSticky,
  freshRepoCardTimestamp,
  isRepoCardSourceFresh,
  peekRepoCardEntry,
  recordListPageSignals,
  resetRepoRelease,
  putRepoCard,
  takeFreshEnrichEntry,
} from '../repoEnrichCache';

export {
  REPO_ENRICH_CACHE_MAX_ENTRIES as TREND_ENRICH_CACHE_MAX_ENTRIES,
  REPO_ENRICH_CACHE_TTL_MS as TREND_ENRICH_CACHE_TTL_MS,
  appSummaryFromDetail,
  clearRepoConfirmedOtherCache as clearTrendConfirmedOtherCache,
  clearRepoEnrichCache as clearTrendEnrichCache,
  detailHealKeysFor,
  diffRichSummary,
  fillMissingFromPrev,
  isPlaceholderDescription,
  isRepoConfirmedOtherFresh as isTrendConfirmedOtherFresh,
  markConfirmedOthersFreshNow,
  markRepoConfirmedOther as markTrendConfirmedOther,
  markRepoConfirmedOthers as markTrendConfirmedOthers,
  mergeIconSticky,
  peekFreshRepoCard,
  putRepoEnrichMemory as putTrendEnrichMemory,
  snapshotRepoConfirmedOthers as snapshotTrendConfirmedOthers,
  snapshotSettledRepoCards as snapshotTrendEnrichCache,
  snapshotRepoCardsForRepos as snapshotTrendRepoCards,
  sweepExpiredRepoEnrichCache as sweepExpiredTrendEnrichCache,
  takeFreshEnrichEntry,
  unmarkRepoConfirmedOthers as unmarkTrendConfirmedOthers,
  upsertRepoCardFromDetail,
} from '../repoEnrichCache';

/** 单次 enrich 最多 40 仓一次取回。 */
export const TREND_ENRICH_MAX_TOTAL = 40;

function trendEnrichKey(owner: string, repo: string): string {
  return `${normalizeId(owner)}/${normalizeId(repo)}`;
}

/** 批量补全未收录 `TrendRepo` 摘要（单次最多 40 条）；传输失败静默返回已命中部分。 */
async function enrichTrendReposCore(
  repos: TrendRepo[],
  force: boolean,
  board?: string,
  isCurrent?: () => boolean,
  incomplete?: Set<string>,
): Promise<Map<string, AppSummary>> {
  const out = new Map<string, AppSummary>();
  const missing: TrendRepo[] = [];
  const seen = new Set<string>();
  const now = Date.now();
  for (const r of repos) {
    const key = trendEnrichKey(r.owner, r.repo);
    if (seen.has(key)) continue;
    seen.add(key);
    if (!force) {
      const hit = peekRepoCardEntry(key);
      if (hit && takeFreshEnrichEntry(key, now)) {
        out.set(key, hit);
        continue;
      }
    }
    // 缺席、过期或 force：本次重拉（落定后写透刷新时间戳）。
    missing.push(r);
  }
  if (missing.length === 0) return out;
  const capped = missing.slice(0, TREND_ENRICH_MAX_TOTAL);
  let summaries: Awaited<ReturnType<typeof tauriApi.enrichTrendRepos>>;
  try {
    const payload = capped.map((r) => ({ owner: r.owner, repo: r.repo }));
    summaries = board
      ? await tauriApi.enrichTrendRepos(payload, force, board)
      : await tauriApi.enrichTrendRepos(payload, force);
  } catch {
    return out;
  }
  if (isCurrent?.() === false) return out;
  const at = Date.now();
  const resetVersions = new Map<string, string>();
  capped.forEach((r, i) => {
    const row = summaries[i];
    if (!row || !Array.isArray(row.platforms)) return;
    const { updated_at, confirmed_other, assets_incomplete, ...summary } = row;
    const isFresh = isRepoCardSourceFresh(updated_at, at);
    const key = trendEnrichKey(r.owner, r.repo);
    const current = freshRepoCardTimestamp(key, at);
    if (current !== undefined && (!isFresh || Math.floor(current / 1000) > updated_at)) {
      out.set(key, peekRepoCardEntry(key)!);
      return;
    }
    // 确认图标（含 data: 与远端 URL）注入 iconStore M1 缓冲（via=m2），
    // 池内 data: 剥空后 resolveIconWithBuffer 仍能从 M1 回读直显。
    const rawIcon = typeof summary.icon === 'string' ? summary.icon.trim() : '';
    if (isFresh && rawIcon !== '') {
      admitIconHit({ id: key, icon: rawIcon, via: 'm2' });
      const idKey = typeof summary.id === 'string' ? normalizeId(summary.id) : '';
      if (idKey && idKey !== key) admitIconHit({ id: idKey, icon: rawIcon, via: 'm2' });
    }
    // data: 原样透出供当次直显；池入口剥空 data: 但保留富卡本身。
    const s = mergeIconSticky(peekRepoCardEntry(key), summary);
    out.set(key, s);
    if (s.is_cataloged === true || !isFresh) return;
    if (assets_incomplete || (confirmed_other && !s.platforms.length)) {
      resetVersions.set(key, s.latest_version);
      if (assets_incomplete) {
        resetRepoRelease(key, s.latest_version);
        incomplete?.add(key);
      } else {
        recordListPageSignals({ rows: [s], confirmed_other_ids: [key] });
      }
    }
    putRepoCard(key, s, Math.max(updated_at * 1000, current ?? 0));
  });
  if (resetVersions.size) {
    // 搜索和 Star 共享分页卡片，撤版或资产不完整时只替换发布字段，保留列表时间。
    patchSearchListCacheRows(rows => rows.map(row => {
      const version = resetVersions.get(normalizeId(row.id));
      return version === undefined || row.is_cataloged
        ? row
        : { ...row, latest_version: version, platforms: [] };
    }));
  }
  return out;
}

export async function enrichTrendRepos(
  repos: TrendRepo[],
  opts?: { forceRefresh?: boolean; board?: string; isCurrent?: () => boolean; incomplete?: Set<string> },
): Promise<Map<string, AppSummary>> {
  return enrichTrendReposCore(repos, opts?.forceRefresh === true, opts?.board, opts?.isCurrent, opts?.incomplete);
}

/** 格式化星数显示（>=1000 显示为 `k`）。 */
export function formatStars(count: number): string {
  if (count >= 1000) {
    return `${(count / 1000).toFixed(1)}k`;
  }
  return count.toString();
}

type TrendCatalogHit = { row: AppSummary; order: number };
interface TrendCatalogLookup {
  byId: ReadonlyMap<string, TrendCatalogHit>;
  byFullName: ReadonlyMap<string, TrendCatalogHit>;
}

/** 一次预建两个归一索引；同键保留目录里的首个匹配。 */
export function buildTrendCatalogLookup(catalogApps: readonly AppSummary[]): TrendCatalogLookup {
  const byId = new Map<string, TrendCatalogHit>();
  const byFullName = new Map<string, TrendCatalogHit>();
  catalogApps.forEach((row, order) => {
    const id = normalizeId(row.id);
    const owner = normalizeId(row.owner);
    const repo = normalizeId(row.repo);
    const hit = { row, order };
    if (id && !byId.has(id)) byId.set(id, hit);
    if (owner && repo) {
      const key = `${owner}/${repo}`;
      if (!byFullName.has(key)) byFullName.set(key, hit);
    }
  });
  return { byId, byFullName };
}

/** canonical id 或同 owner/repo；不同匹配途径冲突时，保持原 find 的目录顺序。 */
export function matchCatalogApp(trend: TrendRepo, index: TrendCatalogLookup): AppSummary | undefined {
  const id = normalizeId(trend.id);
  const owner = normalizeId(trend.owner);
  const repo = normalizeId(trend.repo);
  let first = index.byId.get(id);
  const consider = (hit: TrendCatalogHit | undefined) => {
    if (hit && (!first || hit.order < first.order)) first = hit;
  };
  consider(index.byFullName.get(id));
  if (owner && repo) consider(index.byFullName.get(`${owner}/${repo}`));
  return first?.row;
}
