/**
 * 纯派生选择器门面与 `useAppSelectors` Hook：
 * 不持有状态、不发起副作用；`useAppSelectors` 只用 `useMemo` 缓存派生结果。
 */
import { useMemo } from 'react';
import type {
  AppDetailViewModel,
  AppSummary,
  ViewType,
} from '../types';
import { type PlatformId } from '../lib/platformFilter';
import { normalizeId } from '../services/normalizeId';
import {
  SHOW_CUSTOM_DEFAULT,
  annotateOnlineCataloged,
  buildVerifiedCatalogIdSet,
  stampRecentVerification,
  selectCatalogBase,
  selectMergedCatalogApps,
} from './selectorsCatalog';
import {
  buildAppsById,
  mergeAppsForPlatformCounts,
  mergeUniqueById,
  selectFavoritesViewApps,
  selectPendingFilteredCount,
  selectPlatformCounts,
  selectPlatformFilteredApps,
  type PendingCountEntry,
} from './selectorsPlatform';

// 平台加载中判定与落定超时常量从 lib/platformFilter 重导出
export {
  LOADING_SETTLE_MS,
  isEnrichedRowLoading,
} from '../lib/platformFilter';

export {
  buildInstalledIdSet,
  isInstalled,
  isManaged,
  mergeAppsForPlatformCounts,
  resolveInstalledPlatformRows,
  selectBadgeState,
  selectFavoritesViewApps,
  selectManagedState,
  selectPendingFilteredCount,
  selectPlatformCounts,
  selectPlatformFilteredInstalled,
  selectPlatformFilteredUpdates,
  type InstalledPlatformRow,
  type PlatformCounts,
} from './selectorsPlatform';

export {
  annotateEnrichMirrorCataloged,
  annotateIsCataloged,
  annotateLocalSource,
  annotateOnlineCataloged,
  buildCatalogIdSet,
  hasIdAliasMatch,
  isCollectedStatus,
  isLocalLibraryStatus,
  matchesAppText,
  mergeLocalLookups,
  prepareRecentViews,
  resolveBareRowLocalBadgeVariant,
  restampLocalMarks,
  rowAliasKeys,
  selectCatalogBase,
  selectMergedCatalogApps,
} from './selectorsCatalog';

interface UseAppSelectorsParams {
  apps: AppSummary[];
  onlineApps: AppSummary[];
  isOnlineResults?: boolean;
  uncatalogedExtraApps: AppSummary[];
  selectedPlatforms: Set<PlatformId>;
  platformResolvedOtherIds: Set<string>;
  selectedApp: AppDetailViewModel | null;
  recentlyViewedApps: AppSummary[];
  currentView: ViewType;
  stagedDeepLinkInstall: string | null;
  /** 未归档本地收录条目列表与显示开关（默认开启）。 */
  customApps?: AppSummary[];
  showCustom?: boolean;
  searchQuery?: string;
  /** 未经搜索词裁剪的完整目录：全站目录基线（非搜索视图、收藏池、已装查表、侧栏默认计数）的唯一来源。 */
  fullCatalogApps?: AppSummary[];
  /** 收藏 ID 集（任意大小写），供侧栏「收藏」角标的平台过滤计数。 */
  favoriteIds?: ReadonlySet<string>;
  /** 收录页条目（含归档），供侧栏「收录」角标的平台过滤计数。 */
  pendingEntries?: readonly PendingCountEntry[];
}

