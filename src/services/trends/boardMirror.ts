/**
 * 趋势榜镜像合并、lite 补验选择、settle 兜底与详情补丁纯函数集。
 */

import type { AppSummary, TrendRepo } from '../../types';
import type { RepoCardHeal } from '../repoEnrichCache';
import { admitIconHit, resolveIconWithBuffer } from '../iconStore';
import type { LoadingLiteTarget } from '../../lib/platformFilter';
import { DEFAULT_ICON_BG } from '../../styles/tokens';
import { arePlatformsEqual } from '../../utils/appHelper';
import { isDataIcon, isMissingIconForDisplay } from './cache';
import {
  diffRichSummary,
  isPlaceholderDescription,
  markTrendConfirmedOthers,
  putTrendEnrichMemory,
  snapshotTrendConfirmedOthers,
  snapshotTrendEnrichCache,
  snapshotTrendRepoCards,
} from './enrich';

/** 趋势可见行（catalog 富卡 / 未收录裸行）：enrich 编排与过滤共用形状。 */
export type DisplayTrendItem =
  | { type: 'catalog'; app: AppSummary; gain?: number }
  | { type: 'uncataloged'; repo: TrendRepo; gain?: number };

export function boardRepoKeys(repos: readonly TrendRepo[] | undefined): Set<string> {
  const out = new Set<string>();
  for (const r of repos ?? []) {
    if (r.id) out.add(r.id.trim().toLowerCase());
    if (r.owner && r.repo) out.add(`${r.owner.trim().toLowerCase()}/${r.repo.trim().toLowerCase()}`);
  }
  return out;
}

export interface SwrFill {
  snap: Record<string, AppSummary>;
  trustedConcrete: Set<string>;
  l2Confirmed: string[];
}

export function buildSwrFill(repos: TrendRepo[]): SwrFill {
  const snap = snapshotTrendRepoCards(repos);
  const trustedConcrete = new Set(
    Object.entries(snap)
      .filter(([, v]) => !!v.platforms && v.platforms.length > 0)
      .map(([k]) => k),
  );
  const l2Confirmed = snapshotTrendConfirmedOthers(repos);
  return { snap, trustedConcrete, l2Confirmed };
}

export function mergeSwrEnrichedMirror(
  prev: Record<string, AppSummary>,
  snap: Record<string, AppSummary>,
): Record<string, AppSummary> {
  let changed = false;
  const next = { ...prev };
  for (const [k, v] of Object.entries(snap)) {
    const cur = next[k];
    if (!cur) {
      next[k] = v;
      changed = true;
      continue;
    }
    const curHas = !!cur.platforms && cur.platforms.length > 0;
    const incHas = !!v.platforms && v.platforms.length > 0;
    if (!curHas && incHas) {
      next[k] = resolveIconWithBuffer(cur, v);
      changed = true;
      continue;
    }
    const mergedIcon = resolveIconWithBuffer(cur, v);
    if (mergedIcon.icon !== cur.icon) {
      next[k] = mergedIcon;
      changed = true;
    }
  }
  return changed ? next : prev;
}

export function mergeSwrConfirmedMirror(
  prev: Set<string>,
  l2Confirmed: readonly string[],
  snap: Record<string, AppSummary>,
): Set<string> {
  if (!l2Confirmed || l2Confirmed.length === 0) return prev;
  let changed = false;
  const next = new Set(prev);
  for (const k of l2Confirmed) {
    const nk = String(k).trim().toLowerCase();
    if (!nk || next.has(nk)) continue;
    const cur = snap[nk];
    if (cur?.platforms && cur.platforms.length > 0) continue;
    next.add(nk);
    changed = true;
  }
  return changed ? next : prev;
}

export function collectEmptyIconKeys(mirror: Record<string, AppSummary>, cap = 200): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const k of Object.keys(mirror ?? {})) {
    if (out.length >= cap) break;
    const nk = String(k).trim().toLowerCase();
    if (!nk || seen.has(nk)) continue;
    seen.add(nk);
    if (isMissingIconForDisplay(mirror[k]?.icon)) out.push(nk);
  }
  return out;
}

