import { listen } from '@tauri-apps/api/event';
import { zlogWarn } from '../../lib/z-log';
import type { IconReadyPayload } from '../iconStore';
import type { DraftEntryWire, DraftItemWire } from '../custom';
import type {
  AffinityProfileSummary,
  AppDetail,
  AppMatchResult,
  AppSummary,
  FeaturedPage,
  FeedbackScope,
  HydratedRepoCard,
  ImportAppRequest,
  UnavailableLink,
  ProfileState,
  SearchListCacheEntry,
  SimilarAppsResponse,
  SyncCatalogResult,
  TrendBoardId,
  TrendBoardResponse,
} from '../../types';
import {
  CMD,
  type AppIconCycleResult,
  type FeedPageRaw,
  type FeedPageResult,
  type PlatformsLiteResult,
  type ReadmeVariant,
  type ReadmeVariantsResult,
} from '../api';
import { isTauri, tauriInvoke } from './client';

export async function searchApps(query: string, limit?: number, offset?: number): Promise<AppSummary[]> {
  const args: Record<string, unknown> = { query };
  if (limit !== undefined && limit !== null) args.limit = limit;
  if (offset !== undefined && offset !== null) args.offset = offset;
  return tauriInvoke<AppSummary[]>(CMD.search, args);
}

export async function getAffinityProfileSummary(): Promise<AffinityProfileSummary> {
  const raw = await tauriInvoke<AffinityProfileSummary | null>(CMD.getAffinityProfileSummary);
  return {
    enabled: raw?.enabled !== false,
    local_enabled: typeof raw?.local_enabled === 'boolean' ? raw.local_enabled : undefined,
    github_enabled: typeof raw?.github_enabled === 'boolean' ? raw.github_enabled : undefined,
    starred_repo_count: Number(raw?.starred_repo_count) || 0,
    forked_repo_count: Number(raw?.forked_repo_count) || 0,
    owned_repo_count: Number(raw?.owned_repo_count) || 0,
    favorites_count: Number(raw?.favorites_count) || 0,
    watched_count: Number(raw?.watched_count) || 0,
    top_categories: Array.isArray(raw?.top_categories) ? raw.top_categories : [],
    top_languages: Array.isArray(raw?.top_languages) ? raw.top_languages : [],
    last_synced_at: typeof raw?.last_synced_at === 'number' ? raw.last_synced_at : null,
    installed_count: optionalCount(raw?.installed_count),
    viewed_count: optionalCount(raw?.viewed_count),
    search_query_count: optionalCount(raw?.search_query_count),
    interest_seeds: Array.isArray(raw?.interest_seeds) ? raw.interest_seeds : undefined,
    feedback_count: optionalCount(raw?.feedback_count),
    signal_count: optionalCount(raw?.signal_count),
  };
}

/** 旧后端缺字段时保持 `undefined`，供看板隐藏对应行。 */
function optionalCount(v: unknown): number | undefined {
  return typeof v === 'number' && Number.isFinite(v) ? v : undefined;
}

const PROFILE_STATES: readonly ProfileState[] = ['off', 'cold', 'warm', 'rich'];

/**
 * 精选页整页货架。`allowedIds` 为 App 层平台筛选后的可见应用 id（缺省 = 不限制）。
 */
export async function getFeaturedPage(visitSeed: number, allowedIds?: readonly string[]): Promise<FeaturedPage> {
  const args: Record<string, unknown> = { visitSeed };
  if (allowedIds) args.allowedIds = [...allowedIds];
  const raw = await tauriInvoke<Partial<FeaturedPage> | null>(CMD.getFeaturedPage, args);
  const state = PROFILE_STATES.includes(raw?.profile_state as ProfileState)
    ? (raw?.profile_state as ProfileState)
    : 'off';
  return {
    profile_state: state,
    hero: Array.isArray(raw?.hero) ? raw.hero : [],
    shelves: Array.isArray(raw?.shelves) ? raw.shelves : [],
  };
}

export async function saveInterestSeeds(categories: readonly string[]): Promise<void> {
  await tauriInvoke<void>(CMD.saveInterestSeeds, { categories: [...categories] });
}

