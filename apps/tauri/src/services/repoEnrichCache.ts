import { isReservedAssetOrigin, isResolvedLocalAssetUrl } from './localAssetUrl';
/**
 * 单仓富卡共享缓存（`Repo Enrich Cache`）：SQLite `repo_card_cache` 的前端 M1 镜像，
 * 搜索、趋势、Star 列表与应用详情共用同一池。
 *
 * - 卡片表 12h TTL / 600 条 FIFO；已确认 Other 表同口径；
 * - 写入按字段非破坏合并，空平台不覆盖具平台，具平台到达即撤销已确认 Other；
 * - `data:` 图标仅转交 iconStore M1 缓冲（`via: 'm2'`），池内剥空；
 * - 详情落定经 `upsertRepoCardFromDetail` 单点合入并向 `subscribeRepoCardHeals` 订阅方扇出；
 * - 登出时按记录的私有仓库 id 清池。
 */
import type { AppDetail, AppSummary, HydratedRepoCard, TrendRepo } from '../types';
import descriptionMarkers from '../../../../crates/yezi-model/data/description-placeholders.txt?raw';
import { isAppCataloged } from '../utils/appHelper';
import { tauriApi } from './api';
import { admitIconHit, clearPrivateIcons, resolveIconWithBuffer } from './iconStore';
import { coordKeyOf, normalizeId } from './normalizeId';

/* A. 容量、口径与字段判定 */

/** 富卡池 TTL：12h（坐标元数据日内几乎不变，与 DOFORCE 快照同口径）。 */
export const REPO_ENRICH_CACHE_TTL_MS = 12 * 60 * 60 * 1000;
/** 富卡池至多 600 条（与 iconStore 同容量）。 */
export const REPO_ENRICH_CACHE_MAX_ENTRIES = 600;

/** 已确认 Other 标记 TTL；到期后重验，具平台到达时自动覆盖。 */
const CONFIRMED_OTHER_TTL_MS = REPO_ENRICH_CACHE_TTL_MS;
/** 已确认 Other 标记至多 600 条，FIFO 裁剪。 */
const CONFIRMED_OTHER_MAX_ENTRIES = 600;

const RICH_CATEGORY_PLACEHOLDERS = new Set(['', 'external', 'dev', 'system']);
/** 卡片渲染与 Core 共用同一份合成简介文案。 */
const RICH_DESCRIPTION_PLACEHOLDERS = descriptionMarkers.trim().split(/\r?\n/);

export function isPlaceholderDescription(v: unknown, cataloged = false): boolean {
  if (typeof v !== 'string') return false;
  const text = v.trim().toLowerCase();
  if (text === '...' || text === '-' || text === 'no description') return true;
  return RICH_DESCRIPTION_PLACEHOLDERS.some(marker => cataloged ? text === marker : text.includes(marker));
}

/** 具平台判定：platforms 非空数组即具平台；空/缺失一律 loading。 */
function hasConcretePlatforms(platforms: unknown): boolean {
  return Array.isArray(platforms) && platforms.length > 0;
}

function readLoose(obj: object, key: string): unknown {
  return (obj as Record<string, unknown>)[key];
}

function writeLoose(obj: object, key: string, value: unknown): void {
  (obj as Record<string, unknown>)[key] = value;
}

function richStr(v: unknown): string {
  return typeof v === 'string' ? v.trim() : '';
}

function isBlank(v: unknown): boolean {
  return typeof v !== 'string' || v.trim() === '';
}

function isPlaceholderText(v: unknown): boolean {
  return isBlank(v) || isPlaceholderDescription(v);
}

function isPlaceholderVersion(v: unknown): boolean {
  if (typeof v !== 'string') return true;
  const t = v.trim();
  return t === '' || t.toLowerCase() === 'latest' || t === '...';
}

function isPlaceholderLicense(v: unknown): boolean {
  if (isBlank(v)) return true;
  const t = (v as string).trim();
  return t === '...' || /^(opensource|unknown|noassertion|other)$/i.test(t);
}

function hasPlaceholderCardLicense(row: AppSummary): boolean {
  if (richStr(row.license) === 'OpenSource' && richStr(row.forge).toLowerCase() === 'github') {
    return false;
  }
  return isPlaceholderLicense(row.license);
}

function isTransientIcon(v: unknown): boolean {
  return typeof v === 'string' && (isResolvedLocalAssetUrl(v) || isReservedAssetOrigin(v));
}

function isFresh(timestamp: number, now: number, ttl: number): boolean {
  const elapsed = now - timestamp;
  return elapsed >= 0 && elapsed < ttl;
}

/** 剥离运行时目录标注（`source`/`status`/`is_cataloged`），避免写入共享池。 */
function stripCatalogAnnotations(summary: AppSummary): AppSummary {
  if (
    summary.source === undefined &&
    summary.status === undefined &&
    summary.is_cataloged === undefined
  ) {
    return summary;
  }
  const { source: _source, status: _status, is_cataloged: _cataloged, ...rest } = summary;
  return rest as AppSummary;
}

/* B. M1 卡片表与已确认 Other 表 */

const cardPool = new Map<string, { timestamp: number; data: AppSummary }>();
const confirmedOtherPool = new Map<string, number>();

