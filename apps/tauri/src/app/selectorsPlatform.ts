/**
 * 平台过滤、侧栏平台分布计数、已装/纳管状态与收藏/收录计数纯选择器。
 */

import type { AppSummary, InstalledApp, UpdateItem } from '../types';
import { inferInstalledFallbackPlatforms } from '../views/manage/manageModel';
import {
  PLATFORM_IDS,
  isPlatformLoading,
  matchPlatformSet,
  matchPlatformSetWithLoading,
  normalizePlatform,
  type PlatformId,
} from '../lib/platformFilter';
import { normalizeId } from '../services/normalizeId';
import { rowAliasKeys } from './selectorsCatalog';

/** 收录页计数所需的最小条目形状（与 `DraftEntry` 结构兼容）。 */
export interface PendingCountEntry {
  item: { platforms?: readonly string[] };
  archived: boolean;
}

/** 平台分布计数：侧栏 6 枚平台芯片下方的数字。 */
export type PlatformCounts = Record<PlatformId, number>;

/** 统计未归档且匹配当前平台筛选的收录页条目数。 */
export function selectPendingFilteredCount(
  entries: readonly PendingCountEntry[],
  selectedPlatforms: ReadonlySet<string>,
): number {
  let n = 0;
  for (const e of entries) {
    if (e.archived) continue;
    if (matchPlatformSet({ platforms: [...(e.item.platforms ?? [])] }, selectedPlatforms)) n++;
  }
  return n;
}

/** 已装应用的平台行：`id` 保持已装行原值，平台按「目录 → 水合卡片 → 安装方式兜底」解析。 */
export interface InstalledPlatformRow {
  id: string;
  platforms: string[];
}

/** 为每条已装应用解析平台列表，按「目录行 → 水合卡片 → 安装方式推断」回退。 */
export function resolveInstalledPlatformRows(
  installedApps: readonly InstalledApp[],
  appsById: ReadonlyMap<string, AppSummary>,
  hydratedById: ReadonlyMap<string, AppSummary>,
  hostPlatform: PlatformId,
): InstalledPlatformRow[] {
  return installedApps.map((inst) => {
    const key = normalizeId(inst.app_id);
    const catalogEntry = appsById.get(key);
    if (catalogEntry) return { id: inst.app_id, platforms: catalogEntry.platforms ?? [] };
    const card = hydratedById.get(key);
    if (card?.platforms && card.platforms.length > 0) return { id: inst.app_id, platforms: card.platforms };
    return { id: inst.app_id, platforms: inferInstalledFallbackPlatforms(inst.install_method, hostPlatform) };
  });
}

function buildInstalledRowLookup(rows: readonly InstalledPlatformRow[]): Map<string, InstalledPlatformRow> {
  const map = new Map<string, InstalledPlatformRow>();
  for (const r of rows) {
    const k = normalizeId(r.id);
    if (k && !map.has(k)) map.set(k, r);
  }
  return map;
}

/** 已装列表按平台行过滤（非空选择时加载中行可见，落定后走 matchPlatformSet）。 */
export function selectPlatformFilteredInstalled(
  installedApps: readonly InstalledApp[],
  rows: readonly InstalledPlatformRow[],
  selectedPlatforms: ReadonlySet<string>,
  platformResolvedOtherIds: ReadonlySet<string>,
): InstalledApp[] {
  if (selectedPlatforms.size === 0) return [];
  const byId = buildInstalledRowLookup(rows);
  return installedApps.filter((inst) => {
    const row = byId.get(normalizeId(inst.app_id));
    return !row || matchPlatformSetWithLoading(row, selectedPlatforms, platformResolvedOtherIds);
  });
}

/** 更新快照按对应已装应用的平台行过滤；无已装行的更新项不属于「我的应用」，一并排除。 */
export function selectPlatformFilteredUpdates(
  updates: readonly UpdateItem[],
  rows: readonly InstalledPlatformRow[],
  selectedPlatforms: ReadonlySet<string>,
  platformResolvedOtherIds: ReadonlySet<string>,
): UpdateItem[] {
  const byId = buildInstalledRowLookup(rows);
  return updates.filter((u) => {
    const row = byId.get(normalizeId(u.app_id));
    return Boolean(row) && matchPlatformSetWithLoading(row!, selectedPlatforms, platformResolvedOtherIds);
  });
}

/** 目录与补充行按 `normalizeId` 去重合并（目录行优先），不过平台过滤。 */
export function mergeUniqueById(base: AppSummary[], extras: readonly AppSummary[]): AppSummary[] {
  if (extras.length === 0) return base;
  const seen = new Set<string>();
  for (const a of base) {
    const k = normalizeId(a.id);
    if (k) seen.add(k);
  }
  const out = [...base];
  for (const e of extras) {
    const k = normalizeId(e.id);
    if (!k || seen.has(k)) continue;
    seen.add(k);
    out.push(e);
  }
  return out.length === base.length ? base : out;
}

export function selectPlatformFilteredApps(
  apps: AppSummary[],
  selectedPlatforms: Set<PlatformId>,
  platformResolvedOtherIds: Set<string>,
): AppSummary[] {
  return apps.filter((a) => matchPlatformSetWithLoading(a, selectedPlatforms, platformResolvedOtherIds));
}

