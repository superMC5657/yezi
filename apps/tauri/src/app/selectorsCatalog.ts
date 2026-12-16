/**
 * 目录合并、行别名归一与 `is_cataloged` / `source='local'` 纯标注选择器。
 */

import type { AppSummary } from '../types';
import { healSummaryPlaceholders } from '../services/repoEnrichCache';
import { normalizeId } from '../services/normalizeId';
import { filterMaskedRecentViews } from '../services/recentViewsMask';
import { isCollectedStatus, itemToSummary, type DraftItem, type DraftStatus } from '../services/custom';

/** 自维护 overlay 开关默认值：开（关闭即隐藏全部 custom 行）。 */
export const SHOW_CUSTOM_DEFAULT = true;

/** 带 source 标记的合并行（custom 标 source=custom，local 标 source=local，is_cataloged 恒 true）。 */
type MergedAppRow = AppSummary & {
  source?: string;
  is_cataloged?: boolean;
  status?: string;
};

/** 行身份（id / owner / repo 任一形态）：别名归一与本地命中判定的最小输入。 */
export type RowIdentity = { id?: unknown; owner?: unknown; repo?: unknown; forge?: unknown };

/** 是否为自维护行（source=custom 即是；category external 原样保留，不参与判定）。 */
function isCustomAppRow(app: { source?: string }): boolean {
  return app.source === 'custom';
}

/** 是否为本地收录行（source=local 即是，已收录可搜可装，徽标走橘黄 local 变体）。 */
function isLocalAppRow(app: { source?: string }): boolean {
  return app.source === 'local';
}

/** 本地收录态判定（实现位于 `services/custom`）。 */
export { isCollectedStatus };

/** 判定状态是否属于本地库成员（已收录或已提交）。 */
export function isLocalLibraryStatus(status: unknown): boolean {
  return isCollectedStatus(status) || status === 'submitted';
}

/** 本地收录行打标（source=local，is_cataloged 恒 true；已盖章行原引用透传，不克隆）。 */
function markLocalSource<T extends AppSummary>(app: T): MergedAppRow {
  if (
    app.source === 'local' &&
    app.is_cataloged === true &&
    typeof app.status === 'string' &&
    app.status !== ''
  ) {
    return app;
  }
  return { ...app, source: 'local', is_cataloged: true };
}

/** 判定应用是否在各文本字段中匹配搜索词。 */
function appMatchesQuery(app: AppSummary, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  const name = (app.name || '').toLowerCase();
  const id = (app.id || '').toLowerCase();
  const owner = (app.owner || '').toLowerCase();
  const repo = (app.repo || '').toLowerCase();
  const desc = (app.description || '').toLowerCase();
  const descEn = (app.description_en || '').toLowerCase();
  const cat = (app.category || '').toLowerCase();
  const catName = (app.category_name || '').toLowerCase();
  const rawAliases = (app as { aliases?: unknown }).aliases;
  const aliases = Array.isArray(rawAliases)
    ? rawAliases.map((a: unknown) => (typeof a === 'string' ? a.toLowerCase() : ''))
    : [];

  return (
    name.includes(q) ||
    id.includes(q) ||
    owner.includes(q) ||
    repo.includes(q) ||
    desc.includes(q) ||
    descEn.includes(q) ||
    cat === q ||
    catName === q ||
    aliases.some((a: string) => a.includes(q))
  );
}

/**
 * 合并远端目录与本地库补位行（远端优先去重），并为同仓远端行叠加本地标记。
 * 传入非空 `searchQuery` 时按词过滤补位行。
 */