export function mergeDbIconsIntoMirror(
  prev: Record<string, AppSummary>,
  icons: ReadonlyMap<string, string>,
): { next: Record<string, AppSummary>; patchedKeys: string[] } {
  if (icons.size === 0) return { next: prev, patchedKeys: [] };
  const byKey = new Map<string, string>();
  for (const [rawK, rawIcon] of icons.entries()) {
    const nk = String(rawK).trim().toLowerCase();
    if (!nk || byKey.has(nk)) continue;
    if (typeof rawIcon !== 'string' || rawIcon.trim() === '') continue;
    byKey.set(nk, rawIcon);
  }
  if (byKey.size === 0) return { next: prev, patchedKeys: [] };
  let changed = false;
  const next = { ...prev };
  const patchedKeys: string[] = [];
  for (const k of Object.keys(prev)) {
    const cur = prev[k];
    if (!isMissingIconForDisplay(cur?.icon)) continue;
    const alias = String(cur?.id ?? '').trim().toLowerCase();
    const hit =
      byKey.get(String(k).trim().toLowerCase()) ??
      (alias !== '' ? byKey.get(alias) : undefined);
    if (typeof hit !== 'string' || hit.trim() === '' || cur.icon === hit) continue;
    let admitted: string | undefined;
    try {
      const res = admitIconHit({
        id: String(k).trim().toLowerCase() || alias,
        icon: hit,
        via: 'm2',
      });
      if (!res.accepted || !res.icon) continue;
      admitted = res.icon;
    } catch {
      continue;
    }
    if (!admitted || admitted.trim() === '' || cur.icon === admitted) continue;
    next[k] = { ...cur, icon: admitted };
    changed = true;
    patchedKeys.push(k);
  }
  return { next: changed ? next : prev, patchedKeys };
}

export function collectMissingEnrichRepos(
  items: readonly DisplayTrendItem[],
  enrichedApps: Record<string, AppSummary>,
  needsRefresh: ReadonlySet<string>,
): Map<string, TrendRepo> {
  const missing = new Map<string, TrendRepo>();
  for (const item of items) {
    if (item.type !== 'uncataloged') continue;
    const key = item.repo.id.toLowerCase();
    if (missing.has(key)) continue;
    if (!enrichedApps[key] || needsRefresh.has(key)) missing.set(key, item.repo);
  }
  return missing;
}

export function mergeEnrichFoundMirror(
  prev: Record<string, AppSummary>,
  found: Map<string, AppSummary>,
): { next: Record<string, AppSummary>; hasNewEnrich: boolean; concreteKeys: string[] } {
  let changed = false;
  let hasNewEnrich = false;
  const concreteKeys: string[] = [];
  const next = { ...prev };
  for (const [key, app] of found) {
    const prevApp = next[key] ?? prev[key];
    const incomingEmpty = !app.platforms || app.platforms.length === 0;
    const prevHasPlatforms = !!prevApp?.platforms && prevApp.platforms.length > 0;
    if (incomingEmpty && prevHasPlatforms) continue;
    const mergedApp = resolveIconWithBuffer(prevApp, app);
    if (next[key] !== mergedApp) {
      next[key] = mergedApp;
      changed = true;
      if (!prevHasPlatforms) hasNewEnrich = true;
    }
    if (!incomingEmpty) concreteKeys.push(key);
  }
  return { next: changed ? next : prev, hasNewEnrich, concreteKeys };
}

export function removeConfirmedForConcrete(
  prev: Set<string>,
  concreteKeys: readonly string[],
): Set<string> {
  if (!concreteKeys || concreteKeys.length === 0) return prev;
  if (!concreteKeys.some((k) => prev.has(k))) return prev;
  const next = new Set(prev);
  for (const k of concreteKeys) next.delete(k);
  return next;
}

export function addConfirmedMirror(prev: Set<string>, keys: readonly string[]): Set<string> {
  if (!keys || keys.length === 0) return prev;
  let changed = false;
  const next = new Set(prev);
  for (const k of keys) {
    if (!next.has(k)) {
      next.add(k);
      changed = true;
    }
  }
  return changed ? next : prev;
}