export function useAppSelectors({
  apps,
  onlineApps,
  isOnlineResults = false,
  uncatalogedExtraApps,
  selectedPlatforms,
  platformResolvedOtherIds,
  selectedApp,
  recentlyViewedApps,
  currentView,
  stagedDeepLinkInstall,
  customApps = [],
  showCustom = SHOW_CUSTOM_DEFAULT,
  searchQuery,
  fullCatalogApps,
  favoriteIds,
  pendingEntries,
}: UseAppSelectorsParams) {
  const trimmedQuery = typeof searchQuery === 'string' ? searchQuery.trim() : '';

  // 全量目录链（全站权威基线）：不传 searchQuery，本地库行全部补位。
  const catalogBase = selectCatalogBase(fullCatalogApps, apps) as AppSummary[];
  const fullMergedCatalogApps = useMemo(
    () => selectMergedCatalogApps(catalogBase, customApps, showCustom),
    [catalogBase, customApps, showCustom],
  );
  // 精选/最新/分类/趋势/我的应用消费；加载中行恒可见（不看 Other 勾选），落定后再走 matchPlatformSet。
  const catalogPlatformFilteredApps = useMemo(
    () => selectPlatformFilteredApps(fullMergedCatalogApps, selectedPlatforms, platformResolvedOtherIds),
    [fullMergedCatalogApps, selectedPlatforms, platformResolvedOtherIds],
  );

  // 搜索链：顶栏搜索命中 + 按词过滤的本地库行，仅 SearchResultsView 与 home 搜索空态判断消费。
  const searchMergedApps = useMemo(
    () => selectMergedCatalogApps(apps, customApps, showCustom, searchQuery),
    [apps, customApps, showCustom, searchQuery],
  );
  const searchPlatformFilteredApps = useMemo(
    () => selectPlatformFilteredApps(searchMergedApps, selectedPlatforms, platformResolvedOtherIds),
    [searchMergedApps, selectedPlatforms, platformResolvedOtherIds],
  );

  // 搜索在线段同口径平台过滤：与本地段一致，加载中恒可见，落定后走正常过滤。
  // 在线落定处按全量合并目录显式标注 is_cataloged（含本地，蓝优先：自身已验证不叠加），
  // 已收录在线仍正确隐藏按钮，未收录 dev 猜分类正确显示。
  const annotatedOnlineApps = useMemo(
    () => annotateOnlineCataloged(onlineApps, fullMergedCatalogApps, customApps),
    [onlineApps, fullMergedCatalogApps, customApps],
  );
  const platformFilteredOnlineApps = useMemo(
    () => selectPlatformFilteredApps(annotatedOnlineApps, selectedPlatforms, platformResolvedOtherIds),
    [annotatedOnlineApps, selectedPlatforms, platformResolvedOtherIds],
  );
  const platformFilteredRecentApps = useMemo(() => {
    // 详情/浏览历史回包可能晚于目录刷新；渲染时不信任回包里的旧蓝标。
    const verifiedIds = fullCatalogApps && buildVerifiedCatalogIdSet(fullCatalogApps);
    const rows = verifiedIds
      ? recentlyViewedApps.map((row) => stampRecentVerification(row, verifiedIds))
      : recentlyViewedApps;
    return selectPlatformFilteredApps(rows, selectedPlatforms, platformResolvedOtherIds);
  }, [fullCatalogApps, recentlyViewedApps, selectedPlatforms, platformResolvedOtherIds]);

  // 收藏/关注池：全量目录 ∪ 未收录占位行（normalizeId 去重，不过平台），供收藏页平台分布与空态判定。
  const allFavoritesPoolApps = useMemo(
    () => mergeUniqueById(fullMergedCatalogApps, uncatalogedExtraApps),
    [fullMergedCatalogApps, uncatalogedExtraApps],
  );
  // 收藏页 left-join 供给：全量目录链（已平台过滤）+ 未收录占位段（同口径平台过滤后并入，小写去重）。
  const favoritesViewApps = useMemo(
    () => selectFavoritesViewApps(catalogPlatformFilteredApps, uncatalogedExtraApps, selectedPlatforms, platformResolvedOtherIds),
    [catalogPlatformFilteredApps, uncatalogedExtraApps, selectedPlatforms, platformResolvedOtherIds],
  );
  // 侧栏「收藏」角标：平台过滤后命中收藏集的去重条数（不受页内搜索词影响）。
  const platformFilteredFavoriteCount = useMemo(() => {
    if (!favoriteIds || favoriteIds.size === 0) return 0;
    const wanted = new Set<string>();
    for (const id of favoriteIds) {
      const k = normalizeId(id);
      if (k) wanted.add(k);
    }
    const hit = new Set<string>();
    for (const a of favoritesViewApps) {
      const k = normalizeId(a.id);
      if (wanted.has(k)) hit.add(k);
    }
    return hit.size;
  }, [favoriteIds, favoritesViewApps]);
  // 侧栏「收录」角标：未归档条目按平台过滤计数。
  const pendingFilteredCount = useMemo(
    () => selectPendingFilteredCount(pendingEntries ?? [], selectedPlatforms),
    [pendingEntries, selectedPlatforms],
  );

  // 全库平台分布（侧栏默认口径）：基于全量合并目录（含本地库补位行），顶栏搜索词不缩小它。
  // 已确认 other 才计入 other 桶，加载中行暂不计数，大小写归一，同应用去重后各桶 +1。
  const platformCounts = useMemo(
    () => selectPlatformCounts(fullMergedCatalogApps, platformResolvedOtherIds),
    [fullMergedCatalogApps, platformResolvedOtherIds],
  );

  // home 搜索态：本地搜索命中（有在线结果时 ∪ 在线结果，按行别名去重）的分布；非 home 搜索态为 null。
  const isHomeSearch = currentView === 'home' && trimmedQuery.length > 0;
  const hasActiveOnlineSearch = isHomeSearch && isOnlineResults && annotatedOnlineApps.length > 0;
  const searchPlatformCounts = useMemo(() => {
    if (!isHomeSearch) return null;
    return selectPlatformCounts(
      hasActiveOnlineSearch
        ? mergeAppsForPlatformCounts(searchMergedApps, annotatedOnlineApps)
        : searchMergedApps,
      platformResolvedOtherIds,
    );
  }, [isHomeSearch, hasActiveOnlineSearch, searchMergedApps, annotatedOnlineApps, platformResolvedOtherIds]);

  // 目录 id（小写）→ AppSummary 索引，供已安装/更新列表 O(1) 查表，避免每行 apps.find 全扫
  const appsById = useMemo(() => buildAppsById(fullMergedCatalogApps), [fullMergedCatalogApps]);
  const visibleAppsById = useMemo(
    () => catalogPlatformFilteredApps === fullMergedCatalogApps ? appsById : buildAppsById(catalogPlatformFilteredApps),
    [catalogPlatformFilteredApps, fullMergedCatalogApps, appsById],
  );

  // 深链安装确认弹窗：呈现应用名称、仓库/来源以及 SHA-256（优先使用已加载详情，兜底使用列表快照）。
  const stagedDeepLinkDetail =
    stagedDeepLinkInstall !== null &&
    selectedApp !== null &&
    normalizeId(selectedApp.id) === normalizeId(stagedDeepLinkInstall) &&
    !selectedApp.isLoading
      ? selectedApp
      : null;
  const stagedDeepLinkSummary =
    stagedDeepLinkDetail ??
    (stagedDeepLinkInstall !== null
      ? appsById.get(normalizeId(stagedDeepLinkInstall)) ??
        recentlyViewedApps.find((a) => normalizeId(a.id) === normalizeId(stagedDeepLinkInstall)) ??
        null
      : null);
  const stagedDeepLinkSha256 = stagedDeepLinkDetail?.releases.find((r) => r.sha256)?.sha256;

  const hasRawSearchResults =
    searchMergedApps.length > 0 || (isOnlineResults && annotatedOnlineApps.length > 0);

  return {
    fullMergedCatalogApps,
    catalogPlatformFilteredApps,
    searchPlatformFilteredApps,
    platformFilteredOnlineApps,
    hasRawSearchResults,
    platformFilteredRecentApps,
    allFavoritesPoolApps,
    favoritesViewApps,
    platformFilteredFavoriteCount,
    pendingFilteredCount,
    platformCounts,
    searchPlatformCounts,
    appsById,
    visibleAppsById,
    showCustom,
    stagedDeepLinkDetail,
    stagedDeepLinkSummary,
    stagedDeepLinkSha256,
  };
}