export function selectPlatformCounts(
  apps: readonly Pick<AppSummary, 'id' | 'platforms'>[],
  platformResolvedOtherIds: ReadonlySet<string>,
): Record<PlatformId, number> {
  const counts = {} as Record<PlatformId, number>;
  for (const id of PLATFORM_IDS) {
    counts[id] = 0;
  }
  const known = new Set<string>(PLATFORM_IDS as readonly string[]);
  for (const a of apps) {
    if (!a.platforms || a.platforms.length === 0) {
      // 加载中：暂不计入任何桶；已确认 other：仅计 other 桶
      if (isPlatformLoading(a, platformResolvedOtherIds)) continue;
      counts['other'] += 1;
      continue;
    }
    const seen = new Set<string>();
    for (const p of a.platforms) {
      const n = normalizePlatform(p);
      if (known.has(n) && !seen.has(n)) {
        seen.add(n);
        counts[n as PlatformId] += 1;
      }
    }
  }
  return counts;
}

/** 按行别名键去重并合并多组应用的平台并集，供侧栏平台计数。 */
export function mergeAppsForPlatformCounts(
  baseApps: readonly AppSummary[],
  extraApps: readonly AppSummary[] = [],
): AppSummary[] {
  const aliasToIndex = new Map<string, number>();
  const out: AppSummary[] = [];

  const appendOrMerge = (app: AppSummary) => {
    const keys = rowAliasKeys(app);
    let existingIdx: number | undefined;
    for (const k of keys) {
      const hit = aliasToIndex.get(k);
      if (hit !== undefined) {
        existingIdx = hit;
        break;
      }
    }
    if (existingIdx === undefined) {
      const idx = out.length;
      out.push(app);
      for (const k of keys) aliasToIndex.set(k, idx);
      return;
    }
    for (const k of keys) {
      if (!aliasToIndex.has(k)) aliasToIndex.set(k, existingIdx);
    }
    const existing = out[existingIdx];
    const nextPlatforms = app.platforms ?? [];
    const existingPlatforms = existing.platforms ?? [];
    if (nextPlatforms.length === 0) {
      if (existingPlatforms.length === 0 && !existing.id.includes('/') && app.id.includes('/')) {
        out[existingIdx] = app;
      }
      return;
    }
    if (existingPlatforms.length === 0) {
      out[existingIdx] = app;
      return;
    }
    const seen = new Set(existingPlatforms.map(normalizePlatform));
    const additions = nextPlatforms.filter((p) => {
      const n = normalizePlatform(p);
      if (seen.has(n)) return false;
      seen.add(n);
      return true;
    });
    if (additions.length > 0) {
      out[existingIdx] = { ...existing, platforms: [...existingPlatforms, ...additions] };
    }
  };

  for (const a of baseApps) appendOrMerge(a);
  for (const a of extraApps) appendOrMerge(a);
  return out;
}

export function buildAppsById(apps: AppSummary[]): Map<string, AppSummary> {
  const map = new Map<string, AppSummary>();
  for (const a of apps) {
    const key = normalizeId(a.id);
    if (!key) continue;
    if (!map.has(key)) map.set(key, a);
  }
  return map;
}

/** 构建包含原始 id 与 `normalizeId` 归一 id 的已安装集合。 */
export function buildInstalledIdSet(installedApps: InstalledApp[]): Set<string> {
  const set = new Set<string>();
  for (const a of installedApps) {
    set.add(a.app_id);
    const n = normalizeId(a.app_id);
    if (n) set.add(n);
  }
  return set;
}

/** 判断应用是否已纳入 YeZi 管理（大小写归一）。 */
export function isManaged(id: string, managedIds: Set<string>): boolean {
  if (!id || managedIds.size === 0) return false;
  if (managedIds.has(id)) return true;
  const n = normalizeId(id);
  if (n && managedIds.has(n)) return true;
  return false;
}

/** 判断应用是否已安装（原始键与 `normalizeId` 归一键均命中）。 */
export function isInstalled(id: string, installedIds: Set<string> | null | undefined): boolean {
  if (!id || !installedIds || installedIds.size === 0) return false;
  if (installedIds.has(id)) return true;
  const n = normalizeId(id);
  if (n && installedIds.has(n)) return true;
  return false;
}

/** 返回三态纳管状态：`null` 表示列表尚未加载完成，避免冷启闪烁。 */
export function selectManagedState(
  id: string,
  managedIds: Set<string> | null,
): boolean | null {
  if (managedIds === null) return null;
  return isManaged(id, managedIds);
}

/** 徽标三态（单测与文档口径，组件布尔 props 为其展开形态）。 */
type BadgeState = 'managed' | 'none' | 'unknown';

export function selectBadgeState(
  id: string,
  installedIds: Set<string> | null | undefined,
  managedIds: Set<string> | null,
): BadgeState {
  if (!id) return 'none';
  if (managedIds === null) return isInstalled(id, installedIds) ? 'unknown' : 'none';
  if (isManaged(id, managedIds)) return 'managed';
  return 'none';
}

/** 合并平台过滤后的收录段与未收录占位段（小写 id 去重）。 */
export function selectFavoritesViewApps(
  platformFilteredApps: AppSummary[],
  uncatalogedExtraApps: AppSummary[],
  selectedPlatforms: Set<PlatformId>,
  platformResolvedOtherIds: Set<string>,
): AppSummary[] {
  if (uncatalogedExtraApps.length === 0) return platformFilteredApps;
  const filteredExtras = uncatalogedExtraApps.filter((a) =>
    matchPlatformSetWithLoading(a, selectedPlatforms, platformResolvedOtherIds),
  );
  if (filteredExtras.length === 0) return platformFilteredApps;
  const baseLower = new Set<string>();
  for (const a of platformFilteredApps) {
    const k = normalizeId(a.id);
    if (k) baseLower.add(k);
  }
  const deduped = filteredExtras.filter((e) => {
    const k = normalizeId(e.id);
    return k !== '' && !baseLower.has(k);
  });
  if (deduped.length === 0) return platformFilteredApps;
  return [...platformFilteredApps, ...deduped];
}