function putConfirmedOtherEntry(key: string, timestamp: number): void {
  if (confirmedOtherPool.has(key)) confirmedOtherPool.delete(key);
  confirmedOtherPool.set(key, timestamp);
  while (confirmedOtherPool.size > CONFIRMED_OTHER_MAX_ENTRIES) {
    const oldest = confirmedOtherPool.keys().next().value as string | undefined;
    if (oldest === undefined || oldest === key) break;
    confirmedOtherPool.delete(oldest);
  }
}

/** 写入卡片表：非破坏字段合并、`data:` 图标剥空、具平台自动撤销已确认 Other。 */
function putCard(key: string, timestamp: number, incoming: AppSummary): void {
  const k = normalizeId(key);
  if (!k) return;
  if (readLoose(incoming, 'is_stale') === true) return;
  const cur = cardPool.get(k);
  if (cur && cur.timestamp > timestamp && cur.timestamp <= Date.now()) return;
  const previous = cur && isFresh(cur.timestamp, timestamp, REPO_ENRICH_CACHE_TTL_MS) ? cur.data : undefined;
  const merged = fillMissingFromPrev(previous, { ...stripCatalogAnnotations(incoming) });
  const resolved = stripCatalogAnnotations(resolveIconWithBuffer(previous, merged));
  const data = isTransientIcon(resolved.icon) ? { ...resolved, icon: '' } : resolved;
  if (cur) cardPool.delete(k);
  cardPool.set(k, { timestamp, data });
  if (hasConcretePlatforms(data.platforms)) confirmedOtherPool.delete(k);
  while (cardPool.size > REPO_ENRICH_CACHE_MAX_ENTRIES) {
    const oldest = cardPool.keys().next().value as string | undefined;
    if (oldest === undefined || oldest === k) break;
    cardPool.delete(oldest);
  }
}

/** 卡片表原始读取（不判新鲜度，供 enrich 粘性合并）。 */
export function peekRepoCardEntry(key: string): AppSummary | undefined {
  const k = normalizeId(key);
  return k ? cardPool.get(k)?.data : undefined;
}

/** repo-card IPC carries Unix seconds, never the time at which the browser received the row. */
export function isRepoCardSourceFresh(updatedAt: number | undefined, now: number): updatedAt is number {
  return typeof updatedAt === 'number' && Number.isSafeInteger(updatedAt) && updatedAt > 0
    && isFresh(updatedAt * 1000, now, REPO_ENRICH_CACHE_TTL_MS);
}

/** Icon and platform patches do not revalidate repository metadata. */
export function patchFreshRepoCard(key: string, incoming: AppSummary, now = Date.now()): void {
  const entry = cardPool.get(normalizeId(key));
  if (entry && isFresh(entry.timestamp, now, REPO_ENRICH_CACHE_TTL_MS)) {
    putCard(key, entry.timestamp, incoming);
  }
}

/** 单键写入卡片表（供批处理写透；收录卡由调用方跳过）。 */
export function putRepoCard(key: string, data: AppSummary, timestamp = Date.now()): void {
  putCard(key, timestamp, data);
}

/** 标记单键为已确认 Other（已具平台则跳过）。 */
export function markRepoConfirmedOther(key: string): void {
  const k = normalizeId(key);
  if (!k) return;
  const cur = cardPool.get(k);
  if (cur && hasConcretePlatforms(cur.data.platforms)) return;
  putConfirmedOtherEntry(k, Date.now());
}

/** 批量标记已确认 Other（空键/已具平台逐项跳过）。 */
export function markRepoConfirmedOthers(keys: readonly string[]): void {
  if (!keys) return;
  for (const raw of keys) {
    if (typeof raw === 'string') markRepoConfirmedOther(raw);
  }
}

/** 与 `markRepoConfirmedOthers` 同义（容忍空入参），时间戳取 now。 */
export function markConfirmedOthersFreshNow(keys?: readonly string[] | null): void {
  if (keys) markRepoConfirmedOthers(keys);
}

function unmarkRepoConfirmedOther(key: string): void {
  const k = normalizeId(key);
  if (k) confirmedOtherPool.delete(k);
}

/** 批量移除已确认标记。 */
export function unmarkRepoConfirmedOthers(keys: readonly string[]): void {
  if (!keys) return;
  for (const raw of keys) {
    if (typeof raw === 'string') unmarkRepoConfirmedOther(raw);
  }
}

/** 该键是否为新鲜（12h 内）已确认 Other；已到达具平台条目时同步清理标记。 */
export function isRepoConfirmedOtherFresh(key: string): boolean {
  const k = normalizeId(key);
  if (!k) return false;
  const cur = cardPool.get(k);
  if (cur && hasConcretePlatforms(cur.data.platforms)) {
    confirmedOtherPool.delete(k);
    return false;
  }
  const ts = confirmedOtherPool.get(k);
  if (ts === undefined) return false;
  if (!isFresh(ts, Date.now(), CONFIRMED_OTHER_TTL_MS)) {
    confirmedOtherPool.delete(k);
    return false;
  }
  return true;
}

/** 导出新鲜已确认 Other 键；传入 repos 时仅返回属该序列的键。 */
export function snapshotRepoConfirmedOthers(repos?: TrendRepo[]): string[] {
  const now = Date.now();
  const fresh: string[] = [];
  for (const [k, ts] of confirmedOtherPool) {
    const cur = cardPool.get(k);
    if (!isFresh(ts, now, CONFIRMED_OTHER_TTL_MS) || (cur && hasConcretePlatforms(cur.data.platforms))) {
      confirmedOtherPool.delete(k);
      continue;
    }
    fresh.push(k);
  }
  if (!repos || repos.length === 0) return fresh;
  const wanted = new Set<string>();
  for (const r of repos) {
    const ck = coordKeyOf(r);
    if (ck) wanted.add(ck);
    if (r.id) wanted.add(normalizeId(r.id));
  }
  return fresh.filter((k) => wanted.has(k));
}