export function selectMergedCatalogApps(
  remote: AppSummary[],
  custom: readonly unknown[],
  showCustom: boolean = SHOW_CUSTOM_DEFAULT,
  searchQuery?: string,
): AppSummary[] {
  if (!showCustom || custom.length === 0) return remote;
  const q = typeof searchQuery === 'string' ? searchQuery.trim().toLowerCase() : '';
  const isSearching = q.length > 0;
  const seen = new Set<string>();
  for (const r of remote) {
    const k = normalizeId(r.id);
    if (k) seen.add(k);
  }
  // 收录态 overlay 用别名集（大小写/owner/repo/前后缀漂移仍命中，如 openchamber 大小写变体）：
  // 去重语义不动（仍仅 id 归一去重），仅对远端已存在同仓行叠加 local 标记（蓝优先）。
  const collectedAliasStatus = new Map<string, unknown>();
  const collectedBases: Array<{ base: AppSummary; status: unknown }> = [];
  for (const c of custom) {
    if (!c || typeof c !== 'object') continue;
    let base: AppSummary | null = null;
    let status: unknown;
    let archived: unknown;
    if ('item' in (c as Record<string, unknown>) && (c as { item?: unknown }).item) {
      const entry = c as { item: DraftItem; status?: unknown; archived?: unknown };
      status = entry.status;
      archived = entry.archived;
      if (!isLocalLibraryStatus(status) || archived) continue;
      if (!entry.item || typeof entry.item.id !== 'string' || !entry.item.id) continue;
      base = itemToSummary(entry.item, status as DraftStatus);
    } else {
      const row = c as AppSummary & { status?: unknown; archived?: unknown };
      status = (row as { status?: unknown }).status;
      archived = (row as { archived?: unknown }).archived;
      if (!isLocalLibraryStatus(status) || archived) continue;
      if (!row.id) continue;
      // 扁平行已是摘要形态（useCustomApps 侧经 entryToCollectedSummary 转换后仍带 status），直接复用。
      base = row as AppSummary;
    }
    if (!base) continue;
    const wantStatus = typeof status === 'string' && status ? status : 'collected';
    for (const k of rowAliasKeys(base)) {
      if (!collectedAliasStatus.has(k)) collectedAliasStatus.set(k, wantStatus);
    }
    collectedBases.push({ base, status: wantStatus });
  }
  if (collectedBases.length === 0) return remote;
  let appended = false;
  const out: AppSummary[] = [...remote];
  for (const { base, status } of collectedBases) {
    if (isSearching && !appMatchesQuery(base, q)) {
      continue;
    }
    const k = normalizeId(base.id);
    if (!k || seen.has(k)) continue;
    seen.add(k);
    // 补位行携带库内状态（草稿已被上方过滤）：已盖章行保持原引用，摘要投影补 status。
    const withStatus =
      (base as { status?: unknown }).status === status
        ? base
        : ({ ...base, status } as AppSummary);
    out.push(markLocalSource(withStatus));
    appended = true;
  }
  // 远端已存在同仓行叠加 local（蓝优先：已验证不叠加；custom 草稿行不参与，此处仅 remote）：
  // 不改顺序/去重，仅搬标记供黄标判定；custom 就绪前后经引用变化重标（缺席透传 remote 本体）。
  let overlaid = false;
  const remoteCount = remote.length;
  for (let i = 0; i < remoteCount; i++) {
    const r = out[i];
    if (!r || r.is_verified === true) continue;
    if (isCustomAppRow(r) || isLocalAppRow(r)) continue;
    const keys = rowAliasKeys(r);
    let hitStatus: unknown;
    let hit = false;
    for (const k of keys) {
      if (collectedAliasStatus.has(k)) {
        hit = true;
        hitStatus = collectedAliasStatus.get(k);
        break;
      }
    }
    if (!hit) continue;
    const wantStatus = typeof hitStatus === 'string' && hitStatus ? hitStatus : 'collected';
    if (r.source === 'local' && r.status === wantStatus && r.is_cataloged === true) continue;
    out[i] = { ...r, source: 'local', status: wantStatus, is_cataloged: true };
    overlaid = true;
  }
  if (!appended && !overlaid) return remote;
  return out;
}

/** catalog id 集（含行别名归一，去空去重）。 */
export function buildCatalogIdSet(catalogApps: readonly AppSummary[]): Set<string> {
  const out = new Set<string>();
  for (const a of catalogApps) {
    if (!a) continue;
    for (const k of rowAliasKeys(a)) out.add(k);
  }
  return out;
}

export function buildVerifiedCatalogIdSet(catalogApps: readonly AppSummary[]): Set<string> {
  return buildCatalogIdSet(catalogApps.filter((row) => row.is_verified === true));
}

export function stampRecentVerification<T extends AppSummary>(row: T, verifiedIds: ReadonlySet<string>): T {
  const is_verified = hasIdAliasMatch(row, verifiedIds);
  return row.is_verified === is_verified ? row : { ...row, is_verified };
}