/** `scope === 'category'` 时可带上发起操作的卡片 `appId`，后端连带屏蔽该卡片。 */
export async function dismissFeatured(target: string, scope: FeedbackScope, appId?: string): Promise<void> {
  await tauriInvoke<void>(CMD.dismissFeatured, appId ? { target, scope, appId } : { target, scope });
}

export async function clearFeedFeedback(): Promise<number> {
  return Number(await tauriInvoke<number>(CMD.clearFeedFeedback)) || 0;
}

export async function syncAffinitySignals(): Promise<number> {
  return tauriInvoke<number>(CMD.syncAffinitySignals);
}

/** 在线搜索一页：`sid` 为后端回声；`is_stale` 为联网失败回退的旧载荷，不应作为新鲜结果缓存。 */
export interface OnlineSearchPage {
  auth_generation?: number;
  rows: AppSummary[];
  has_more?: boolean;
  sid: string;
  is_stale?: boolean;
  /** 本页 `repo_card_cache` 已确认无可安装资产的未收录行规范 id。 */
  confirmed_other_ids?: string[];
  /** 本页私有仓库的规范 id。 */
  private_ids?: string[];
}

function stringIds(raw: unknown): string[] | undefined {
  if (!Array.isArray(raw)) return undefined;
  const ids = raw.filter((v): v is string => typeof v === 'string' && v.trim() !== '');
  return ids.length > 0 ? ids : undefined;
}

export async function searchAppsOnline(
  query: string,
  searchId?: string,
  page?: number,
  perPage?: number,
  // 默认允许联网。强刷跳过单仓本地快径和匿名关键词请求的 ETag。
  forceRefresh = false,
): Promise<OnlineSearchPage> {
  try {
    const args: Record<string, unknown> = { query, searchId, forceRefresh };
    if (page !== undefined && page !== null) args.page = page;
    if (perPage !== undefined && perPage !== null) args.perPage = perPage;
    const res = await tauriInvoke<AppSummary[] | OnlineSearchPage>(CMD.searchOnline, args);
    if (Array.isArray(res)) return { rows: res, sid: '' };
    const confirmedOtherIds = stringIds(res.confirmed_other_ids);
    const privateIds = stringIds(res.private_ids);
    return {
      rows: Array.isArray(res.rows) ? res.rows : [],
      sid: typeof res.sid === 'string' ? res.sid : '',
      ...(typeof res.auth_generation === 'number' ? { auth_generation: res.auth_generation } : {}),
      ...(typeof res.has_more === 'boolean' ? { has_more: res.has_more } : {}),
      ...(res.is_stale === true ? { is_stale: true } : {}),
      ...(confirmedOtherIds ? { confirmed_other_ids: confirmedOtherIds } : {}),
      ...(privateIds ? { private_ids: privateIds } : {}),
    };
  } catch (err) {
    zlogWarn(
      `search_apps_online is not available or failed: ${
        err instanceof Error ? err.stack ?? err.message : String(err)
      }`,
    );
    return { rows: [], sid: '' };
  }
}

export type TrendEnrichedCard = AppSummary & { updated_at?: number; confirmed_other?: boolean; assets_incomplete?: boolean };

export async function enrichTrendRepos(
  repos: { owner: string; repo: string }[],
  // 普通补全先读本地，缺失时联网。强刷跳过本地快径和匿名仓库 ETag。
  forceRefresh = false,
  board?: string,
): Promise<(TrendEnrichedCard | null)[]> {
  const fallback = repos.map(() => null);
  try {
    const args: Record<string, unknown> = {
      repos,
      forceRefresh,
    };
    const trimmedBoard = typeof board === 'string' ? board.trim() : '';
    if (trimmedBoard) args.board = trimmedBoard;
    const res = await tauriInvoke<(TrendEnrichedCard | null)[]>(CMD.enrichTrendRepos, args);
    if (!Array.isArray(res)) return fallback;
    return repos.map((_, i) => res[i] ?? null);
  } catch (err) {
    zlogWarn(
      `enrich_trend_repos is not available or failed: ${
        err instanceof Error ? err.stack ?? err.message : String(err)
      }`,
    );
    return fallback;
  }
}