/** 仅供测试/列表切换：清空已确认 Other 标记。 */
export function clearRepoConfirmedOtherCache(): void {
  confirmedOtherPool.clear();
}

/** 清空卡片表与已确认 Other 表。 */
export function clearRepoEnrichCache(): void {
  cardPool.clear();
  confirmedOtherPool.clear();
}

/** 切表顺手 sweep 过期条目（不加 timer）。 */
export function sweepExpiredRepoEnrichCache(): void {
  const now = Date.now();
  for (const [k, v] of cardPool) {
    if (!isFresh(v.timestamp, now, REPO_ENRICH_CACHE_TTL_MS)) cardPool.delete(k);
  }
  for (const [k, ts] of confirmedOtherPool) {
    if (!isFresh(ts, now, CONFIRMED_OTHER_TTL_MS)) confirmedOtherPool.delete(k);
  }
}

/** 按键驱逐卡片与已确认 Other 标记。 */
function evictRepoEnrichKeys(keys: Iterable<string>): void {
  for (const raw of keys) {
    const k = normalizeId(raw);
    if (!k) continue;
    cardPool.delete(k);
    confirmedOtherPool.delete(k);
  }
}

/** 批量回填未收录富卡（`data:` 图标先注入 iconStore 缓冲并在池内剥空；收录卡与 stale 跳过）。 */
export function putRepoEnrichMemory(
  map?: Record<string, AppSummary> | Map<string, AppSummary> | null,
  opts?: { timestamp?: number },
): void {
  if (!map) return;
  const entries = map instanceof Map ? map.entries() : Object.entries(map);
  const at =
    typeof opts?.timestamp === 'number' && Number.isFinite(opts.timestamp)
      ? opts.timestamp
      : Date.now();
  for (const [rawKey, summary] of entries) {
    if (!summary || typeof summary !== 'object') continue;
    if (readLoose(summary, 'is_stale') === true) continue;
    if (summary.is_cataloged === true) continue;
    if (isBlank(summary.id) || isBlank(summary.owner) || isBlank(summary.repo)) continue;
    if (!Array.isArray(summary.platforms)) continue;
    const key = normalizeId(rawKey);
    if (!key) continue;
    if (isTransientIcon(summary.icon)) {
      admitIconHit({ id: key, icon: summary.icon, via: 'm2' });
    }
    putCard(key, at, summary);
    const ck = coordKeyOf(summary);
    if (ck && ck !== key) putCard(ck, at, summary);
  }
}

/** 读池内新鲜（12h 内）的单仓富卡，三态均返回（卡片存在性）。 */
export function peekFreshRepoCard(key: string, now = Date.now()): AppSummary | undefined {
  const k = normalizeId(key);
  if (!k) return undefined;
  const hit = cardPool.get(k);
  if (!hit || readLoose(hit.data, 'is_stale') === true) return undefined;
  return isFresh(hit.timestamp, now, REPO_ENRICH_CACHE_TTL_MS) ? hit.data : undefined;
}

/** 趋势接口给出整秒，同秒在线结果可以更新已有卡片，较早的发布不能回写。 */
export function freshRepoCardTimestamp(key: string, now: number): number | undefined {
  const entry = cardPool.get(normalizeId(key));
  return entry && isFresh(entry.timestamp, now, REPO_ENRICH_CACHE_TTL_MS) ? entry.timestamp : undefined;
}

/** 读新鲜且平台已落定的富卡：具平台，或空平台且已确认 Other。 */
function peekFreshSettledRepoCard(key: string, now = Date.now()): AppSummary | undefined {
  const hit = peekFreshRepoCard(key, now);
  if (!hit) return undefined;
  if (hasConcretePlatforms(hit.platforms)) return hit;
  const ts = confirmedOtherPool.get(normalizeId(key));
  return ts !== undefined && isFresh(ts, now, CONFIRMED_OTHER_TTL_MS) ? hit : undefined;
}

/** 卡片元数据是否仍在 12h 新鲜期；空平台条目过期即驱逐，具平台条目保留供图标粘性合并。 */
export function takeFreshEnrichEntry(key: string, now = Date.now(), force = false): boolean {
  if (force) return false;
  const hit = cardPool.get(key);
  if (!hit) return false;
  const elapsed = now - hit.timestamp;
  if (!hasConcretePlatforms(hit.data.platforms)) {
    if (elapsed >= 0 && elapsed < REPO_ENRICH_CACHE_TTL_MS) return true;
    cardPool.delete(key);
    return false;
  }
  if (elapsed < 0) {
    cardPool.delete(key);
    return false;
  }
  return elapsed < REPO_ENRICH_CACHE_TTL_MS;
}