/** 历史只保留浏览快照；已加载目录（含空目录）才是认证标记的来源。 */
export function prepareRecentViews(
  recents: readonly AppSummary[],
  fullCatalogApps: readonly AppSummary[] | undefined,
  fallbackCatalogApps: readonly AppSummary[],
  localApps: readonly AppSummary[] | undefined,
): AppSummary[] {
  const visible = filterMaskedRecentViews(recents);
  const catalogIds = buildCatalogIdSet(fullCatalogApps ?? fallbackCatalogApps);
  const verifiedIds = fullCatalogApps && buildVerifiedCatalogIdSet(fullCatalogApps);
  return visible.map((r) => {
    const row = verifiedIds ? stampRecentVerification(r, verifiedIds) : r;
    return healSummaryPlaceholders(annotateIsCataloged(row, catalogIds, localApps));
  });
}

/** 选取未裁剪全量目录，缺席时回退当前列表。 */
export function selectCatalogBase(
  fullCatalogApps: readonly AppSummary[] | undefined,
  apps: readonly AppSummary[],
): readonly AppSummary[] {
  return fullCatalogApps && fullCatalogApps.length > 0 ? fullCatalogApps : apps;
}

/** 别名命中集判断（id / GitHub owner-repo 归一，供 customIds / catalogIds 共用）。 */
export function hasIdAliasMatch(
  row: RowIdentity,
  idSet?: ReadonlySet<string>,
): boolean {
  if (!idSet || idSet.size === 0) return false;
  for (const k of rowAliasKeys(row)) {
    if (idSet.has(k)) return true;
  }
  return false;
}

/**
 * 为单行补齐 `is_cataloged` 与未验证本地收录的 `source='local'` 标记（无变更返回原引用）。
 * 后端投影为权威来源，此处用于乐观本地行与缺省字段载荷的展示补齐。
 */
export function annotateIsCataloged<T extends AppSummary>(
  row: T,
  catalogIds: ReadonlySet<string>,
  localAppsOrIds?: readonly AppSummary[] | ReadonlySet<string>,
): T {
  if (isCustomAppRow(row)) {
    return row.is_cataloged === true ? row : ({ ...row, is_cataloged: true } as T);
  }
  if (isLocalAppRow(row)) {
    // 给了本地 lookup 时以 lookup 为准（未命中即陈旧标注，落到下方按目录纠正）；
    // lookup 缺席（customApps 未加载）时信任后端盖章原样透传。
    if (localAppsOrIds === undefined || didHitLocal(row, localAppsOrIds).hit) {
      return row.is_cataloged === true ? row : ({ ...row, is_cataloged: true } as T);
    }
  }
  // 蓝标优先：已验证行不叠加本地标记（仍走蓝），仅显式 is_cataloged。
  const localHit = didHitLocal(row, localAppsOrIds);
  if (row.is_verified !== true && localHit.hit) {
    const wantStatus = localHit.status ?? 'collected';
    if (row.is_cataloged === true && row.source === 'local' && row.status === wantStatus) {
      return row;
    }
    return {
      ...row,
      source: 'local',
      status: wantStatus,
      is_cataloged: true,
    } as T;
  }
  const expected = hasIdAliasMatch(row, catalogIds);
  // 失效本地标注（本地收录已退回/删除等情形）：source/status 一并清掉，
  // 否则仅纠 is_cataloged 会让黄标判定继续读到残留 source。
  const staleLocalMark =
    row.source === 'local' || isCollectedStatus(row.status);
  if (!staleLocalMark) {
    if (typeof row.is_cataloged === 'boolean' && row.is_cataloged === expected) return row;
    return { ...row, is_cataloged: expected } as T;
  }
  return {
    ...row,
    is_cataloged: expected,
    source: expected ? 'remote' : undefined,
    status: undefined,
  } as T;
}

/**
 * 按当前本地收录集合重标历史行（`undefined` 表示未加载，原样透传；无变化返回原引用）。
 */
export function restampLocalMarks<T extends AppSummary>(
  rows: T[],
  catalogIds: ReadonlySet<string>,
  localApps?: readonly AppSummary[] | ReadonlySet<string>,
): T[] {
  if (!localApps || rows.length === 0) return rows;
  let changed = false;
  const next = rows.map((row) => {
    const n = annotateIsCataloged(row, catalogIds, localApps);
    if (n !== row) changed = true;
    return n;
  });
  return changed ? next : rows;
}