/** 订阅 `yezi://icon-ready` 图标就绪事件（非 Tauri 环境返回空取消函数）。 */
type SearchIconUpgradePayload = IconReadyPayload;

export async function onIconReady(
  callback: (payload: SearchIconUpgradePayload) => void,
): Promise<() => void> {
  if (!isTauri) return () => {};
  return listen<IconReadyPayload>('yezi://icon-ready', (e) => {
    callback(e.payload);
  });
}

/** 后端 `setup` 后台同步远端清单并落库完成后广播；前端收到后重拉本地目录与转正态。 */
export async function onCatalogSynced(callback: (startupToken?: number) => void): Promise<() => void> {
  if (!isTauri) return () => {};
  return listen<number | null>('yezi://catalog-synced', ({ payload }) => {
    callback(typeof payload === 'number' ? payload : undefined);
  });
}

/** 消费后端启动后台清单同步完成标记，兜底「首读后、监听注册前」期间已落库并广播的同步。 */
export async function consumeStartupCatalogSynced(): Promise<boolean> {
  if (!isTauri) return false;
  return tauriInvoke<boolean>(CMD.consumeStartupCatalogSynced);
}

export async function getAppDetails(id: string, forceRefresh = false): Promise<AppDetail> {
  return tauriInvoke<AppDetail>(CMD.getAppDetails, { id, forceRefresh });
}

interface GetSimilarAppsParams {
  appId: string;
  name?: string;
  owner?: string;
  category?: string;
  description?: string;
  descriptionEn?: string;
  limit?: number;
}

/** 零网络获取同赛道/相似开源项目推荐（支持已收录与未收录外部仓库）。 */
export async function getSimilarApps(params: GetSimilarAppsParams): Promise<SimilarAppsResponse> {
  const args: Record<string, unknown> = { appId: params.appId };
  if (params.name !== undefined && params.name.trim() !== '') args.name = params.name;
  if (params.owner !== undefined && params.owner.trim() !== '') args.owner = params.owner;
  if (params.category !== undefined && params.category.trim() !== '') args.category = params.category;
  if (params.description !== undefined && params.description.trim() !== '') {
    args.description = params.description;
  }
  if (params.descriptionEn !== undefined && params.descriptionEn.trim() !== '') {
    args.descriptionEn = params.descriptionEn;
  }
  if (params.limit !== undefined && params.limit !== null) args.limit = params.limit;
  const raw = await tauriInvoke<Partial<SimilarAppsResponse> | null>(CMD.getSimilarApps, args);
  return {
    target_id: typeof raw?.target_id === 'string' ? raw.target_id : params.appId,
    target_alternatives: Array.isArray(raw?.target_alternatives) ? raw.target_alternatives : [],
    items: Array.isArray(raw?.items) ? raw.items : [],
  };
}

export interface BuiltCollectionDeepLink {
  url: string;
  length: number;
  exceeds_max_len: boolean;
  app_ids: string[];
}

export async function buildCollectionDeepLink(input: {
  title: string;
  note: string;
  appIds: readonly string[];
}): Promise<BuiltCollectionDeepLink> {
  return tauriInvoke<BuiltCollectionDeepLink>(CMD.buildCollectionDeepLink, {
    title: input.title,
    note: input.note,
    appIds: [...input.appIds],
  });
}

/** 批量本地水合合集应用概要（零网络，按输入顺序返回，非法或未知坐标由后端或兜底处理）。 */
export async function resolveCollectionApps(appIds: readonly string[]): Promise<AppSummary[]> {
  if (!Array.isArray(appIds) || appIds.length === 0) return [];
  const raw = await tauriInvoke<AppSummary[]>(CMD.resolveCollectionApps, {
    appIds: [...appIds],
  });
  return Array.isArray(raw) ? raw : [];
}

// 收藏/关注未收录行富卡回填（DB-only，零网络零写盘）：与入参一一对齐的
// `(AppSummary | null)[]`，无缓存行即 `None -> null`。调用方以 Array.isArray 防御后端缺席。
export async function getCachedAppDetailsBatch(ids: string[]): Promise<(AppSummary | null)[]> {
  return tauriInvoke<(AppSummary | null)[]>(CMD.getCachedAppDetailsBatch, { ids });
}