/** 导出未过期且已落定的富卡快照（具平台或已确认 Other，跳过 `data:` 图标）。 */
export function snapshotSettledRepoCards(repos?: TrendRepo[]): Record<string, AppSummary> {
  const now = Date.now();
  const out: Record<string, AppSummary> = {};
  const confirmed = new Set(snapshotRepoConfirmedOthers());
  const usable = (hit: { timestamp: number; data: AppSummary } | undefined): boolean =>
    !!hit &&
    readLoose(hit.data, 'is_stale') !== true &&
    isFresh(hit.timestamp, now, REPO_ENRICH_CACHE_TTL_MS) &&
    !isTransientIcon(hit.data.icon);
  if (repos && repos.length > 0) {
    for (const r of repos) {
      const ck = coordKeyOf(r);
      const idKey = r.id ? normalizeId(r.id) : '';
      const coordHit = ck ? cardPool.get(ck) : undefined;
      const hit = coordHit ?? (idKey ? cardPool.get(idKey) : undefined);
      if (!hit || !usable(hit)) continue;
      const storedKey = coordHit ? ck : idKey;
      const targetKey = ck || idKey;
      if (!hasConcretePlatforms(hit.data.platforms)) {
        if (!confirmed.has(storedKey) && (!targetKey || !confirmed.has(targetKey))) continue;
      }
      if (targetKey) out[targetKey] = hit.data;
    }
    return out;
  }
  for (const [key, hit] of cardPool.entries()) {
    if (!usable(hit)) continue;
    if (!hasConcretePlatforms(hit.data.platforms) && !confirmed.has(key)) continue;
    out[key] = hit.data;
  }
  return out;
}

/** 导出给定仓库集合中可展示的 12h 内非 stale 卡片快照（三态，跳过 `data:` 图标）。 */
export function snapshotRepoCardsForRepos(repos: readonly TrendRepo[]): Record<string, AppSummary> {
  const now = Date.now();
  const out: Record<string, AppSummary> = {};
  for (const r of repos ?? []) {
    const ck = coordKeyOf(r);
    const idKey = r.id ? normalizeId(r.id) : '';
    const targetKey = ck || idKey;
    if (!targetKey) continue;
    const hit = (ck ? cardPool.get(ck) : undefined) ?? (idKey ? cardPool.get(idKey) : undefined);
    if (!hit || readLoose(hit.data, 'is_stale') === true) continue;
    if (!isFresh(hit.timestamp, now, REPO_ENRICH_CACHE_TTL_MS)) continue;
    if (isTransientIcon(hit.data.icon)) continue;
    out[targetKey] = hit.data;
  }
  return out;
}

/* C. 字段合并与 diff */

/** 图标粘性合并：`data:` 原样透出，其余经 `resolveIconWithBuffer` 合并。 */
export function mergeIconSticky(prev: AppSummary | undefined, next: AppSummary): AppSummary {
  if (isTransientIcon(next.icon)) return next;
  return resolveIconWithBuffer(prev, next);
}

/** 用已有富卡 `prev` 回填 `merged` 中的空值与占位字段（就地修改并返回 `merged`）。 */
export function fillMissingFromPrev(prev: AppSummary | undefined, merged: AppSummary): AppSummary {
  if (!prev) return merged;
  const incomingIcon = richStr(merged.icon);
  const prevIcon = richStr(prev.icon);
  if (incomingIcon === '' || isTransientIcon(incomingIcon)) {
    merged.icon = prevIcon !== '' && !isTransientIcon(prevIcon) ? prev.icon : '';
  }
  if (richStr(merged.name) === '' || richStr(merged.name) === '加载中...') merged.name = prev.name;
  for (const f of ['description', 'description_en'] as const) {
    const bv = richStr(readLoose(merged, f));
    if (bv === '' || isPlaceholderDescription(bv)) writeLoose(merged, f, readLoose(prev, f));
  }
  if (hasPlaceholderCardLicense(merged) && !hasPlaceholderCardLicense(prev)) {
    merged.license = prev.license;
  }
  if (isPlaceholderVersion(merged.latest_version) && !isPlaceholderVersion(prev.latest_version)) {
    merged.latest_version = prev.latest_version;
    merged.released_at = prev.released_at;
  }
  const mc = richStr(merged.category);
  if (mc === '' || RICH_CATEGORY_PLACEHOLDERS.has(mc.toLowerCase())) {
    const pc = richStr(prev.category);
    if ((pc !== '' && !RICH_CATEGORY_PLACEHOLDERS.has(pc.toLowerCase())) || mc === '') {
      merged.category = prev.category;
      merged.category_name = prev.category_name;
    }
  }
  for (const f of ['category_name', 'forge', 'forge_host', 'owner', 'repo'] as const) {
    if (richStr(readLoose(merged, f)) === '') writeLoose(merged, f, readLoose(prev, f));
  }
  if (merged.stars === 0 && prev.stars > 0) merged.stars = prev.stars;
  if (merged.forks === 0 && prev.forks > 0) merged.forks = prev.forks;
  if (isBlank(merged.homepage)) merged.homepage = prev.homepage;
  if (!hasConcretePlatforms(merged.platforms) && hasConcretePlatforms(prev.platforms)) {
    merged.platforms = [...prev.platforms];
  }
  return merged;
}