/** 返回规范化的行别名键；非 GitHub forge 仅保留自身 canonical id。 */
export function rowAliasKeys(row: RowIdentity): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  const push = (k: string): void => {
    if (!k || seen.has(k)) return;
    seen.add(k);
    out.push(k);
  };
  const idKey = normalizeId(row?.id);
  if (idKey) {
    push(idKey);
  }
  const forgeRaw = typeof row?.forge === 'string' ? row.forge.trim().toLowerCase() : '';
  const isNonGithubForge =
    (idKey.includes(':') && !idKey.startsWith('github:')) ||
    (forgeRaw !== '' && forgeRaw !== 'github');
  if (!isNonGithubForge) {
    const raw = String(row?.id ?? '').trim().toLowerCase();
    if (raw.startsWith('github.com/')) {
      const segs = raw.slice('github.com/'.length).split('/').filter(Boolean);
      if (segs.length === 2) {
        const shortKey = normalizeId(`${segs[0]}/${segs[1]}`);
        if (shortKey) push(shortKey);
      }
    }
    if (typeof row?.owner === 'string' && typeof row?.repo === 'string') {
      const coord = normalizeId(`${row.owner.trim()}/${row.repo.trim()}`);
      if (coord && coord !== '/') push(coord);
    }
  }
  return out;
}

/** 本地命中判定（含 status 搬运；Set 口径无 status 时回落 'collected'；数组口径仅认 source=local/status collected 系）。 */
function didHitLocal(
  row: RowIdentity,
  localAppsOrIds?: readonly AppSummary[] | ReadonlySet<string>,
): { hit: boolean; status?: unknown } {
  if (!localAppsOrIds) return { hit: false };
  const rowKeys = rowAliasKeys(row);
  if (rowKeys.length === 0) return { hit: false };
  const rowKeySet = new Set(rowKeys);
  if (localAppsOrIds instanceof Set) {
    // Set 口径经行别名归一展开后求交（大小写/前后缀漂移仍命中，口径与数组侧一致）。
    const expanded = new Set<string>();
    for (const raw of localAppsOrIds as ReadonlySet<string>) {
      if (typeof raw !== 'string') continue;
      for (const k of rowAliasKeys({ id: raw })) expanded.add(k);
    }
    for (const k of rowKeySet) {
      if (expanded.has(k)) return { hit: true, status: 'collected' };
    }
    return { hit: false };
  }
  const statusByAlias = new Map<string, unknown>();
  for (const l of localAppsOrIds) {
    if (!l || typeof (l as AppSummary).id !== 'string') continue;
    const src = (l as { source?: unknown }).source;
    const st = (l as { status?: unknown }).status;
    const isLocalRow = src === 'local' || isLocalLibraryStatus(st);
    if (!isLocalRow) continue;
    const keys = rowAliasKeys(l as AppSummary);
    const wantStatus = typeof st === 'string' && st ? st : 'collected';
    for (const k of keys) {
      if (!statusByAlias.has(k)) statusByAlias.set(k, wantStatus);
    }
  }
  for (const k of rowKeySet) {
    if (statusByAlias.has(k)) return { hit: true, status: statusByAlias.get(k) };
  }
  return { hit: false };
}

/** 从目录数组中提取本地收录行（source=local）供在线叠加，不改排序/去重语义。 */
function collectLocalFromCatalog(catalogApps: readonly AppSummary[]): AppSummary[] {
  const out: AppSummary[] = [];
  for (const c of catalogApps) {
    if (!c) continue;
    if ((c as { source?: unknown }).source === 'local') out.push(c);
  }
  return out;
}

/** 合并显式本地（数组或 Set 口径）与目录自带本地行，统一为数组 lookup（不改排序/去重）。 */
export function mergeLocalLookups(
  inferred: AppSummary[],
  explicit?: readonly AppSummary[] | ReadonlySet<string>,
): AppSummary[] | undefined {
  const out: AppSummary[] = [...inferred];
  if (explicit) {
    if (explicit instanceof Set) {
      for (const id of explicit) {
        const k = normalizeId(id);
        if (!k) continue;
        out.push({ id: k, status: 'collected' } as unknown as AppSummary);
      }
    } else {
      const arr = explicit as readonly AppSummary[];
      if (arr.length > 0) out.push(...arr);
    }
  }
  return out.length > 0 ? out : undefined;
}

