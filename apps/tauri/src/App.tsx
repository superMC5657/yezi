import { hasTauriBridge } from './services/tauriRuntime';
import { useHostQuotas } from './app/hooks/useHostQuotas';
import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { usePendingRoute } from './app/hooks/usePendingRoute';
import { TitleBar } from './components/TitleBar';
// ResizeHandles is only loaded in Tauri desktop environment; in test/web environments
// it is skipped to avoid evaluating Tauri internals or failing on mock contracts.
const isTauriEnv = hasTauriBridge();
const ResizeHandles = isTauriEnv
  ? React.lazy(() => import('./components/ResizeHandles').then((m) => ({ default: m.ResizeHandles })))
  : () => null;
import { Sidebar } from './components/Sidebar';
import { ToastContainer } from './components/Toast';
import { FeaturedView } from './views/FeaturedView';
import { EmptyState } from './components/EmptyState';
import { FilterEmptyState } from './views/ViewShell';
import { Search } from 'lucide-react';
import { AppDetailViewModel, CollectionModalData, OAuthUser, ViewType, createNavigate, isSelfManaged } from './types';
import { maskRecentViews } from './services/recentViewsMask';
import type { StartupSnapshot } from './services/api/settings';
import { tauriApi } from './services/api';
import { isPlatformLoading } from './lib/platformFilter';
import { normalizeId } from './services/normalizeId';

import { ReviewContext, reviewToken } from './app/hooks/useReviewQueue';
import { UninstallReviewDialog } from './app/UninstallReviewDialog';
import { InstallConfirmDialog } from './app/InstallConfirmDialog';
import { useCatalogLists } from './app/hooks/useCatalogLists';
import { usePlatformFilter, useSidebarPlatformCounts } from './app/hooks/usePlatformFilter';
import { useSearchState } from './app/hooks/useSearchState';
import { useMyAppsState } from './app/hooks/useMyAppsState';
import { useDeepLink } from './app/hooks/useDeepLink';
import { useCustomApps } from './app/hooks/useCustomApps';
import { useMoveInToDraft } from './app/hooks/useMoveInToDraft';
import { useDetailCacheSync } from './app/hooks/useDetailCacheSync';
import { useUncatalogedJoin } from './app/favoritesUncataloged';
import { useAppSubscriptions } from './app/hooks/useAppSubscriptions';
import { useAppSelectors, selectMergedCatalogApps } from './app/selectors';
import { hasIdAliasMatch, isInstalled as selectIsInstalled, isManaged as selectIsManaged } from './app/selectors';
import { usePluginUpdates } from './app/hooks/usePluginUpdates';
import { useWatchState } from './app/hooks/useWatchState';
import { useViewScrollMemory } from './app/hooks/useViewScrollMemory';
import { CardTaskProvider } from './app/CardTaskStatus';
import { AppContextProvider, type AppActions, type LibraryState } from './app/AppContext';
import { useToasts } from './useToasts';
import { useAppSettings } from './useAppSettings';
import { useTranslation } from 'react-i18next';
import { lazyNamed } from './lib/lazyNamed';
import { scrollBehavior } from './lib/motion';
import './i18n';

// 非首屏页面与弹窗按需分块：设置、收录页与各类弹窗不参与冷启动解析。
const SearchResultsView = lazyNamed(() => import('./views/SearchResultsView'), 'SearchResultsView');
const LatestView = lazyNamed(() => import('./views/LatestView'), 'LatestView');
const TrendsView = lazyNamed(() => import('./views/TrendsView'), 'TrendsView');
const LaunchpadView = lazyNamed(() => import('./views/LaunchpadView'), 'LaunchpadView');
const CategoriesView = lazyNamed(() => import('./views/CategoriesView'), 'CategoriesView');
const InstalledView = lazyNamed(() => import('./views/InstalledView'), 'InstalledView');
const FavoritesView = lazyNamed(() => import('./views/FavoritesView'), 'FavoritesView');
const SettingsView = lazyNamed(() => import('./views/SettingsView'), 'SettingsView');
const PluginsView = lazyNamed(() => import('./views/PluginsView'), 'PluginsView');
const PendingView = lazyNamed(() => import('./views/PendingView'), 'PendingView');
const AppDetailModal = lazyNamed(() => import('./components/AppDetailModal'), 'AppDetailModal');
const DeveloperProfileModal = lazyNamed(() => import('./components/DeveloperProfileModal'), 'DeveloperProfileModal');
const AppImportModal = lazyNamed(() => import('./components/AppImportModal'), 'AppImportModal');
const RulesManagerModal = lazyNamed(() => import('./components/RulesManagerModal'), 'RulesManagerModal');
const CollectionPreviewModal = lazyNamed(() => import('./components/CollectionPreviewModal'), 'CollectionPreviewModal');