/** `next` 相对 `prev` 的实质变更字段（空/占位不算变更；icon/platforms 永不在内）。 */
export function diffRichSummary(prev: AppSummary, next: AppSummary): string[] {
  const dirty: string[] = [];
  if (!prev || !next || typeof prev !== 'object' || typeof next !== 'object') return dirty;
  {
    const a = richStr(prev.name);
    const b = richStr(next.name);
    if (b !== '' && b !== '加载中...' && a !== b) dirty.push('name');
  }
  for (const f of ['description', 'description_en'] as const) {
    const a = richStr(readLoose(prev, f));
    const b = richStr(readLoose(next, f));
    if (b !== '' && !isPlaceholderDescription(b) && a !== b) dirty.push(f);
  }
  for (const f of ['stars', 'forks'] as const) {
    if (Number(readLoose(prev, f)) !== Number(readLoose(next, f))) dirty.push(f);
  }
  if (richStr(prev.license) !== richStr(next.license) && !hasPlaceholderCardLicense(next)) {
    dirty.push('license');
  }
  if (prev.latest_version !== next.latest_version && !isPlaceholderVersion(next.latest_version)) {
    dirty.push('latest_version');
  }
  {
    const a = richStr(prev.category);
    const b = richStr(next.category);
    if (b !== '' && !RICH_CATEGORY_PLACEHOLDERS.has(b.toLowerCase()) && a !== b) dirty.push('category');
  }
  for (const f of ['category_name', 'forge', 'forge_host', 'owner', 'repo'] as const) {
    const a = richStr(readLoose(prev, f));
    const b = richStr(readLoose(next, f));
    if (b !== '' && a !== b) dirty.push(f);
  }
  if (Boolean(prev.is_verified) !== Boolean(next.is_verified)) dirty.push('is_verified');
  {
    const a = richStr(prev.homepage) || null;
    const b = richStr(next.homepage) || null;
    if (b !== null && a !== b) dirty.push('homepage');
  }
  return dirty;
}

function emptyRichBaseline(): AppSummary {
  return {
    id: '',
    name: '',
    owner: '',
    repo: '',
    icon: '',
    icon_bg: '',
    description: '',
    stars: 0,
    forks: 0,
    license: '',
    latest_version: '',
    category: '',
    category_name: '',
    is_verified: false,
    forge: '',
    forge_host: '',
    homepage: null,
    platforms: [],
  };
}

/* D. 行水合与占位治愈 */

function lookupPooledCard(keys: readonly string[]): AppSummary | undefined {
  for (const k of keys) {
    const hit = k ? peekFreshRepoCard(k) : undefined;
    if (hit) return hit;
  }
  return undefined;
}

function rowKeys(
  row: { id?: unknown; owner?: unknown; repo?: unknown },
  extraKeys?: readonly string[],
): string[] {
  const out: string[] = [];
  const push = (k: string): void => {
    if (k && !out.includes(k)) out.push(k);
  };
  for (const k of extraKeys ?? []) push(typeof k === 'string' ? normalizeId(k) : '');
  push(typeof row.id === 'string' ? normalizeId(row.id) : '');
  push(coordKeyOf(row));
  return out;
}

/** 读池内新鲜（12h 内）且平台已落定的富卡。 */
export function readSharedRepoEnrich(idOrCoord: string): AppSummary | undefined {
  return peekFreshSettledRepoCard(idOrCoord);
}

/** 该仓库是否已在任一视图被确认为 Other（无可安装资产）。 */
export function isSharedRepoConfirmedOther(idOrCoord: string): boolean {
  return isRepoConfirmedOtherFresh(idOrCoord);
}

type HealableRow = {
  id?: unknown;
  owner?: unknown;
  repo?: unknown;
  description?: unknown;
  description_en?: unknown;
  homepage?: unknown;
};

/**
 * 用共享池的实质值治愈行内占位/空白的 `description`、`description_en` 与 `homepage`。
 * 无可改进时返回原引用；`extraKeys` 供详情 id 与行 id 不一致时补充查找键。
 */
export function healSummaryPlaceholders<T extends HealableRow>(
  row: T,
  opts?: { extraKeys?: readonly string[] },
): T {
  if (!row) return row;
  const needDesc = isPlaceholderText(row.description);
  const needDescEn = isPlaceholderText(row.description_en);
  const needHomepage = isBlank(row.homepage);
  if (!needDesc && !needDescEn && !needHomepage) return row;
  const patch: Partial<HealableRow> = {};
  for (const k of rowKeys(row, opts?.extraKeys)) {
    const hit = peekFreshRepoCard(k);
    if (!hit) continue;
    if (needDesc && patch.description === undefined && !isPlaceholderText(hit.description)) {
      patch.description = hit.description;
    }
    if (needDescEn && patch.description_en === undefined && !isPlaceholderText(hit.description_en)) {
      patch.description_en = hit.description_en;
    }
    if (needHomepage && patch.homepage === undefined && !isBlank(hit.homepage)) {
      patch.homepage = hit.homepage;
    }
  }
  return Object.keys(patch).length > 0 ? { ...row, ...patch } : row;
}

/** 从共享池回填首绘缺省字段（平台、简介、协议、主页、图标）；无可改进时返回原引用。 */
export function hydrateRowFromSharedEnrich(row: AppSummary): AppSummary {
  if (!row) return row;
  const hit = lookupPooledCard(rowKeys(row));
  if (!hit) return row;
  const healed = healSummaryPlaceholders(row);
  const patch: Partial<AppSummary> = {};
  if (!hasConcretePlatforms(row.platforms) && hasConcretePlatforms(hit.platforms)) {
    patch.platforms = [...hit.platforms];
    if (isPlaceholderVersion(row.latest_version) && !isPlaceholderVersion(hit.latest_version)) {
      patch.latest_version = hit.latest_version;
      patch.released_at = hit.released_at;
    }
  }
  if (isPlaceholderLicense(row.license) && !isPlaceholderLicense(hit.license)) {
    patch.license = hit.license;
  }
  if (isBlank(row.icon) && !isBlank(hit.icon)) patch.icon = hit.icon;
  if (Object.keys(patch).length === 0) return healed;
  return { ...healed, ...patch };
}