// 趋势榜重挂图标自愈（DB-only，零网络零写盘）：与入参一一对齐的 `(string | null)[]`，
// 无确认图标即 `None -> null`（cycle 表 + 本地文件，M2 dataURI 或 L1..L3 远端；L4 即 null）。
// 空入参直接回空，不进 IPC；调用方以 Array.isArray 防御后端缺席。
export async function getConfirmedIconsBatch(ids: string[]): Promise<(string | null)[]> {
  if (!Array.isArray(ids) || ids.length === 0) return [];
  return tauriInvoke<(string | null)[]>(CMD.getConfirmedIconsBatch, { ids });
}

// 按 id 批量水合单仓富卡（DB-only，零网络）：与入参一一对齐，无本地数据即 null。
// 空入参直接回空，不进 IPC；后端缺席或形态不符时整批按未命中计。
export async function getRepoCardsBatch(ids: string[]): Promise<(HydratedRepoCard | null)[]> {
  if (!Array.isArray(ids) || ids.length === 0) return [];
  if (!isTauri) return ids.map(() => null);
  try {
    const res = await tauriInvoke<(HydratedRepoCard | null)[]>(CMD.getRepoCardsBatch, { ids });
    if (!Array.isArray(res)) return ids.map(() => null);
    return ids.map((_, i) => {
      const card = res[i];
      return card && typeof card === 'object' && card.summary ? card : null;
    });
  } catch (err) {
    zlogWarn(
      `get_repo_cards_batch is not available or failed: ${
        err instanceof Error ? err.stack ?? err.message : String(err)
      }`,
    );
    return ids.map(() => null);
  }
}

// 在线搜索列表快照读：后端缺席或形态不符时按未命中计。
export async function getSearchListCache(cacheKey: string): Promise<SearchListCacheEntry | null> {
  const row = await tauriInvoke<SearchListCacheEntry | null>(CMD.getSearchListCache, { cacheKey });
  if (!row || typeof row.payload_json !== 'string' || typeof row.cached_at !== 'number') return null;
  return row;
}

// 在线搜索列表快照写：`hasPrivate` 为真时随登出清除。
export async function saveSearchListCache(
  cacheKey: string,
  normQuery: string,
  payloadJson: string,
  hasPrivate = false,
  authGeneration?: number,
): Promise<void> {
  await tauriInvoke(CMD.saveSearchListCache, { cacheKey, normQuery, payloadJson, hasPrivate, authGeneration });
}

export function getPlatformsLiteBatch(ids: string[], forceRefresh = false) {
  return tauriInvoke<import('../api').PlatformLiteBatchItem[]>(CMD.getPlatformsLiteBatch, { ids, forceRefresh });
}

export async function getPlatformsLite(
  id: string,
  // 默认优先读取有效缓存，手动重试直接联网校验，REST 仍可带 ETag。
  forceRefresh = false,
): Promise<PlatformsLiteResult> {
  try {
    const res = await tauriInvoke<PlatformsLiteResult>(CMD.getPlatformsLite, { id, forceRefresh });
    if (!res || !Array.isArray((res as PlatformsLiteResult).platforms)) {
      zlogWarn(`get_platforms_lite returned invalid shape for id=${id}, treating as stale loading`);
      return { id, platforms: [], is_stale: true };
    }
    return res;
  } catch (err) {
    zlogWarn(
      `get_platforms_lite is not available or failed: ${
        err instanceof Error ? err.stack ?? err.message : String(err)
      }`,
    );
    return { id, platforms: [], is_stale: true };
  }
}

export interface PreparedReadme {
  markdown: string;
  headings: Array<{ id: string; title: string; level: number; offset: number }>;
}

export function prepareReadme(markdown: string, owner: string, repo: string, forgeHost: string, dark: boolean) {
  return tauriInvoke<PreparedReadme>(CMD.prepareReadme, { markdown, owner, repo, forgeHost, dark });
}