const routePreloads: Partial<Record<ViewType, () => Promise<unknown>>> = {
  latest: LatestView.preload,
  trends: TrendsView.preload,
  launchpad: LaunchpadView.preload,
  categories: CategoriesView.preload,
  installed: InstalledView.preload,
  favorites: FavoritesView.preload,
  pending: PendingView.preload,
  plugins: PluginsView.preload,
  settings: SettingsView.preload,
};

function preloadRoute(view: ViewType) {
  void routePreloads[view]?.().catch(() => undefined);
}

function preloadSearchResults() {
  void SearchResultsView.preload().catch(() => undefined);
}

function preloadCardDetail(event: React.SyntheticEvent<HTMLElement>) {
  if (event.target instanceof Element && event.target.closest('.app-card, .featured-shelf-card')) {
    void AppDetailModal.preload().catch(() => undefined);
  }
}

/** 安装请求：无校验资产警示弹窗确认后需携原上下文重试。 */
interface InstallAppRequest {
  id: string;
  assetName?: string;
  customInstallDir?: string;
}

export const App: React.FC<{ startupSnapshot?: Promise<StartupSnapshot> }> = ({ startupSnapshot }) => {
  const hostQuotas = useHostQuotas(startupSnapshot);
  const pluginUpdates = usePluginUpdates();
  const [currentView, setCurrentView] = useState<ViewType>('home');
  const pendingRoute = usePendingRoute(currentView === 'pending');
  const [launchpadFocus, setLaunchpadFocus] = useState<{ appId: string } | null>(null);
  const navigationVersion = useRef(0);
  const clearLaunchpadFocus = useCallback(() => setLaunchpadFocus(null), []);
  // 集中导航入口：全部视图切换（Sidebar/搜索回跳/深链 open_view/账号设置/趋势跳转）唯一收口，
  // 合法 ViewType 校验收口于 types（非法视图拒绝，不回落 home）。
  const navigate = useMemo(
    () => createNavigate(view => {
      // 切页可能被延迟，先同步取消仍在解析或等待清单的项目定位。
      navigationVersion.current += 1;
      clearLaunchpadFocus();
      React.startTransition(() => setCurrentView(view));
    }),
    [clearLaunchpadFocus],
  );
  const [isSidebarCollapsed, setIsSidebarCollapsed] = useState(false);
  const catalogLists = useCatalogLists();
  const {
    apps,
    fullCatalogApps,
    onlineApps,
    recentlyViewedApps,
    uncatalogedExtraApps,
    uncatalogedExtraAppsRef,
    setRecentlyViewedApps,
    setUncatalogedExtraApps,
  } = catalogLists;
  const [favoriteIds, setFavoriteIds] = useState<Set<string>>(new Set());
  const favoriteWrites = useRef(new Map<string, number>());
  const [selectedApp, setSelectedApp] = useState<AppDetailViewModel | null>(null);
  const [selectedDeveloper, setSelectedDeveloper] = useState<string | null>(null);
  const [isImportModalOpen, setIsImportModalOpen] = useState(false);
  const [isRulesModalOpen, setIsRulesModalOpen] = useState(false);
  const [activeCollection, setActiveCollection] = useState<CollectionModalData | null>(null);
  // 一次性落点请求：深链要求「我的应用」落在「有更新」签；InstalledView 消费后复位
  const [focusMyAppsUpdates, setFocusMyAppsUpdates] = useState(false);
  const {
    theme,
    settings,
    captureSettingsSnapshot,
    handleToggleTheme,
    handleSetTheme,
    handleToggleLanguage,
    handleUpdateSetting,
    handleSelectMirror,
    catalogSync,
  } = useAppSettings();
  // OAuth 登录态（详情弹窗标星门控）
  const [oauthUser, setOAuthUser] = useState<OAuthUser | null>(null);

  // 应用内通知通道（关注提醒 / 自更新 / OAuth / 导入导出共用）
  const { toasts, showToast, handleDismissToast, holdToasts } = useToasts();
  const { t } = useTranslation();

  const {
    watchedIds,
    watchNotifications,
    activeDismissedWatches,
    handleToggleWatch,
    handleEnterWatchedTab,
    handleCheckWatched,
    checkingWatched,
    handleDismissWatchNotification,
    handleRestoreWatchNotification,
  } = useWatchState({ isRulesModalOpen, showToast, t, startupSnapshot });

  const customAppsStore = useCustomApps({ startupSnapshot });
  const { customApps, customAppEntries, customIds, localLibrarySummaries } = customAppsStore;
  const { isMovingIn: isDetailMovingIn, handleMoveIn: handleDetailMoveIn } = useMoveInToDraft();

  // 设备平台过滤域：全局平台勾选、已确认 other、列表平台懒回填、搜索世代与视图级侧栏分布槽位
  const platformFilter = usePlatformFilter({ currentView, catalogLists });
  const {
    selectedPlatforms,
    platformResolvedOtherIds,
    setPlatformResolvedOtherIds,
    confirmPlatformOtherIds,
  } = platformFilter;

  const {
    searchQuery,
    localResultSeqRef,
    currentSearchIdRef,
    isSearchingLocal,
    isSearchingOnline,
    onlineSearchPerformed,
    isOnlineResultSet,
    onlineHasMore,
    isLoadingOnlineMore,
    handleSearchDraft,
    handleSearchChange,
    handleSearchSubmit,
    handleOnlineLoadMore,
  } = useSearchState({
    currentView,
    navigate,
    catalogLists,
    lazyBackfillPlatforms: platformFilter.lazyBackfillPlatforms,
    searchSeqRef: platformFilter.searchSeqRef,
    showToast,
    t,
  });

  // 主内容区按视图记忆滚动位置；首页搜索结果是临时状态，不记忆。
  const contentRef = useRef<HTMLElement>(null);
  const isHomeSearching = currentView === 'home' && searchQuery.trim() !== '';
  useViewScrollMemory(contentRef, isHomeSearching ? null : currentView);

  // 合并后全量（含本地，远端优先）：收藏 join/详情标注/趋势/Star 共用此未裁剪全量口径，
  // 本地行保留 source='local'/status 供本地收录徽标判定。
  const catalogSourceApps = fullCatalogApps.length > 0 ? fullCatalogApps : apps;
  const mergedAppsForJoins = useMemo(
    () => selectMergedCatalogApps(catalogSourceApps, localLibrarySummaries, true),
    [catalogSourceApps, localLibrarySummaries],
  );

  // 收藏/关注未收录占位行 left-join（仅收藏页消费）
  const { loadUncatalogedDetail } = useUncatalogedJoin({
    favoriteIds,
    watchedIds,
    apps: mergedAppsForJoins,
    extraSlot: {
      items: uncatalogedExtraApps,
      setItems: setUncatalogedExtraApps,
      ref: uncatalogedExtraAppsRef,
    },
  });

  const {
    activeDetailIdRef,
    handleOpenDetail,
  } = useDetailCacheSync({
    catalogLists,
    selectedApp,
    setSelectedApp,
    setPlatformResolvedOtherIds,
    // customApps 未加载（null）即本地 lookup 未知：后端盖章行原样透传，避免误清本地标注。
    localApps: customApps === null ? undefined : localLibrarySummaries,
  });

  const {
    stagedDeepLinkInstall,
    setStagedDeepLinkInstall,
  } = useDeepLink({
    routes: {
      navigate,
      openDetail: handleOpenDetail,
      search: handleSearchChange,
      selectDeveloper: setSelectedDeveloper,
      focusView: (focus) => {
        if (focus === 'updates') setFocusMyAppsUpdates(true);
      },
      navigationVersion: () => navigationVersion.current,
      cancelLaunchpadFocus: clearLaunchpadFocus,
      focusLaunchpadApp: (appId) => {
        // 项目弹窗位于最底层，先收起已打开的详情与开发者主页。
        closeSelectedDetail();
        setSelectedDeveloper(null);
        setLaunchpadFocus({ appId });
      },
      openCollection: setActiveCollection,
    },
    showToast,
  });

  const resolvedLocalApps = customApps === null ? undefined : localLibrarySummaries;

  useAppSubscriptions({
    catalogLists,
    searchContext: {
      currentSearchIdRef,
      activeQuery: searchQuery.trim(),
      localResultSeqRef,
    },
    localApps: resolvedLocalApps,
    library: {
      setFavoriteIds,
      setOAuthUser,
      captureSettingsSnapshot,
      startupSnapshot,
      favoriteWrites,
    },
    notify: { showToast, t },
  });

  const {
    catalogPlatformFilteredApps,
    fullMergedCatalogApps,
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
    stagedDeepLinkDetail,
    stagedDeepLinkSummary,
    stagedDeepLinkSha256,
  } = useAppSelectors({
    apps,
    onlineApps,
    isOnlineResults: isOnlineResultSet,
    uncatalogedExtraApps,
    selectedPlatforms,
    platformResolvedOtherIds,
    selectedApp,
    recentlyViewedApps,
    currentView,
    stagedDeepLinkInstall,
    customApps: localLibrarySummaries,
    searchQuery,
    fullCatalogApps,
    favoriteIds,
    pendingEntries: customAppEntries,
  });

  const sidebarPlatformCounts = useSidebarPlatformCounts({
    currentView,
    viewPlatformCounts: platformFilter.viewPlatformCounts,
    searchCounts: searchPlatformCounts,
    catalogCounts: platformCounts,
  });

  // 「我的应用」状态域：已装、安装/卸载、更新与规则、检查进度、无校验确认与平台过滤后的已装/更新视图
  const myApps = useMyAppsState({
    startupSnapshot,
    currentView,
    catalogLists,
    searchQuery,
    appsById,
    selectedPlatforms,
    platformResolvedOtherIds,
    showToast,
    t,
  });
  const {
    installedApps,
    installedIds,
    managedIds,
    managedLoaded,
    installingAppIds,
    uninstallingAppIds,
    handleInstallApp,
    handleBatchInstallApp,
    handleQuickInstall,
    handleLaunchApp,
    requestUninstallPreview,
    updateRules,
    handleSkipVersion,
    handleClearRuleSkip,
    handleToggleRuleFrozen,
    handleToggleRuleHidden,
  } = myApps;

  // 安装请求收口：以选项对象承接弹窗上下文（确认无校验资产后原样重试），避免位置参数膨胀。
  const handleInstallRequest = useCallback(
    (request: InstallAppRequest) =>
      handleInstallApp(request.id, request.assetName, request.customInstallDir),
    [handleInstallApp],
  );

  const handleClearRecentViews = useCallback(() => {
    maskRecentViews(recentlyViewedApps);
    setRecentlyViewedApps([]);
  }, [recentlyViewedApps, setRecentlyViewedApps]);
  const searchOnline = useCallback(
    (opts?: { forceRefresh?: boolean }) => handleSearchSubmit(searchQuery, opts),
    [handleSearchSubmit, searchQuery],
  );
  const clearMyAppsFocus = useCallback(() => setFocusMyAppsUpdates(false), []);
  const closeSelectedDetail = useCallback(() => {
    activeDetailIdRef.current = null;
    setSelectedApp(null);
  }, [activeDetailIdRef]);
  const handleOpenPlugins = useCallback(() => {
    closeSelectedDetail();
    navigate('plugins');
  }, [closeSelectedDetail, navigate]);
  const refreshSelectedDetail = useCallback((id: string) => handleOpenDetail(id, true, false), [handleOpenDetail]);
  const moveDetailIn = useCallback(
    (app: AppDetailViewModel) => void handleDetailMoveIn(app),
    [handleDetailMoveIn],
  );

  // 切换收藏状态（稳定回调，供 memo 卡片复用；入口归一，读写一致）。成功由按钮态呈现不弹 Toast；批量调用可传 silent 连失败也静默、凭返回值汇总
  // 后端 reject 时保持原态：收藏集合仅在成功后更新，失败无乐观态可回滚
  const handleToggleFavorite = useCallback(async (id: string, options?: { silent?: boolean }): Promise<boolean> => {
    const key = normalizeId(id);
    if (!key) return false;
    let favorite: boolean;
    try {
      favorite = await tauriApi.toggleFavorite(key);
    } catch (e) {
      if (!options?.silent) {
        showToast(t('toast.favorite_failed', { error: String(e) }), 'error');
      }
      return false;
    }
    favoriteWrites.current.set(key, (favoriteWrites.current.get(key) ?? 0) + 1);
    setFavoriteIds((prev) => {
      const next = new Set(prev);
      if (typeof favorite === 'boolean' ? favorite : !next.has(key)) next.add(key);
      else next.delete(key);
      return next;
    });
    return true;
  }, [showToast, t]);

  const handleAddCollectionFavorite = useCallback(async (id: string): Promise<boolean> => {
    const key = normalizeId(id);
    const added = await tauriApi.addFavorite(key);
    favoriteWrites.current.set(key, (favoriteWrites.current.get(key) ?? 0) + 1);
    setFavoriteIds((prev) => (prev.has(key) ? prev : new Set(prev).add(key)));
    return added;
  }, []);

  const handleScanSystemApps = useCallback(() => setIsImportModalOpen(true), []);
  const toggleSidebar = useCallback(() => setIsSidebarCollapsed(collapsed => !collapsed), []);
  const openRules = useCallback(() => setIsRulesModalOpen(true), []);
  const navigateLatest = useCallback(() => navigate('latest'), [navigate]);
  const navigateCategories = useCallback(() => navigate('categories'), [navigate]);
  const notifyLaunchpad = useCallback(
    (message: string, type?: Parameters<typeof showToast>[1]) => showToast(message, type ?? 'info'),
    [showToast],
  );

  const handleImportSuccess = async (count: number) => {
    showToast(t('toast.batch_import_success', { count }), 'success');
    await myApps.refreshAfterImport();
  };

  // 精选页「进入分类」：带着分类进入分类浏览；离开分类视图后清空，侧栏再进时停在大厅。
  const [categoryFocus, setCategoryFocus] = useState<string | null>(null);
  useEffect(() => {
    if (currentView !== 'categories') setCategoryFocus(null);
  }, [currentView]);
  const handleOpenCategory = useCallback((category: string) => {
    setCategoryFocus(category);
    navigate('categories');
  }, [navigate]);
  const handleOpenAffinitySettings = useCallback(() => {
    navigate('settings');
    setTimeout(() => {
      document.getElementById('settings-affinity')?.scrollIntoView({ behavior: scrollBehavior(), block: 'center' });
    }, 120);
  }, [navigate]);

  const handleOpenAccountSettings = useCallback(() => {
    navigate('settings');
    setTimeout(() => {
      document.getElementById('settings-account')?.scrollIntoView({ behavior: scrollBehavior(), block: 'center' });
    }, 120);
  }, [navigate]);

  // 视图共享的库状态与动作：经上下文下发，视图只接收各自裁剪后的数据与专属回调。
  const visibleManagedIds = managedLoaded ? managedIds : null;
  const library = useMemo<LibraryState>(
    () => ({
      installedIds,
      installingIds: installingAppIds,
      managedIds: visibleManagedIds,
      favoriteIds,
      watchedIds,
      customIds,
      localApps: localLibrarySummaries,
      platformResolvedOtherIds,
      selectedPlatforms,
      oauthUser,
      appsById,
      visibleAppsById,
    }),
    [
      installedIds,
      installingAppIds,
      visibleManagedIds,
      favoriteIds,
      watchedIds,
      customIds,
      localLibrarySummaries,
      platformResolvedOtherIds,
      selectedPlatforms,
      oauthUser,
      appsById,
      visibleAppsById,
    ],
  );
  const appActions = useMemo<AppActions>(
    () => ({
      onOpenDetail: handleOpenDetail,
      onQuickInstall: handleQuickInstall,
      onToggleFavorite: handleToggleFavorite,
      onToggleWatch: handleToggleWatch,
      onResetPlatformFilter: platformFilter.resetPlatformFilter,
      onOpenDeveloper: setSelectedDeveloper,
      onOpenAccount: handleOpenAccountSettings,
      onOpenPlugins: handleOpenPlugins,
    }),
    [
      handleOpenDetail,
      handleQuickInstall,
      handleToggleFavorite,
      handleToggleWatch,
      platformFilter.resetPlatformFilter,
      handleOpenAccountSettings,
      handleOpenPlugins,
    ],
  );

  return (
    <ReviewContext.Provider value={myApps.enqueueReview}>
    <div className="app-window">
      {/* Frameless all-edge resize zones (Tauri-only, no-op in browser demo) */}
      <React.Suspense fallback={null}>
        <ResizeHandles />
      </React.Suspense>
      <div className="app-body">
        <Sidebar
          oauthUser={oauthUser}
          currentView={currentView}
          onSelectView={navigate}
          onPreloadView={preloadRoute}
          updatesCount={myApps.updatableInstalledCount}
          favoritesCount={platformFilteredFavoriteCount}
          onOpenAccount={handleOpenAccountSettings}
          isCollapsed={isSidebarCollapsed}
          onToggleCollapsed={toggleSidebar}
          selectedPlatforms={selectedPlatforms}
          onTogglePlatform={platformFilter.togglePlatform}
          onResetPlatforms={platformFilter.resetPlatformFilter}
          platformCounts={sidebarPlatformCounts}
          pendingCount={pendingFilteredCount}
          pluginUpdatesCount={pluginUpdates}
        />

        <div className="app-main">
        <TitleBar
          searchQuery={searchQuery}
          onSearchFocus={preloadSearchResults}
          onSearchDraft={handleSearchDraft}
          onSearchChange={handleSearchChange}
          theme={theme}
          onToggleTheme={handleToggleTheme}
          language={settings.language}
          onToggleLanguage={handleToggleLanguage}
        />

        <CardTaskProvider store={myApps.downloadTasksStore}>
        <AppContextProvider
          library={library}
          actions={appActions}
          reportPlatformCounts={platformFilter.reportViewPlatformCounts}
        >
          <main ref={contentRef} className="content-area" onPointerOver={preloadCardDetail} onFocus={preloadCardDetail}>
            <React.Suspense fallback={<div className="route-pending" aria-busy="true" />}>
            {currentView === 'home' && (
              // 搜索双段空态：平台未选或原始搜索命中全被平台筛空时呈带重置入口的 FilterEmptyState；
              // 否则本地段与在线段都为空时走整页空态（保留在线搜索入口）；任一段有结果即进 SearchResultsView。
              searchQuery.trim() && searchPlatformFilteredApps.length === 0 && platformFilteredOnlineApps.length === 0 ? (
                selectedPlatforms.size === 0 || (!isSearchingLocal && !isSearchingOnline && hasRawSearchResults) ? (
                  <div className="search-empty-state" style={{ marginTop: '40px', textAlign: 'center' }}>
                    <FilterEmptyState
                      icon={<Search size={40} strokeWidth={1.5} />}
                      title={t('featured.empty_title')}
                      description={t('featured.empty_desc')}
                      resetLabel={t('featured.reset_device_filter')}
                      onReset={platformFilter.resetPlatformFilter}
                    />
                  </div>
                ) : (
                  <div className="search-empty-state" style={{ marginTop: '40px', textAlign: 'center' }}>
                    <EmptyState
                      icon={<Search size={40} strokeWidth={1.5} />}
                      title={
                        isSearchingLocal || isSearchingOnline
                          ? t('search.searching_online')
                          : onlineSearchPerformed
                            ? t('search.no_online_results')
                            : t('search.no_local_results')
                      }
                      description={
                        isSearchingLocal || isSearchingOnline
                          ? undefined
                          : onlineSearchPerformed
                            ? t('search.online_empty_desc')
                            : t('search.local_empty_online_hint')
                      }
                      action={
                        !isSearchingLocal && !isSearchingOnline && (
                          <button
                            type="button"
                            className="btn-fluent btn-primary"
                            onClick={() =>
                              handleSearchSubmit(searchQuery, { forceRefresh: onlineSearchPerformed })
                            }
                          >
                            {onlineSearchPerformed
                              ? t('search.retry_online')
                              : t('search.search_online_btn')}
                          </button>
                        )
                      }
                    />
                  </div>
                )
              ) : searchQuery.trim() ? (
                <SearchResultsView
                  apps={searchPlatformFilteredApps}
                  catalogApps={fullMergedCatalogApps}
                  searchQuery={searchQuery}
                  isOnlineResults={isOnlineResultSet}
                  onlineApps={platformFilteredOnlineApps}
                  isSearchingLocal={isSearchingLocal}
                  isSearchingOnline={isSearchingOnline}
                  onlineSearchPerformed={onlineSearchPerformed}
                  onlineHasMore={onlineHasMore}
                  isLoadingOnlineMore={isLoadingOnlineMore}
                  onOnlineLoadMore={handleOnlineLoadMore}
                  onSearchOnline={searchOnline}
                />
              ) : (
                <FeaturedView
                  apps={catalogPlatformFilteredApps}
                  recentlyViewedApps={platformFilteredRecentApps}
                  onClearRecentViews={handleClearRecentViews}
                  onOpenCategory={handleOpenCategory}
                  onNavigateLatest={navigateLatest}
                  onOpenAffinitySettings={handleOpenAffinitySettings}
                />
              )
            )}

            {currentView === 'trends' && (
              <TrendsView
                apps={catalogPlatformFilteredApps}
                allApps={mergedAppsForJoins}
              />
            )}

            {currentView === 'launchpad' && (
              <LaunchpadView
                onDismissNavigation={() => {
                  navigationVersion.current += 1;
                  clearLaunchpadFocus();
                }}
                focusAppId={launchpadFocus?.appId}
                onFocusConsumed={() => setLaunchpadFocus((current) => current === launchpadFocus ? null : current)}
              />
            )}

            {currentView === 'latest' && (
              <LatestView
                apps={catalogPlatformFilteredApps}
                onNavigateCategories={navigateCategories}
                allApps={fullMergedCatalogApps}
              />
            )}

            {currentView === 'categories' && (
              <CategoriesView
                apps={catalogPlatformFilteredApps}
                initialCategory={categoryFocus}
                allApps={fullMergedCatalogApps}
              />
            )}

            {pendingRoute && (
              <PendingView {...pendingRoute} customApps={customAppsStore} onNotify={notifyLaunchpad} />
            )}

            {currentView === 'favorites' && (
              <FavoritesView
                apps={favoritesViewApps}
                allApps={allFavoritesPoolApps}
                onConfirmPlatformOtherIds={confirmPlatformOtherIds}
                catalogApps={mergedAppsForJoins}
                watchNotifications={watchNotifications}
                onDismissWatch={handleDismissWatchNotification}
                onEnterWatchedTab={handleEnterWatchedTab}
                onCheckWatched={handleCheckWatched}
                checkingWatched={checkingWatched}
              />
            )}

            {currentView === 'installed' && (
              <InstalledView
                myApps={myApps}
                focusUpdates={focusMyAppsUpdates}
                onFocusConsumed={clearMyAppsFocus}
                apps={catalogPlatformFilteredApps}
                onScanSystemApps={handleScanSystemApps}
                updateRulesCount={updateRules.length + activeDismissedWatches.length}
                onOpenRules={openRules}
              />
            )}

            {currentView === 'plugins' && <PluginsView />}

            {currentView === 'settings' && (
              <SettingsView
                oauthUser={oauthUser}
                hostQuotas={hostQuotas}
                catalogSync={catalogSync}
                onSelectMirror={handleSelectMirror}
                theme={settings.theme}
                onSetTheme={handleSetTheme}
                settings={settings}
                onUpdateSetting={handleUpdateSetting}
                updateRulesCount={updateRules.length + activeDismissedWatches.length}
                onOpenRules={openRules}
              />
            )}
            </React.Suspense>
          </main>
        </AppContextProvider>
        </CardTaskProvider>
        </div>
      </div>

      {/* 深度链接安装确认弹窗（显式用户授权门禁） */}
      {stagedDeepLinkInstall !== null && (
        <InstallConfirmDialog
          intro={t('install_confirm.deeplink_intro')}
          appName={stagedDeepLinkDetail?.name ?? stagedDeepLinkSummary?.name ?? stagedDeepLinkInstall}
          repoLine={stagedDeepLinkDetail
            ? `${stagedDeepLinkDetail.owner}/${stagedDeepLinkDetail.repo}`
            : stagedDeepLinkSummary
              ? `${stagedDeepLinkSummary.owner}/${stagedDeepLinkSummary.repo}`
              : stagedDeepLinkInstall}
          source={stagedDeepLinkDetail?.forge_host ?? stagedDeepLinkSummary?.forge_host ?? t('install_confirm.unknown_source')}
          sha256={stagedDeepLinkSha256}
          onCancel={() => {
            setStagedDeepLinkInstall(null);
          }}
          onConfirm={() => {
            const id = stagedDeepLinkInstall;
            setStagedDeepLinkInstall(null);
            if (id !== null) {
              void handleInstallRequest({ id });
            }
          }}
        />
      )}

      {/* 无校验资产警示弹窗（后端默认拒绝安装，仅显式确认后放行） */}
      {myApps.unverifiedInstallPrompt !== null && (
        <InstallConfirmDialog
          intro={t('install_confirm.unverified_intro')}
          appName={myApps.unverifiedInstallPrompt.id}
          repoLine={myApps.unverifiedInstallPrompt.id}
          source={t('install_confirm.unverified_source')}
          assetFileName={myApps.unverifiedInstallPrompt.assetFileName}
          onCancel={myApps.dismissUnverifiedInstall}
          onConfirm={myApps.confirmUnverifiedInstall}
        />
      )}

      {/* 合集预览与批量安装弹窗（yezi://collection 深链唤起） */}
      {activeCollection && (
        <React.Suspense fallback={null}>
          <CollectionPreviewModal
            key={JSON.stringify([activeCollection.title, activeCollection.note ?? null, activeCollection.app_ids])}
            collection={activeCollection}
            installedIds={installedIds}
            favoriteIds={favoriteIds}
            onClose={() => setActiveCollection(null)}
            onOpenDetail={handleOpenDetail}
            onLoadUncatalogedDetail={loadUncatalogedDetail}
            onInstallApp={handleBatchInstallApp}
            onAddFavorite={handleAddCollectionFavorite}
            showToast={showToast}
          />
        </React.Suspense>
      )}

      {selectedApp && (
        <React.Suspense fallback={null}>
          <AppDetailModal
            app={selectedApp}
            isInstalled={selectIsInstalled(selectedApp.id, installedIds)}
            isManaged={managedLoaded ? selectIsManaged(selectedApp.id, managedIds) : null}
            isSelfManaged={isSelfManaged(installedApps.find((a) => normalizeId(a.app_id) === normalizeId(selectedApp.id)))}
            isExploreMode={currentView === 'home' || currentView === 'trends' || currentView === 'categories'}
            isFavorite={favoriteIds.has(normalizeId(selectedApp.id))}
            isWatched={watchedIds.has(normalizeId(selectedApp.id))}
            isInstallingGlobal={installingAppIds.has(normalizeId(selectedApp.id))}
            isUninstallingGlobal={uninstallingAppIds.has(normalizeId(selectedApp.id))}
            downloadTasksStore={myApps.downloadTasksStore}
            onDownloadAsset={myApps.handleDownloadAsset}
            onCancelDownload={myApps.handleCancelDownload}
            platformLoading={isPlatformLoading(selectedApp, platformResolvedOtherIds)}
            oauthUser={oauthUser}
            onClose={closeSelectedDetail}
            onInstall={(id, asset, dir, placement, expectedDir, target) => handleInstallApp(id, asset, dir, placement, expectedDir, target, true)}
            onUpdateAsset={myApps.handleDetailUpdate}
            onObservedPackageUpdate={myApps.handleObservedPackageUpdate}
            onLaunch={handleLaunchApp}
            onPreviewUninstall={requestUninstallPreview}
            onToggleFavorite={handleToggleFavorite}
            onToggleWatch={handleToggleWatch}
            onOpenDeveloperProfile={setSelectedDeveloper}
            onOpenAccountSettings={handleOpenAccountSettings}
            onRetry={handleOpenDetail}
            onRefresh={refreshSelectedDetail}
            onRecheckInstall={() => void myApps.loadInstalledApps(true)}
            onOpenDetail={handleOpenDetail}
            isCustomExisting={hasIdAliasMatch(selectedApp, customIds)}
            isMovingIn={isDetailMovingIn(selectedApp.id)}
            onMoveIn={moveDetailIn}
          />
        </React.Suspense>
      )}

      {selectedDeveloper && (
        <React.Suspense fallback={null}>
          <DeveloperProfileModal
            developer={selectedDeveloper}
            isOpen
            onClose={() => setSelectedDeveloper(null)}
            onOpenAppDetail={handleOpenDetail}
            onInstallApp={handleInstallApp}
            installedIds={installedIds}
            managedIds={visibleManagedIds}
            oauthUser={oauthUser}
          />
        </React.Suspense>
      )}

      {isImportModalOpen && (
        <React.Suspense fallback={null}>
          <AppImportModal
            isOpen
            onClose={() => setIsImportModalOpen(false)}
            onImportSuccess={handleImportSuccess}
            onLinkForgotten={() => { void myApps.refreshAfterImport(); }}
          />
        </React.Suspense>
      )}

      {isRulesModalOpen && (
        <React.Suspense fallback={null}>
          <RulesManagerModal
            isOpen
            onClose={() => setIsRulesModalOpen(false)}
            updateRules={updateRules}
            installedApps={installedApps}
            apps={mergedAppsForJoins}
            updatesById={myApps.allUpdatesById}
            onClearRuleSkip={(appId) =>
              handleClearRuleSkip(appId, { silentToast: true, rethrowOnError: true })
            }
            onToggleRuleFrozen={(appId, isFrozen) =>
              handleToggleRuleFrozen(appId, isFrozen, { silentToast: true, rethrowOnError: true })
            }
            onToggleRuleHidden={(appId, isHidden) =>
              handleToggleRuleHidden(appId, isHidden, { silentToast: true, rethrowOnError: true })
            }
            onSkipVersion={(appId, version) =>
              handleSkipVersion(appId, version, { silentToast: true, rethrowOnError: true })
            }
            dismissedWatches={activeDismissedWatches}
            onRestoreWatch={handleRestoreWatchNotification}
          />
        </React.Suspense>
      )}

      {myApps.uninstallReview && (
        <UninstallReviewDialog
          key={reviewToken(myApps.uninstallReview.outcome) || myApps.uninstallReview.id}
          review={myApps.uninstallReview}
          dismiss={myApps.dismissReview}
          uninstall={myApps.confirmUninstall}
          changePurge={myApps.changePurge}
          claim={myApps.claimReview}
          removeFromList={async (id) => { await myApps.handleUnmanageApp(id); }}
        />
      )}
      <ToastContainer toasts={toasts} onDismiss={handleDismissToast} onHold={holdToasts} />
    </div>
    </ReviewContext.Provider>
  );
};