export function collectUnmarkAliasKeys(
  patchedKeys: Iterable<string>,
  latest: Record<string, AppSummary>,
): string[] {
  const aliasKeys: string[] = [];
  for (const k of patchedKeys) {
    const nk = String(k).trim().toLowerCase();
    if (!nk) continue;
    aliasKeys.push(nk);
    const curAlias = (latest[nk]?.id || '').trim().toLowerCase();
    if (curAlias !== '' && curAlias !== nk) aliasKeys.push(curAlias);
  }
  return aliasKeys;
}

export function selectLiteTargets(input: {
  rawItems: readonly DisplayTrendItem[];
  enrichedApps: Record<string, AppSummary>;
  combinedConfirmed: ReadonlySet<string>;
  inflight: ReadonlySet<string>;
  trusted: ReadonlySet<string>;
}): {
  targets: LoadingLiteTarget[];
  trustedConcrete: number;
  trustedLoading: number;
  skipped: number;
} {
  const { rawItems, enrichedApps, combinedConfirmed, inflight, trusted } = input;
  let freshSnap: Record<string, AppSummary> | null = null;
  const isFreshConcreteTrusted = (k: string): boolean => {
    if (!trusted.has(k)) return false;
    if (!freshSnap) {
      const boardRepos: TrendRepo[] = [];
      for (const item of rawItems) {
        if (item.type === 'uncataloged') boardRepos.push(item.repo);
      }
      freshSnap = snapshotTrendEnrichCache(boardRepos);
    }
    const hit = freshSnap[k];
    return !!hit?.platforms && hit.platforms.length > 0;
  };
  const targets: LoadingLiteTarget[] = [];
  let trustedLoading = 0;
  let uncatalogedTotal = 0;
  for (const item of rawItems) {
    if (item.type !== 'uncataloged') continue;
    const key = (item.repo.id || '').trim().toLowerCase();
    if (!key) continue;
    uncatalogedTotal += 1;
    const enriched = enrichedApps[key];
    if (!enriched) continue;
    if (enriched.platforms && enriched.platforms.length > 0) continue;
    const enrichedKey = (enriched.id || '').trim().toLowerCase();
    if (
      combinedConfirmed.has(key) ||
      (enrichedKey !== '' && combinedConfirmed.has(enrichedKey))
    ) {
      continue;
    }
    trustedLoading += 1;
    if (targets.length >= 20) continue;
    if (inflight.has(key)) continue;
    if (isFreshConcreteTrusted(key) || (enrichedKey !== '' && isFreshConcreteTrusted(enrichedKey))) {
      continue;
    }
    const liteId = (enriched.id || '').trim() || (item.repo.id || '').trim();
    if (!liteId) continue;
    targets.push({ key, liteId });
  }
  return {
    targets,
    trustedConcrete: trusted.size,
    trustedLoading,
    skipped: uncatalogedTotal - targets.length,
  };
}

export function mergeLitePatchedMirror(
  prev: Record<string, AppSummary>,
  patched: Map<string, string[]>,
): Record<string, AppSummary> {
  let changed = false;
  const next = { ...prev };
  for (const [k, plats] of patched) {
    const cur = next[k] ?? prev[k];
    if (!cur || (cur.platforms && cur.platforms.length > 0)) continue;
    next[k] = { ...cur, platforms: [...plats] };
    changed = true;
  }
  return changed ? next : prev;
}

export function recordLitePatched(
  patched: Map<string, string[]>,
  latest: Record<string, AppSummary>,
): void {
  const toHydrate: Record<string, AppSummary> = {};
  for (const [k, plats] of patched) {
    const normKey = String(k).trim().toLowerCase();
    if (!normKey) continue;
    const cur = latest[normKey];
    if (!cur || (cur.platforms && cur.platforms.length > 0)) continue;
    const icon = isDataIcon(cur.icon) ? '' : cur.icon;
    toHydrate[normKey] = { ...cur, icon, platforms: [...plats] };
  }
  if (Object.keys(toHydrate).length === 0) return;
  putTrendEnrichMemory(toHydrate);
}