export async function getReadmeVariants(
  appId: string,
  forceRefresh = false,
): Promise<ReadmeVariantsResult> {
  try {
    const raw = await tauriInvoke<ReadmeVariantsResult | ReadmeVariant[] | null>(
      CMD.getReadmeVariants,
      { appId, forceRefresh },
    );
    if (!raw) return { variants: [] };
    if (Array.isArray(raw)) return { variants: raw };
    if (Array.isArray((raw as ReadmeVariantsResult).variants)) {
      return { variants: (raw as ReadmeVariantsResult).variants };
    }
    return { variants: [] };
  } catch {
    return { variants: [] };
  }
}

// 图片磁盘缓存查询：返回可直接渲染的 `data:` URI 或原 https，失败时回退原链。
export async function fetchOrCacheAssetUrl(url: string, appId: string): Promise<string> {
  try {
    const res = await tauriInvoke<string>(CMD.fetchOrCacheAssetUrl, { appId, url });
    if (typeof res === 'string' && res) return res;
    return url;
  } catch {
    return url;
  }
}

/**
 * 类别页默认页大小：与在线搜索 `ONLINE_SEARCH_PER_PAGE` 对齐（20/页）。
 */
export const CATEGORY_APPS_PER_PAGE = 20;

/**
 * 分类页/最新入库页回包归一：`{ items, total, has_more }`，后端带 `matched_ids` 时透出。
 */
function toFilteredFeedResult(raw: FeedPageRaw): FeedPageResult {
  const items = Array.isArray(raw?.items) ? (raw as { items: AppSummary[] }).items : [];
  const total = typeof raw?.total === 'number' && Number.isFinite(raw.total) ? raw.total : items.length;
  const result: FeedPageResult = { items, total, has_more: raw?.has_more === true };
  const matched = raw?.matched_ids;
  if (Array.isArray(matched) && matched.every((id) => typeof id === 'string')) {
    result.matched_ids = matched;
  }
  return result;
}

/** 类别页分页；提供 `allowedIds`（含空数组）时由后端按平台过滤后再分页。 */
export async function getCategoryApps(
  category: string,
  page?: number,
  perPage?: number,
  allowedIds?: readonly string[],
): Promise<FeedPageResult> {
  const args: Record<string, unknown> = { category };
  if (page !== undefined && page !== null) args.page = page;
  if (perPage !== undefined && perPage !== null) args.perPage = perPage;
  if (allowedIds !== undefined) args.allowedIds = [...allowedIds];
  // 请求 key camel，经 command rename 桥接；回包字段 snake，serde 不动。
  const raw = await tauriInvoke<FeedPageRaw>(CMD.getCategoryApps, args);
  return toFilteredFeedResult(raw);
}

/** 最新入库应用分页默认页大小：与发现页/类别页对齐（20/页）。 */
export const LATEST_APPS_PER_PAGE = 20;

export interface LatestAppsWindow {
  rankedIds?: readonly string[];
  minDays?: number;
  maxDays?: number;
  sinceDays?: number;
  /** 按最新 Release 发布日期取近期更新的应用；为 `true` 时忽略收录日期窗口。 */
  recentReleases?: boolean;
}

/** 最新入库分页；`allowedIds` 语义同 `getCategoryApps`，`matched_ids` 为过滤前该时间窗全部 ID。 */
export async function getLatestCatalogApps(
  windowOrSince?: number | LatestAppsWindow,
  page?: number,
  perPage?: number,
  allowedIds?: readonly string[],
): Promise<FeedPageResult> {
  const args: Record<string, unknown> = {};
  if (typeof windowOrSince === 'number') {
    args.sinceDays = windowOrSince;
    args.maxDays = windowOrSince;
  } else if (windowOrSince && typeof windowOrSince === 'object') {
    if (windowOrSince.minDays !== undefined && windowOrSince.minDays !== null) {
      args.minDays = windowOrSince.minDays;
    }
    if (windowOrSince.maxDays !== undefined && windowOrSince.maxDays !== null) {
      args.maxDays = windowOrSince.maxDays;
    }
    if (windowOrSince.sinceDays !== undefined && windowOrSince.sinceDays !== null) {
      args.sinceDays = windowOrSince.sinceDays;
    }
    if (windowOrSince.rankedIds) args.rankedIds = [...windowOrSince.rankedIds];
    if (windowOrSince.recentReleases) args.recentReleases = true;
  }
  if (page !== undefined && page !== null) args.page = page;
  if (perPage !== undefined && perPage !== null) args.perPage = perPage;
  if (allowedIds !== undefined) args.allowedIds = [...allowedIds];
  const raw = await tauriInvoke<FeedPageRaw>(CMD.getLatestCatalogApps, args);
  return toFilteredFeedResult(raw);
}