/* E. 视图写回 */

/** 写入卡片（任意平台态）；收录卡由池入口跳过。 */
export function recordSharedRepoCards(rows: readonly AppSummary[], timestamp?: number): void {
  if (!rows || rows.length === 0) return;
  const out = new Map<string, AppSummary>();
  for (const row of rows) {
    if (!row || typeof row.id !== 'string') continue;
    const key = normalizeId(row.id);
    if (key) out.set(key, row);
  }
  if (out.size > 0) putRepoEnrichMemory(out, { timestamp });
}

/** 写回具平台信息（优先取 `patched`），并撤销对应仓库的已确认 Other 标记。 */
export function recordSharedRepoPlatforms(
  rows: readonly AppSummary[],
  patched?: ReadonlyMap<string, string[]>,
): void {
  if (!rows || rows.length === 0) return;
  const out = new Map<string, AppSummary>();
  for (const row of rows) {
    if (!row || typeof row.id !== 'string') continue;
    const key = normalizeId(row.id);
    if (!key) continue;
    const fromPatch = patched?.get(key);
    if (patched) {
      if (fromPatch?.length) {
        const entry = cardPool.get(key);
        if (entry) entry.data = { ...entry.data, platforms: [...fromPatch] };
        else out.set(key, { ...row, platforms: [...fromPatch] });
        unmarkRepoConfirmedOther(key);
      }
      continue;
    }
    const platforms = hasConcretePlatforms(row.platforms) ? row.platforms : undefined;
    if (!platforms) continue;
    out.set(key, { ...row, platforms: [...platforms] });
  }
  if (out.size > 0) putRepoEnrichMemory(out);
}

/** 核心已核对当前发布，旧平台和旧 Other 均不能跨发布继承。 */
export function resetRepoRelease(key: string, version: string): void {
  const cached = cardPool.get(key);
  if (cached) cached.data = { ...cached.data, platforms: [], latest_version: version, released_at: undefined };
  unmarkRepoConfirmedOther(key);
}

/** 搜索与 Star 组卡前先同步核心确认的空发布。普通缺字段或旧页不能清除已知平台。 */
export function recordListPageSignals(page: {
  rows: readonly AppSummary[];
  private_ids?: readonly string[];
  confirmed_other_ids?: readonly string[];
  is_stale?: boolean;
}): boolean {
  const privateIds = page.private_ids ?? [];
  recordSharedPrivateRepos(privateIds);
  const confirmed = page.confirmed_other_ids;
  if (!page.is_stale && confirmed?.length) {
    const keys = new Set(confirmed.map(normalizeId));
    for (const row of page.rows) {
      const key = normalizeId(row.id);
      if (!keys.has(key) || row.is_cataloged || row.platforms?.length) continue;
      resetRepoRelease(key, row.latest_version);
    }
    recordSharedConfirmedOthers(confirmed);
  }
  return privateIds.length > 0;
}

/** 写回已确认 Other（已具平台的仓库跳过）。 */
export function recordSharedConfirmedOthers(ids: readonly string[]): void {
  if (!ids || ids.length === 0) return;
  markRepoConfirmedOthers(ids);
}

/** 本会话见到的私有仓库规范 id（登出时据此清池）。 */
const privateRepoIds = new Set<string>();

/** 记录私有仓库 id（来自后端 `private_ids` / `is_private`）。 */
export function recordSharedPrivateRepos(ids: readonly string[]): void {
  if (!ids) return;
  for (const raw of ids) {
    const k = typeof raw === 'string' ? normalizeId(raw) : '';
    if (k) privateRepoIds.add(k);
  }
}

export function snapshotSharedPrivateRepoIds(): ReadonlySet<string> {
  return new Set(privateRepoIds);
}

export function isSharedPrivateRepo(id: string): boolean {
  return privateRepoIds.has(normalizeId(id));
}

/** 登出：从共享池清除全部私有仓库富卡与其已确认 Other 标记。 */
export function clearPrivateSharedRepoCards(): void {
  if (privateRepoIds.size === 0) return;
  evictRepoEnrichKeys(privateRepoIds);
  clearPrivateIcons(privateRepoIds);
  privateRepoIds.clear();
}

/* F. 详情落定合入与治愈扇出 */

/** 详情匹配键全集（id / owner-repo 归一）。 */
export function detailHealKeysFor(id: string, owner: string, repo: string): string[] {
  const out = new Set<string>();
  if (id) out.add(normalizeId(id));
  const ck = coordKeyOf({ id, owner, repo });
  if (ck) out.add(ck);
  return [...out].filter((k) => k.length > 0);
}