/** 目录自带本地行 + 显式本地统一为数组 lookup（在线/enrich 双处共用，不改排序/去重）。 */
function resolveLocalLookup(
  catalogAppsOrIds: readonly AppSummary[] | ReadonlySet<string>,
  localAppsOrIds?: readonly AppSummary[] | ReadonlySet<string>,
): AppSummary[] | undefined {
  const inferred =
    catalogAppsOrIds instanceof Set ? [] : collectLocalFromCatalog(catalogAppsOrIds as readonly AppSummary[]);
  return mergeLocalLookups(inferred, localAppsOrIds);
}

/** 为在线列表标注 `is_cataloged` 与未验证本地收录的 `source='local'` 标记。 */
export function annotateOnlineCataloged<T extends AppSummary>(
  onlineApps: readonly T[],
  catalogAppsOrIds: readonly AppSummary[] | ReadonlySet<string>,
  localAppsOrIds?: readonly AppSummary[] | ReadonlySet<string>,
): T[] {
  if (onlineApps.length === 0) return onlineApps as T[];
  const catalogIds =
    catalogAppsOrIds instanceof Set
      ? catalogAppsOrIds
      : buildCatalogIdSet(catalogAppsOrIds as readonly AppSummary[]);
  // 目录自带本地行与显式本地统一为 lookup（不改排序/去重，仅搬标记供 badge 判定）。
  const localLookup = resolveLocalLookup(catalogAppsOrIds, localAppsOrIds);
  let changed = false;
  const out = onlineApps.map((r) => {
    const next = annotateIsCataloged(r, catalogIds, localLookup);
    if (next !== (r as T)) changed = true;
    return next;
  });
  return changed ? out : (onlineApps as T[]);
}

/** 为趋势富卡镜像记录标注 `is_cataloged` 与本地标记，无变更返回原引用。 */
export function annotateEnrichMirrorCataloged(
  mirror: Record<string, AppSummary>,
  catalogAppsOrIds: readonly AppSummary[] | ReadonlySet<string>,
  localAppsOrIds?: readonly AppSummary[] | ReadonlySet<string>,
): Record<string, AppSummary> {
  const keys = Object.keys(mirror);
  if (keys.length === 0) return mirror;
  const catalogIds =
    catalogAppsOrIds instanceof Set
      ? catalogAppsOrIds
      : buildCatalogIdSet(catalogAppsOrIds as readonly AppSummary[]);
  const localLookup = resolveLocalLookup(catalogAppsOrIds, localAppsOrIds);
  let changed = false;
  const next: Record<string, AppSummary> = { ...mirror };
  for (const k of keys) {
    const cur = mirror[k];
    if (!cur) continue;
    const annotated = annotateIsCataloged(cur, catalogIds, localLookup);
    if (annotated !== cur) {
      next[k] = annotated;
      changed = true;
    }
  }
  return changed ? next : mirror;
}

/** 为命中本地收录且未验证的行补齐 `source='local'` 与 `is_cataloged=true`。 */
export function annotateLocalSource<T extends AppSummary>(
  row: T,
  localAppsOrIds?: readonly AppSummary[] | ReadonlySet<string>,
): T {
  if (row.is_verified === true || isCustomAppRow(row)) return row;
  if (isLocalAppRow(row)) {
    return row.is_cataloged === true ? row : ({ ...row, is_cataloged: true } as T);
  }
  const hit = didHitLocal(row, localAppsOrIds);
  if (!hit.hit) return row;
  const wantStatus = hit.status ?? 'collected';
  if (row.is_cataloged === true && row.status === wantStatus) return row;
  return { ...row, source: 'local', status: wantStatus, is_cataloged: true } as T;
}

/** 判定裸行（未认证且命中本地收录）是否显示本地收录徽标。 */
export function resolveBareRowLocalBadgeVariant(
  row: RowIdentity & { is_verified?: boolean },
  localAppsOrIds?: readonly AppSummary[] | ReadonlySet<string>,
): 'local' | null {
  if (row.is_verified === true) return null;
  return didHitLocal(row, localAppsOrIds).hit ? 'local' : null;
}

/** 列表项是否命中查询（名称 / owner / repo / 分类）。 */
export function matchesAppText(app: AppSummary, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return (
    app.name.toLowerCase().includes(q) ||
    app.owner.toLowerCase().includes(q) ||
    app.repo.toLowerCase().includes(q) ||
    app.category_name.toLowerCase().includes(q)
  );
}