export async function scanAndMatchLocalApps(): Promise<AppMatchResult[]> {
  return tauriInvoke<AppMatchResult[]>(CMD.scanAndMatchLocalApps);
}

export async function listUnavailableLinks(): Promise<UnavailableLink[]> {
  return tauriInvoke<UnavailableLink[]>(CMD.listUnavailableLinks);
}

export async function forgetUnavailableLink(appId: string, installationId: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.forgetUnavailableLink, { appId, installationId });
}

export async function importMatchedApps(apps: ImportAppRequest[]): Promise<number> {
  return tauriInvoke<number>(CMD.importMatchedApps, { apps });
}

export async function recordSearchQuery(query: string): Promise<void> {
  return tauriInvoke<void>(CMD.recordSearchQuery, { query });
}

export async function getSearchHistory(): Promise<string[]> {
  return tauriInvoke<string[]>(CMD.getSearchHistory);
}

export async function clearSearchHistory(): Promise<void> {
  return tauriInvoke<void>(CMD.clearSearchHistory);
}

export async function removeSearchQuery(query: string): Promise<void> {
  return tauriInvoke<void>(CMD.removeSearchQuery, { query });
}

export async function recordAppView(appId: string): Promise<void> {
  return tauriInvoke<void>(CMD.recordAppView, { appId });
}

export async function getRecentlyViewedApps(): Promise<AppSummary[]> {
  return tauriInvoke<AppSummary[]>(CMD.getRecentlyViewedApps);
}

export async function syncCatalog(force?: boolean): Promise<SyncCatalogResult> {
  return tauriInvoke<SyncCatalogResult>(CMD.syncCatalog, { force });
}

export async function getOrFetchIcon(appId: string | undefined, remoteUrl: string): Promise<string> {
  return tauriInvoke<string>(CMD.getOrFetchIcon, { appId: appId ?? null, remoteUrl });
}

// 请求轮换到下一档：用户手动切换图标档位（L1→L2→…→L5→L1），选中态落盘。
export async function cycleAppIcon(appId: string): Promise<AppIconCycleResult> {
  return tauriInvoke<AppIconCycleResult>(CMD.cycleAppIcon, { appId });
}

// 恢复+探测+落盘：读库命中即返，无则后端补探回填后返回当前轮换态。
export async function restoreOrFetchIconCycle(appId: string): Promise<AppIconCycleResult | null> {
  try {
    return await tauriInvoke<AppIconCycleResult | null>(CMD.restoreOrFetchIconCycle, {
      appId,
    });
  } catch {
    return null;
  }
}

// 自维护草稿 overlay IPC 封装
type CustomCatalogItem = DraftItemWire;
type CustomAppEntry = DraftEntryWire;

/** 草稿列表（默认仅未归档；includeArchived=true 含转正归档行）。 */
export async function listCustomApps(includeArchived = false): Promise<CustomAppEntry[]> {
  return tauriInvoke<CustomAppEntry[]>(CMD.listCustomApps, {
    includeArchived,
  });
}

/** 由核心服务补全摘要并保存草稿。 */
export async function moveInToDraft(app: AppSummary): Promise<CustomAppEntry> {
  return tauriInvoke<CustomAppEntry>(CMD.moveInToDraft, { app });
}

/** 按仓库地址新建草稿的结果；取不到仓库信息时命令直接报错。 */
export type RepoDraft =
  | { status: 'created'; entry: CustomAppEntry }
  | { status: 'invalid_repo' }
  | { status: 'draft_exists' | 'cataloged'; id: string };