/** 由详情构造卡片摘要（剥离占位简介，保留真实字段）。 */
export function appSummaryFromDetail(detail: AppDetail): AppSummary {
  const description = isPlaceholderDescription(detail.description) ? '' : detail.description;
  const descriptionEn =
    typeof detail.description_en === 'string' && isPlaceholderDescription(detail.description_en)
      ? ''
      : detail.description_en;
  return {
    id: detail.id,
    name: detail.name,
    description_en: descriptionEn,
    owner: detail.owner,
    repo: detail.repo,
    icon: detail.icon,
    icon_bg: detail.icon_bg,
    description,
    stars: detail.stars,
    forks: detail.forks,
    license: detail.license,
    latest_version: detail.latest_version,
    released_at: detail.release ? detail.release.date ?? undefined : detail.released_at,
    category: detail.category,
    category_name: detail.category_name,
    is_verified: detail.is_verified,
    forge: detail.forge,
    forge_host: detail.forge_host,
    homepage: detail.homepage,
    platforms: [...(detail.platforms ?? [])],
  };
}

/** 详情落定后向订阅方扇出的已计算补丁。 */
export interface RepoCardHeal {
  /** 归一匹配键：id / owner-repo 及调用方别名。 */
  keys: string[];
  /** 合并后的池内摘要（占位与空值已由旧值回填，`data:` 图标剥空）。 */
  summary: AppSummary;
  /** 相对池内旧值的实质变更字段（见 `diffRichSummary`）。 */
  dirtyFields: string[];
  /** 详情具平台时携带（订阅方据此补平台并撤销已确认 Other）。 */
  platforms?: string[];
  /** 详情非 stale 且平台为空：已确认 Other。 */
  confirmedOther?: boolean;
}

interface UpsertRepoCardOptions {
  /** 池内缺席时的旧值兜底（如列表快照）。 */
  prevLookup?: (key: string) => AppSummary | undefined;
  /** 额外匹配键（详情 id 与打开时 id 不一致时）。 */
  aliases?: readonly string[];
}

const healListeners = new Set<(heal: RepoCardHeal) => void>();

/** 订阅详情落定补丁；返回退订函数。 */
export function subscribeRepoCardHeals(listener: (heal: RepoCardHeal) => void): () => void {
  healListeners.add(listener);
  return () => {
    healListeners.delete(listener);
  };
}

/**
 * 将非 stale 详情合入富卡池并扇出补丁：具平台撤销已确认 Other，空平台记为已确认 Other
 * （池内已具平台时保持具平台，单调不回退）。stale 或无效详情返回 null 且不写池。
 */
export function upsertRepoCardFromDetail(
  detail: AppDetail,
  opts?: UpsertRepoCardOptions,
): RepoCardHeal | null {
  if (!detail || typeof detail !== 'object' || detail.is_stale) return null;
  if (isBlank(detail.id)) return null;
  const keys = detailHealKeysFor(detail.id, detail.owner, detail.repo);
  for (const raw of opts?.aliases ?? []) {
    const k = typeof raw === 'string' ? normalizeId(raw) : '';
    if (k && !keys.includes(k)) keys.push(k);
  }
  const at = Date.now();
  let prev: AppSummary | undefined;
  for (const k of keys) {
    prev = peekFreshRepoCard(k, at);
    if (prev) break;
  }
  if (!prev && typeof opts?.prevLookup === 'function') {
    for (const k of keys) {
      try {
        const candidate = opts.prevLookup(k);
        // 未收录行的 is_stale 只描述取回时的状态。常驻列表不能替已过期的富卡续期。
        if (!candidate || candidate.is_stale) continue;
        prev = isAppCataloged(candidate) ? candidate : peekFreshRepoCard(candidate.id, at);
      } catch {
        prev = undefined;
      }
      if (prev) break;
    }
  }
  const merged = fillMissingFromPrev(prev, appSummaryFromDetail(detail));
  if (detail.release) {
    merged.latest_version = detail.latest_version;
    merged.released_at = detail.release.date ?? undefined;
  }
  if (isTransientIcon(merged.icon)) merged.icon = '';
  for (const k of keys) putCard(k, at, merged);
  if (detail.is_private === true) recordSharedPrivateRepos(keys);
  const concrete = hasConcretePlatforms(merged.platforms);
  if (!concrete) markRepoConfirmedOthers(keys);
  const heal: RepoCardHeal = {
    keys,
    summary: merged,
    dirtyFields: diffRichSummary(prev ?? emptyRichBaseline(), merged),
    ...(concrete ? { platforms: [...merged.platforms] } : { confirmedOther: true }),
  };
  for (const fn of [...healListeners]) {
    try {
      fn(heal);
    } catch {
      // 单个订阅方失败不阻塞其余
    }
  }
  return heal;
}

/* G. 批量水合 */

interface HydrateCardsOptions {
  catalogApps?: readonly AppSummary[];
  localApps?: readonly AppSummary[];
  /** 仅水合未收录项（如趋势榜已在本地匹配目录）：跳过本地目录数组扫描。 */
  uncatalogedOnly?: boolean;
  /** 趋势私有卡仅在本次结果中展示，禁止写入共享富卡与图标缓存。 */
  privateIconsInline?: boolean;
  isCurrent?: () => boolean;
}

interface HydrateCardsResult {
  /** 按入参有序返回已水合的卡片（缺失 id 跳过）。 */
  rows: AppSummary[];
  /** 归一小写 id → 已水合卡片（会话私有图标不合并 M1）。 */
  byId: Map<string, AppSummary>;
  /** 只记录这次 IPC 自带的私有内联图，不从热卡或共享图标缓存回读。 */
  privateInlineIcons: Map<string, string>;
  /** 本批命中已确认 Other 的归一小写 id。 */
  confirmedOtherIds: string[];
  /** 卡片元数据仍在 12h 新鲜窗口内的归一小写 id（供趋势榜跳过重复 enrich）。 */
  freshCardIds: Set<string>;
}