export function confirmLiteEmpty(
  confirmedEmpty: readonly string[],
  latest: Record<string, AppSummary>,
): string[] {
  const aliasConfirmed: string[] = [];
  for (const raw of confirmedEmpty) {
    const k = String(raw).trim().toLowerCase();
    if (!k) continue;
    const cur = latest[k];
    if (cur?.platforms && cur.platforms.length > 0) continue;
    aliasConfirmed.push(k);
    const alias = (cur?.id || '').trim().toLowerCase();
    if (alias !== '' && alias !== k) {
      const aliasCur = latest[alias];
      if (!(aliasCur?.platforms && aliasCur.platforms.length > 0)) {
        aliasConfirmed.push(alias);
      }
    }
  }
  if (aliasConfirmed.length === 0) return aliasConfirmed;
  markTrendConfirmedOthers(aliasConfirmed);
  try {
    const toHydrate: Record<string, AppSummary> = {};
    for (const k of aliasConfirmed) {
      const cur = latest[k];
      if (!cur || (cur.platforms && cur.platforms.length > 0)) continue;
      toHydrate[k] = isDataIcon(cur.icon) ? { ...cur, icon: '' } : cur;
    }
    if (Object.keys(toHydrate).length > 0) {
      putTrendEnrichMemory(toHydrate);
    }
  } catch {
    // hydrate 失败不影响确认标记
  }
  return aliasConfirmed;
}

export function collectSettleLoading(
  rawItems: readonly DisplayTrendItem[],
  enrichedApps: Record<string, AppSummary>,
  combinedConfirmed: ReadonlySet<string>,
): { loadingKeys: string[]; repoByKey: Map<string, TrendRepo> } {
  const loadingKeys: string[] = [];
  const repoByKey = new Map<string, TrendRepo>();
  for (const item of rawItems) {
    if (item.type !== 'uncataloged') continue;
    const key = (item.repo.id || '').trim().toLowerCase();
    if (!key) continue;
    if (!repoByKey.has(key)) repoByKey.set(key, item.repo);
    const enriched = enrichedApps[key];
    if (enriched?.platforms && enriched.platforms.length > 0) continue;
    const enrichedKey = (enriched?.id || '').trim().toLowerCase();
    if (
      combinedConfirmed.has(key) ||
      (enrichedKey !== '' && combinedConfirmed.has(enrichedKey))
    ) {
      continue;
    }
    loadingKeys.push(key);
  }
  return { loadingKeys, repoByKey };
}

export function filterStillLoading(
  loadingKeys: readonly string[],
  latestEnriched: Record<string, AppSummary>,
  globalConfirmed: ReadonlySet<string> | undefined,
  localConfirmed: ReadonlySet<string>,
): string[] {
  const stillLoading: string[] = [];
  for (const key of loadingKeys) {
    const cur = latestEnriched[key];
    if (cur?.platforms && cur.platforms.length > 0) continue;
    const curKey = (cur?.id || '').trim().toLowerCase();
    if (globalConfirmed?.has(key) || localConfirmed.has(key)) continue;
    if (curKey !== '' && (globalConfirmed?.has(curKey) || localConfirmed.has(curKey))) continue;
    stillLoading.push(key);
  }
  return stillLoading;
}

function synthesizeSettleSummary(repo: TrendRepo): AppSummary | null {
  if (!repo.id || !repo.owner || !repo.repo) return null;
  const shortName = (repo.repo || repo.name || repo.id).trim() || repo.id;
  return {
    id: repo.id,
    name: shortName,
    owner: repo.owner,
    repo: repo.repo,
    icon: '',
    icon_bg: DEFAULT_ICON_BG,
    description: repo.description ?? '',
    stars: typeof repo.stars === 'number' ? repo.stars : 0,
    forks: typeof repo.forks === 'number' ? repo.forks : 0,
    license: '',
    latest_version: 'latest',
    category: repo.category ?? 'dev',
    category_name: '',
    is_verified: false,
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: [],
  };
}