/** 由核心服务识别 GitHub 仓库地址，取得资料并保存草稿。 */
export async function draftFromRepo(repo: string): Promise<RepoDraft> {
  return tauriInvoke<RepoDraft>(CMD.draftFromRepo, { repo });
}

/** 表单新建或按版本编辑。无意图的调用仅用于完整恢复。 */
export async function saveCustomApp(
  item: CustomCatalogItem,
  intent?: 'create' | { edit: string },
): Promise<CustomAppEntry> {
  return tauriInvoke<CustomAppEntry>(CMD.saveCustomApp, intent ? { item, intent } : { item });
}

/** 只删除用户确认时看到的未归档版本。 */
export async function deleteCustomApp(id: string, versionToken: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.deleteCustomApp, { id, versionToken });
}

/** 标记已提交：status=submitted + 落 pr_url；已转正归档行拒绝。 */
export async function markCustomSubmitted(id: string, prUrl: string): Promise<CustomAppEntry> {
  return tauriInvoke<CustomAppEntry>(CMD.markCustomSubmitted, { id, prUrl });
}

/** 本地收录（校验后转为 `collected`）。 */
export async function collectLocalApp(id: string): Promise<CustomAppEntry> {
  return tauriInvoke<CustomAppEntry>(CMD.collectLocalApp, { id });
}

/** 本地收录退回草稿（清空 `pr_url` 并重置为 `draft`）。 */
export async function revertCollectedApp(id: string): Promise<CustomAppEntry> {
  return tauriInvoke<CustomAppEntry>(CMD.revertCollectedApp, { id });
}

/** 撤回已提交状态（`submitted` → `collected` 并清空 `pr_url`；GitHub Issue 需用户自行关闭）。 */
export async function withdrawSubmitted(id: string): Promise<CustomAppEntry> {
  return tauriInvoke<CustomAppEntry>(CMD.withdrawSubmitted, { id });
}

/** 收录申请预填链接：由草稿 payload 生成清单仓库 Issue 预填 URL。 */
export async function getCustomAppPrUrl(id: string): Promise<string> {
  return tauriInvoke<string>(CMD.getCustomAppPrUrl, { id });
}

/** 获取后端序列化的单条提交 JSON 载荷文本（供超长链接时直接复制）。 */
export async function getCustomAppPrPayload(id: string): Promise<string> {
  return tauriInvoke<string>(CMD.getCustomAppPrPayload, { id });
}

/** 许可证白名单只读查询（源头为后端配置；失败时由调用方提示重试，不回退硬编码名单）。 */
export interface LicenseAllowlistResult {
  enabled: boolean;
  allowed: string[];
}

export type DraftValidationField =
  | 'id' | 'name' | 'owner' | 'repo' | 'release_repo' | 'description' | 'category' | 'homepage' | 'license';

export interface DraftValidationIssue {
  field: DraftValidationField;
  code: string;
}

export function validateCustomDraft(item: DraftItemWire, strict: boolean) {
  return tauriInvoke<DraftValidationIssue[]>(CMD.validateCustomDraft, { item, strict });
}

export async function getLicenseAllowlist(): Promise<LicenseAllowlistResult> {
  const raw = await tauriInvoke<{ enabled?: unknown; allowed?: unknown }>(
    CMD.getLicenseAllowlist,
  );
  if (!raw || typeof raw !== 'object' || !Array.isArray(raw.allowed)) {
    throw new Error('invalid license allowlist response');
  }
  return {
    enabled: raw.enabled !== false,
    allowed: raw.allowed.filter((s): s is string => typeof s === 'string'),
  };
}

export async function getTrendBoard(
  board: TrendBoardId,
  opts?: { language?: string; category?: string; forceRefresh?: boolean },
): Promise<TrendBoardResponse> {
  const args: Record<string, unknown> = { board };
  if (opts?.language !== undefined) args.language = opts.language;
  if (opts?.category !== undefined) args.category = opts.category;
  if (opts?.forceRefresh !== undefined) args.forceRefresh = opts.forceRefresh;
  return tauriInvoke<TrendBoardResponse>(CMD.getTrendBoard, args);
}