/** AppIcon 会按 URL 或图片路径触发本地缓存；私有卡仅直显内联图，其余使用徽章。 */
export function inlinePrivateRepoIcon(summary: AppSummary): AppSummary {
  return { ...summary, icon: isResolvedLocalAssetUrl(summary.icon) ? summary.icon : '' };
}

function buildCatalogIndex(opts: HydrateCardsOptions | undefined): Map<string, AppSummary> {
  const index = new Map<string, AppSummary>();
  if (!opts || opts.uncatalogedOnly) return index;
  for (const list of [opts.catalogApps, opts.localApps]) {
    for (const app of list ?? []) {
      if (!app || typeof app.id !== 'string') continue;
      const k = normalizeId(app.id);
      if (k && !index.has(k)) index.set(k, app);
      const ck = coordKeyOf(app);
      if (ck && !index.has(ck)) index.set(ck, app);
    }
  }
  return index;
}

/** 按有序 id 批量水合卡片（目录 → M1 共享池 → `get_repo_cards_batch`），并叠加缓冲图标。 */
export async function hydrateCardsByIds(
  ids: readonly string[],
  opts?: HydrateCardsOptions,
): Promise<HydrateCardsResult> {
  const order: string[] = [];
  const seen = new Set<string>();
  for (const raw of ids ?? []) {
    const k = typeof raw === 'string' ? normalizeId(raw) : '';
    if (!k || seen.has(k)) continue;
    seen.add(k);
    order.push(k);
  }
  const byId = new Map<string, AppSummary>();
  const privateInlineIcons = new Map<string, string>();
  const confirmedOther = new Set<string>();
  const freshCardIds = new Set<string>();
  const catalogIndex = buildCatalogIndex(opts);
  const missing: string[] = [];

  for (const id of order) {
    const inlineOnly = opts?.privateIconsInline && isSharedPrivateRepo(id);
    const cataloged = catalogIndex.get(id);
    if (cataloged) {
      byId.set(id, inlineOnly ? inlinePrivateRepoIcon(cataloged) : resolveIconWithBuffer(undefined, cataloged));
      continue;
    }
    const pooled = peekFreshRepoCard(id);
    if (pooled) {
      byId.set(id, inlineOnly ? inlinePrivateRepoIcon(pooled) : resolveIconWithBuffer(undefined, pooled));
      freshCardIds.add(id);
      if (!hasConcretePlatforms(pooled.platforms) && isRepoConfirmedOtherFresh(id)) confirmedOther.add(id);
      continue;
    }
    missing.push(id);
  }

  if (missing.length > 0) {
    let cards: (HydratedRepoCard | null)[] = [];
    try {
      cards = await tauriApi.getRepoCardsBatch(missing);
    } catch {
      cards = [];
    }
    if (opts?.isCurrent?.() === false) {
      return { rows: [], byId: new Map(), privateInlineIcons, confirmedOtherIds: [], freshCardIds: new Set() };
    }
    const now = Date.now();
    missing.forEach((id, i) => {
      const card = Array.isArray(cards) ? cards[i] : null;
      let summary = card?.summary;
      if (!card || !summary || typeof summary !== 'object') return;
      if (card.is_private === true) recordSharedPrivateRepos([id]);
      const inlineOnly = opts?.privateIconsInline && isSharedPrivateRepo(id);
      // 等待批量读取时，详情或其他列表可能已经写入了更新的版本。
      const current = peekFreshRepoCard(id, now);
      if (!summary.is_cataloged && current && (cardPool.get(id)?.timestamp ?? 0) > card.updated_at * 1000) {
        byId.set(id, inlineOnly ? inlinePrivateRepoIcon(current) : resolveIconWithBuffer(undefined, current));
        freshCardIds.add(id);
        if (isRepoConfirmedOtherFresh(id)) confirmedOther.add(id);
        return;
      }
      if (!inlineOnly) {
        const icon = richStr(summary.icon);
        if (icon !== '') admitIconHit({ id, icon, via: 'm2' });
      }
      if (summary.is_cataloged !== true) {
        const updatedAt = card.updated_at;
        if (isRepoCardSourceFresh(updatedAt, now)) {
          const timestamp = updatedAt * 1000;
          if (!inlineOnly) {
            if (card.confirmed_other) resetRepoRelease(id, summary.latest_version);
            putRepoEnrichMemory(new Map([[id, summary]]), { timestamp });
          }
          if (card.confirmed_other === true && !hasConcretePlatforms(summary.platforms)) {
            if (!inlineOnly) putConfirmedOtherEntry(id, timestamp);
            confirmedOther.add(id);
          }
          freshCardIds.add(id);
        } else {
          // 旧卡可供首绘，随后到达的平台补丁不能使整卡重新获得 12h 有效期。
          summary = { ...summary, is_stale: true };
        }
      }
      if (inlineOnly) {
        const scoped = inlinePrivateRepoIcon(summary);
        byId.set(id, scoped);
        privateInlineIcons.set(id, scoped.icon);
      } else {
        byId.set(id, resolveIconWithBuffer(undefined, summary));
      }
    });
  }

  const rows: AppSummary[] = [];
  for (const id of order) {
    const row = byId.get(id);
    if (row) rows.push(row);
  }
  return { rows, byId, privateInlineIcons, confirmedOtherIds: [...confirmedOther], freshCardIds };
}