export function buildSettleHydration(
  stillLoading: readonly string[],
  latestEnriched: Record<string, AppSummary>,
  repoByKey: Map<string, TrendRepo>,
  allRepos: readonly TrendRepo[],
): { toHydrate: Record<string, AppSummary>; aliasKeys: string[] } {
  const toHydrate: Record<string, AppSummary> = {};
  const aliasKeys: string[] = [];
  for (const key of stillLoading) {
    const cur = latestEnriched[key];
    if (cur?.platforms && cur.platforms.length > 0) continue;
    if (cur) {
      const curKey = (cur.id || '').trim().toLowerCase();
      aliasKeys.push(key);
      if (curKey !== '' && curKey !== key) aliasKeys.push(curKey);
      if (isDataIcon(cur.icon)) {
        toHydrate[key] = { ...cur, icon: '' };
      } else if (!toHydrate[key]) {
        toHydrate[key] = cur;
      }
      continue;
    }
    const repo =
      repoByKey.get(key) ?? allRepos.find((r) => (r.id || '').trim().toLowerCase() === key);
    if (!repo) continue;
    const synth = synthesizeSettleSummary(repo);
    if (!synth) continue;
    aliasKeys.push(key);
    toHydrate[key] = synth;
  }
  return { toHydrate, aliasKeys };
}

export function mergeSettleSyntheticMirror(
  prev: Record<string, AppSummary>,
  toHydrate: Record<string, AppSummary>,
): Record<string, AppSummary> {
  if (Object.keys(toHydrate).length === 0) return prev;
  let changed = false;
  const next = { ...prev };
  for (const [k, v] of Object.entries(toHydrate)) {
    if (next[k]) continue;
    next[k] = v;
    changed = true;
  }
  return changed ? next : prev;
}

/** 详情补丁并入单行：平台补齐，其余字段仅取实质变更（图标通道由 iconStore 写口扇出）。 */
function patchHealRow(cur: AppSummary, heal: RepoCardHeal): AppSummary {
  let patched: AppSummary | null = null;
  const platforms = heal.platforms;
  if (platforms && platforms.length > 0 && !arePlatformsEqual(cur.platforms, platforms)) {
    patched = { ...cur, platforms: [...platforms] };
  }
  const summary = heal.summary as unknown as Record<string, unknown>;
  for (const f of diffRichSummary(cur, heal.summary)) {
    patched ??= { ...cur };
    (patched as unknown as Record<string, unknown>)[f] = summary[f];
  }
  return patched ?? cur;
}

/** 尚未 enrich 的本榜行：由详情补丁合成（图标通道置空，占位简介剥空）。 */
function synthesizeHealRow(heal: RepoCardHeal): AppSummary {
  const summary = heal.summary;
  return {
    ...summary,
    description: isPlaceholderDescription(summary.description) ? '' : summary.description,
    description_en:
      typeof summary.description_en === 'string' && isPlaceholderDescription(summary.description_en)
        ? ''
        : summary.description_en,
    icon: '',
    icon_bg: DEFAULT_ICON_BG,
    platforms: heal.platforms && heal.platforms.length > 0 ? [...heal.platforms] : [],
  };
}

/** 将详情补丁并入榜单镜像：命中行（镜像键或行 id 别名）就地补丁，本榜缺席行合成。 */
export function applyRepoCardHealToMirror(
  prev: Record<string, AppSummary>,
  heal: RepoCardHeal,
  repoKeys: ReadonlySet<string>,
): Record<string, AppSummary> {
  const keySet = new Set(heal.keys);
  let next: Record<string, AppSummary> | null = null;
  for (const k of Object.keys(prev)) {
    const cur = prev[k];
    if (!cur) continue;
    const alias = String(cur.id ?? '').trim().toLowerCase();
    if (!keySet.has(k.toLowerCase()) && (alias === '' || !keySet.has(alias))) continue;
    const patched = patchHealRow(cur, heal);
    if (patched === cur) continue;
    next ??= { ...prev };
    next[k] = patched;
  }
  for (const k of heal.keys) {
    if ((next ?? prev)[k] || !repoKeys.has(k)) continue;
    next ??= { ...prev };
    next[k] = synthesizeHealRow(heal);
  }
  return next ?? prev;
}
