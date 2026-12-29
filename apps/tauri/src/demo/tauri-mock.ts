/**
 * Live-demo 浏览器端 Tauri IPC mock：在 `App` 挂载前安装使 `isTauri === true`，
 * 仅模拟视图层涉及的命令，其余命令返回安全默认值并记录单次告警。
 */
import { canonicalAppId } from '../services/normalizeId';
import type { StartupSnapshot } from '../services/api/settings';
import type { PlatformLiteBatchItem } from '../services/api';
import type { AppSettings } from '../types';
import {
  demoCallbacks,
  demoRunCallback,
  demoTransformCallback,
  demoUnregisterCallback,
  demoStore,
  demoUnregisterListener,
  hydrateDemoStore,
  LIST_FALLBACK,
  warnOnce,
} from './demoState';
import { handleBuildCollectionDeepLink } from './handlers/collection';
import { handleClientUpdate } from './handlers/clientUpdate';
import { asRecord } from './handlers/common';
import {
  handleCollectLocalApp,
  handleDeleteCustomApp,
  handleGetCustomAppPrPayload,
  handleGetCustomAppPrUrl,
  handleGetLicenseAllowlist,
  handleValidateCustomDraft,
  handleListCustomApps,
  handleMarkCustomSubmitted,
  handleRevertCollectedApp,
  handleDraftFromRepo,
  handleMoveInToDraft,
  handleSaveCustomApp,
  handleWithdrawSubmitted,
} from './handlers/customApps';
import { checkDemoReference, demoPlugins } from './handlers/runtime';
import type { Action } from '../services/api/plugins';
import { handlePluginCommand } from './handlers/plugins';
import {
  handleAddLaunchpadComment,
  handleGetLaunchpadDiscussion,
  handleGetLaunchpadFeed,
  handleBuildLaunchpadIssueUrl,
  handleValidateLaunchpadInvites,
  handlePreflightLaunchpadSubmission,
  handleSyncLaunchpadDiscussions,
  handleToggleLaunchpadUpvote,
  handleToggleLaunchpadCommentUpvote,
  handleToggleLaunchpadReaction,
} from './handlers/launchpad';
import {
  handleClearSearchHistory,
  handleEnrichTrendRepos,
  handleGetAppDetails,
  handleGetSimilarApps,
  handleGetCachedAppDetailsBatch,
  handleGetAppIconCycle,
  handleGetCategoryApps,
  handleGetLatestCatalogApps,
  handleGetAffinityProfileSummary,
  handleGetOrFetchIcon,
  handleGetPlatformsLite,
  handleGetConfirmedIconsBatch,
  handleFetchOrCacheAssetUrl,
  handleGetReadmeVariants,
  handleGetRecentlyViewedApps,
  handleGetRepoCardsBatch,
  handleGetSearchListCache,
  handleSaveSearchListCache,
  handleGetSearchHistory,
  handleImportMatchedApps,
  handleRecordAppView,
  handleRecordSearchQuery,
  handleRemoveSearchQuery,
  handleResolveCollectionApps,
  handleScanAndMatchLocalApps,
  handleSearchApps,
  handleSearchAppsOnline,
  handleSyncCatalog,
} from './handlers/catalog';
import {
  handleClearFeedFeedback,
  handleDismissFeatured,
  handleGetFeaturedPage,
  handleSaveInterestSeeds,
} from './handlers/featured';
import {
  handleCheckForUpdates,
  handleCancelDownload,
  handleDownloadAsset,
  handleGetCachedUpdates,
  handleGetInstalledApps,
  handleGetUpdateRules,
  handleInstallApp,
  handleLaunchApp,
  handleOpenFolder,
  handleProbeAppVersion,
  handleSetAppVersion,
  handleSelectFolder,
  handleSetAppFrozen,
  handleSetAppHidden,
  handleSetAppSkipVersion,
  handleShowFileInFolder,
  handleUninstallApp,
  handleDemoLifecycle,
  handleUnmanageApp,
} from './handlers/installer';
import {
  handleGetTrendBoard,
  handleGetCliDeepLink,
  handleGetRuntimeConfig,
  handleGetSettings,
  handleHandleDeepLink,
  handleImportUserData,
  handleExportBackupTo,
  handleUiPrefsGet,
  handleUiPrefsSet,
  handleListCustomScanDirs,
  handleSaveCustomScanDirs,
  handleZlogGetDir,
  handleZlogExportBundle,
  handleOpenUrl,
  handleSaveSetting,
  handleSwitchMirror,
  handleTestProxy,
} from './handlers/settings';
import {
  handleGetDeveloperProfile,
  handleAddFavorite,
  handleGetFavoriteEntries,
  handleGetFavorites,
  handleGetOAuthUser,
  handleGetWatchedApps,
  handleGetWatchNotifications,
  handleCheckWatchedUpdates,
  handleGetDismissedWatchNotifications,
  handleDismissWatchNotification,
  handleRestoreWatchNotification,
  handleFetchStarredStatus,
  handleCheckGithubFollowing,
  handleFollowGithubUser,
  handleUnfollowGithubUser,
  handleOAuthDevicePoll,
  handleOAuthDeviceStart,
  handleOAuthLogout,
  handleStarApp,
  handleListGithubStarred,
  handleGetStarredFeedCache,
  handleSaveStarredFeedCache,
  handleToggleFavorite,
  handleUnstarApp,
  handleUnwatchApp,
  handleWatchApp,
} from './handlers/social';

// Demo 默认显示配置（仅限嵌入页）：UI 缩放 100% + 14px 字号（与桌面端默认一致）。

const DEMO_UI_SCALE: AppSettings['ui_scale'] = '100';
const DEMO_FONT_SIZE: AppSettings['font_size'] = '14';

// 构建可检索标记字面量，在 installDemoMock 中挂载到 window 以防 tree-shaking 移除
const DEMO_DISPLAY_DEFAULTS_MARKER = 'yezi:demo:display-defaults:ui_scale=100:font_size=14';

const ALLOWED_UI_SCALES: ReadonlySet<string> = new Set(['100', '110', '125', '150']);
const ALLOWED_FONT_SIZES: ReadonlySet<string> = new Set([
  '12',
  '14',
  '16',
  '18',
  '20',
  'small',
  'standard',
  'medium',
  'large',
]);

function normalizeDemoUiScale(raw: string | null | undefined): AppSettings['ui_scale'] | null {
  if (!raw) return null;
  const v = raw.trim().toLowerCase();
  if (ALLOWED_UI_SCALES.has(v)) return v as AppSettings['ui_scale'];
  if (v === '0.9' || v === '0.90') return '100';
  if (v === '1' || v === '1.0' || v === '1.00') return '100';
  if (v === '1.1' || v === '1.10') return '110';
  if (v === '1.25') return '125';
  if (v === '1.5' || v === '1.50') return '150';
  return null;
}

function normalizeDemoFontSize(raw: string | null | undefined): AppSettings['font_size'] | null {
  if (!raw) return null;
  const v = raw.trim().toLowerCase().replace(/px$/, '');
  if (ALLOWED_FONT_SIZES.has(v)) return v as AppSettings['font_size'];
  return null;
}

function normalizeDemoTheme(raw: string | null | undefined): AppSettings['theme'] | null {
  if (!raw) return null;
  const v = raw.trim().toLowerCase();
  if (v === 'light' || v === 'dark' || v === 'system') return v as AppSettings['theme'];
  return null;
}

function normalizeDemoLanguage(raw: string | null | undefined): AppSettings['language'] | null {
  if (!raw) return null;
  const v = raw.trim().toLowerCase().replace('_', '-');
  if (v === 'zh' || v.startsWith('zh')) return 'zh-CN';
  if (v === 'en' || v.startsWith('en')) return 'en-US';
  if (v === 'ja' || v.startsWith('ja')) return 'en-US';
  return null;
}

/** 生效的 Demo 显示默认值：内置默认值 (100/14) < 已保存设置 < URL 参数。 */
export function resolveDemoDisplayDefaults(): {
  ui_scale: AppSettings['ui_scale'];
  font_size: AppSettings['font_size'];
  theme?: AppSettings['theme'];
  language?: AppSettings['language'];
} {
  let ui_scale: AppSettings['ui_scale'] = DEMO_UI_SCALE;
  let font_size: AppSettings['font_size'] = DEMO_FONT_SIZE;
  let theme: AppSettings['theme'] | undefined;
  let language: AppSettings['language'] | undefined;
  try {
    const saved = demoStore().settings;
    if (saved['ui_scale'] && ALLOWED_UI_SCALES.has(saved['ui_scale'])) {
      ui_scale = saved['ui_scale'] as AppSettings['ui_scale'];
    }
    if (saved['font_size'] && ALLOWED_FONT_SIZES.has(saved['font_size'])) {
      font_size = saved['font_size'] as AppSettings['font_size'];
    }
    if (saved['theme'] === 'light' || saved['theme'] === 'dark' || saved['theme'] === 'system') {
      theme = saved['theme'] as AppSettings['theme'];
    }
    if (saved['language'] === 'zh-CN' || saved['language'] === 'en-US') {
      language = saved['language'] as AppSettings['language'];
    }
  } catch {
    // 保持硬编码默认值
  }
  try {
    const params = new URLSearchParams(window.location.search);
    const urlScale = normalizeDemoUiScale(params.get('scale') ?? params.get('ui_scale') ?? params.get('uiScale'));
    if (urlScale) ui_scale = urlScale;
    const urlFont = normalizeDemoFontSize(params.get('font') ?? params.get('font_size') ?? params.get('fontSize'));
    if (urlFont) font_size = urlFont;

    const urlTheme = normalizeDemoTheme(params.get('theme') ?? params.get('mode'));
    if (urlTheme) theme = urlTheme;

    const urlLang = normalizeDemoLanguage(params.get('lang') ?? params.get('language') ?? params.get('locale'));
    if (urlLang) language = urlLang;
  } catch {
    // 非浏览器环境 / 畸变 URL——保持默认值
  }
  return { ui_scale, font_size, theme, language };
}

// Invoke 路由分发器（视图层涉及的命令，逐字对齐 CMD）

let startupGeneration = 0;

async function demoInvoke(cmd: string, args?: unknown): Promise<unknown> {
  const a = asRecord(args);
  const plugin = handlePluginCommand(cmd, a);
  if (plugin.handled) return plugin.result;

  switch (cmd) {
    case 'plugin_action': return demoPlugins.dispatch(a.payload as Action);
    case 'plugin_preview': return a.development ? null : demoPlugins.choose(typeof a.example === 'string' ? a.example : undefined);
    case 'plugin_reference': {
      checkDemoReference(asRecord(a.reference));
      return null;
    }
    // 搜索 / 发现 / 目录
    case 'search_apps':
      return handleSearchApps(a);
    case 'search_apps_online':
      return handleSearchAppsOnline(a);
    case 'enrich_trend_repos':
      return handleEnrichTrendRepos(a);
    case 'get_app_details':
      return handleGetAppDetails(a);
    case 'get_similar_apps':
      return handleGetSimilarApps(a);
    case 'build_collection_deeplink':
      return handleBuildCollectionDeepLink(a);
    case 'resolve_collection_apps':
      return handleResolveCollectionApps(a);
    case 'get_cached_app_details_batch':
      return handleGetCachedAppDetailsBatch(a);
    case 'get_repo_cards_batch':
      return handleGetRepoCardsBatch(a);
    case 'get_search_list_cache':
      return handleGetSearchListCache(a);
    case 'save_search_list_cache':
      return handleSaveSearchListCache(a);
    case 'get_platforms_lite':
      return handleGetPlatformsLite(a);
    case 'get_confirmed_icons_batch':
      return handleGetConfirmedIconsBatch(a);
    case 'fetch_or_cache_asset_url':
      return handleFetchOrCacheAssetUrl(a);
    case 'get_affinity_profile_summary':
      return handleGetAffinityProfileSummary();
    case 'sync_affinity_signals':
      return 0;
    case 'get_featured_page':
      return handleGetFeaturedPage(a);
    case 'save_interest_seeds':
      return handleSaveInterestSeeds(a);
    case 'dismiss_featured':
      return handleDismissFeatured(a);
    case 'clear_feed_feedback':
      return handleClearFeedFeedback();
    case 'get_category_apps':
      return handleGetCategoryApps(a);
    case 'get_latest_catalog_apps':
      return handleGetLatestCatalogApps(a);
    case 'scan_and_match_local_apps':
      return handleScanAndMatchLocalApps();
    case 'list_unavailable_links':
      return [];
    case 'forget_unavailable_link':
      return false;
    case 'import_matched_apps':
      return handleImportMatchedApps(a);
    case 'record_search_query':
      return handleRecordSearchQuery(a);
    case 'get_search_history':
      return handleGetSearchHistory();
    case 'clear_search_history':
      return handleClearSearchHistory();
    case 'remove_search_query':
      return handleRemoveSearchQuery(a);
    case 'record_app_view':
      return handleRecordAppView(a);
    case 'get_recently_viewed_apps':
      return handleGetRecentlyViewedApps();
    case 'sync_catalog':
      return handleSyncCatalog();
    case 'get_startup_snapshot':
      return {
        generation: ++startupGeneration,
        settings: handleGetSettings(resolveDemoDisplayDefaults()),
        favorites: handleGetFavorites(),
        watched: handleGetWatchedApps(),
        watch_notifications: handleGetWatchNotifications(),
        update_rules: handleGetUpdateRules(),
        custom_apps: handleListCustomApps({ includeArchived: true }),
        cached_updates: handleGetCachedUpdates(),
        oauth_user: handleGetOAuthUser(),
        downloads: [],
        host_quotas: [],
      } satisfies StartupSnapshot;
    case 'get_startup_catalog_sync_token':
      return null;
    case 'acknowledge_startup_catalog_sync':
      return false;
    case 'get_platforms_lite_batch': {
      const grouped = new Map<string, PlatformLiteBatchItem>();
      for (const raw of Array.isArray(a.ids) ? a.ids : []) {
        if (typeof raw !== 'string' || !raw.trim()) continue;
        const input = raw.trim();
        const canonical = canonicalAppId(input);
        const id = canonical ?? input.toLowerCase();
        const previous = grouped.get(id);
        if (previous) {
          if (!previous.input_ids.includes(input)) previous.input_ids.push(input);
          continue;
        }
        const result = canonical ? handleGetPlatformsLite({ id }) : undefined;
        grouped.set(id, result
          ? { id, input_ids: [input], result,
              outcome: result.is_stale ? 'temporary_other' : result.platforms.length ? 'known' : 'confirmed_other' }
          : { id, input_ids: [input], outcome: 'temporary_other', error: 'invalid repository id' });
      }
      return [...grouped.values()];
    }
    case 'consume_startup_catalog_synced':
      return false;
    case 'get_or_fetch_icon':
      return handleGetOrFetchIcon(a);
    case 'cycle_app_icon':
    case 'restore_or_fetch_icon_cycle':
      return handleGetAppIconCycle(a, cmd);
    case 'prepare_readme':
      return { markdown: String(a.markdown ?? ''), headings: [] };
    case 'get_readme_variants':
      return handleGetReadmeVariants(a);

    // 安装生命周期 / 本地应用 / 更新
    case 'cached_card_actions':
      // The browser demo has no desktop package manager or cached host capabilities.
      return {};
    case 'get_installed_apps':
      return handleGetInstalledApps();
    case 'install_app':
      return handleInstallApp(a);
    case 'download_progress_snapshot':
      return []; // Demo emits its progress directly; it has no persistent queue.
    case 'download_asset':
      return handleDownloadAsset(a);
    case 'cancel_download':
      return handleCancelDownload(a);
    case 'show_file_in_folder':
      return handleShowFileInFolder();
    case 'open_folder':
      return handleOpenFolder();
    case 'uninstall_app':
      return handleUninstallApp(a);
    case 'uninstall_history_page':
    case 'preview_file_consent':
    case 'preview_action':
    case 'apply_action':
    case 'revoke_review':
    case 'tool_options':
    case 'launch_terminal':
    case 'preview_install_dir':
    case 'rescan_leftovers':
    case 'clean_leftovers':
    case 'open_leftover_directory':
      return handleDemoLifecycle(cmd, a);
    case 'unmanage_app':
      return handleUnmanageApp(a);
    case 'has_kept_backups':
      return false;
    case 'clear_kept_backups':
      return { removed: 0, failed: 0 };
    case 'open_installed_apps_settings':
      return true;
    case 'launch_app':
      return handleLaunchApp();
    case 'probe_app_version':
      return handleProbeAppVersion(a);
    case 'set_app_version':
      return handleSetAppVersion(a);
    case 'client_update_check':
    case 'client_update_download':
    case 'client_update_cancel':
    case 'client_update_restart':
      return handleClientUpdate(cmd, a);
    case 'check_for_updates':
      return { items: handleCheckForUpdates(), unconfirmed: 0, rate_limited: false };
    case 'get_cached_updates':
      return handleGetCachedUpdates();
    case 'get_update_rules':
      return handleGetUpdateRules();
    case 'set_app_skip_version':
      return handleSetAppSkipVersion(a);
    case 'set_app_frozen':
      return handleSetAppFrozen(a);
    case 'set_app_hidden':
      return handleSetAppHidden(a);
    case 'select_folder':
      return handleSelectFolder();

    // 收录草稿域
    case 'list_custom_apps':
      return handleListCustomApps(a);
    case 'move_in_to_draft':
      return handleMoveInToDraft(a);
    case 'draft_from_repo':
      return handleDraftFromRepo(a);
    case 'save_custom_app':
      return handleSaveCustomApp(a);
    case 'delete_custom_app':
      return handleDeleteCustomApp(a);
    case 'mark_submitted':
      return handleMarkCustomSubmitted(a);
    case 'collect_local_app':
      return handleCollectLocalApp(a);
    case 'revert_collected_to_draft':
      return handleRevertCollectedApp(a);
    case 'withdraw_submitted':
      return handleWithdrawSubmitted(a);
    case 'get_custom_app_pr_url':
      return handleGetCustomAppPrUrl(a);
    case 'get_custom_app_pr_payload':
      return handleGetCustomAppPrPayload(a);
    case 'get_license_allowlist':
      return handleGetLicenseAllowlist();
    case 'validate_custom_draft':
      return handleValidateCustomDraft(a);

    // 设置 / 代理 / 系统
    case 'switch_mirror':
      return handleSwitchMirror(a);
    case 'test_proxy':
      return handleTestProxy();
    case 'get_trend_board':
      return handleGetTrendBoard(a);
    case 'get_runtime_config':
      return handleGetRuntimeConfig();
    case 'get_settings':
      return handleGetSettings(resolveDemoDisplayDefaults());
    case 'save_setting':
      return handleSaveSetting(a);
    case 'list_custom_scan_dirs':
      return handleListCustomScanDirs();
    case 'save_custom_scan_dirs':
      return handleSaveCustomScanDirs(a);
    case 'handle_deep_link':
      return handleHandleDeepLink(a);
    case 'get_cli_deep_link':
      return handleGetCliDeepLink();
    case 'import_user_data':
      return handleImportUserData();
    case 'export_backup_to':
      return handleExportBackupTo(a);
    case 'ui_prefs_get':
      return handleUiPrefsGet(a);
    case 'ui_prefs_set':
      return handleUiPrefsSet(a);
    case 'list_host_quotas':
      return [];
    case 'zlog_get_dir':
      return handleZlogGetDir();
    case 'zlog_export_bundle':
      return handleZlogExportBundle();
    case 'open_url':
      return handleOpenUrl(a);

    // 社交 / 认证 / 关注
    case 'get_favorites':
      return handleGetFavorites();
    case 'get_favorite_entries':
      return handleGetFavoriteEntries();
    case 'add_favorite':
      return handleAddFavorite(a);
    case 'toggle_favorite':
      return handleToggleFavorite(a);
    case 'get_developer_profile':
      return handleGetDeveloperProfile(a);
    case 'list_github_starred':
      return handleListGithubStarred(a);
    case 'get_starred_feed_cache':
      return handleGetStarredFeedCache(a);
    case 'save_starred_feed_cache':
      return handleSaveStarredFeedCache(a);
    case 'get_watched_apps':
      return handleGetWatchedApps();
    case 'watch_app':
      return handleWatchApp(a);
    case 'unwatch_app':
      return handleUnwatchApp(a);
    case 'get_watch_notifications':
      return handleGetWatchNotifications();
    case 'check_watched_updates':
      return { items: handleCheckWatchedUpdates(a), unconfirmed: 0, rate_limited: false };
    case 'get_dismissed_watch_notifications':
      return handleGetDismissedWatchNotifications();
    case 'dismiss_watch_notification':
      return handleDismissWatchNotification(a);
    case 'restore_watch_notification':
      return handleRestoreWatchNotification(a);
    case 'oauth_device_start':
      return handleOAuthDeviceStart();
    case 'oauth_device_poll':
      return handleOAuthDevicePoll();
    case 'get_oauth_user':
      return handleGetOAuthUser();
    case 'oauth_logout':
      demoPlugins.logout();
      return handleOAuthLogout();
    case 'repository_star':
      if (a.desired === true) handleStarApp(a);
      if (a.desired === false) handleUnstarApp(a);
      return { starred: handleFetchStarredStatus(a), stars: null, in_list: false };
    case 'star_app':
      return handleStarApp(a);
    case 'unstar_app':
      return handleUnstarApp(a);
    case 'fetch_starred_status':
      return handleFetchStarredStatus(a);
    case 'check_github_following':
      return handleCheckGithubFollowing();
    case 'follow_github_user':
      return handleFollowGithubUser();
    case 'unfollow_github_user':
      return handleUnfollowGithubUser();

    case 'get_launchpad_feed':
      return handleGetLaunchpadFeed(a);
    case 'sync_launchpad_discussions':
      return handleSyncLaunchpadDiscussions(a);
    case 'get_launchpad_discussion':
      return handleGetLaunchpadDiscussion(a);
    case 'add_launchpad_comment':
      return handleAddLaunchpadComment(a);
    case 'toggle_launchpad_upvote':
      return handleToggleLaunchpadUpvote(a);
    case 'toggle_launchpad_comment_upvote':
      return handleToggleLaunchpadCommentUpvote(a);
    case 'toggle_launchpad_reaction':
      return handleToggleLaunchpadReaction(a);
    case 'build_launchpad_issue_url':
      return handleBuildLaunchpadIssueUrl(a);
    case 'validate_launchpad_invites':
      return handleValidateLaunchpadInvites(a);
    case 'preflight_launchpad_submission':
      return handlePreflightLaunchpadSubmission(a);

    default:
      warnOnce(cmd);
      if (LIST_FALLBACK.has(cmd)) return [];
      if (cmd === 'import_matched_apps') return 0;
      return null;
  }
}

// 安装器（幂等，必须在 services/api 计算 isTauri 之前运行）

export function installDemoMock(): void {
  if (typeof window === 'undefined') return;
  const w = window as unknown as Record<string, unknown>;
  if (w['__YEZI_DEMO_MOCK__']) return;

  // 在 browserLockdown 劫持 window.open 之前捕获原生 opener，
  // 从而使 Demo 的 `open_url` 仍可为外部链接打开真实的标签页。
  try {
    if (typeof w['__YEZI_DEMO_NATIVE_OPEN__'] !== 'function' && typeof window.open === 'function') {
      w['__YEZI_DEMO_NATIVE_OPEN__'] = window.open.bind(window);
    }
  } catch {
    // 忽略异常
  }

  hydrateDemoStore();

  if (
    DEMO_DISPLAY_DEFAULTS_MARKER !==
    `yezi:demo:display-defaults:ui_scale=${DEMO_UI_SCALE}:font_size=${DEMO_FONT_SIZE}`
  ) {
    throw new Error('[demo-mock] display-defaults marker drifted from DEMO_UI_SCALE / DEMO_FONT_SIZE');
  }

  const internals = {
    invoke: (cmd: string, args?: unknown) => demoInvoke(cmd, args),
    transformCallback: (cb?: (data: unknown) => void, once = false) => demoTransformCallback(cb, once),
    unregisterCallback: (id: number) => demoUnregisterCallback(id),
    runCallback: (id: number, data: unknown) => demoRunCallback(id, data),
    callbacks: demoCallbacks,
    metadata: {
      currentWindow: { label: 'main' },
      currentWebview: { windowLabel: 'main', label: 'main' },
    },
    convertFileSrc: (filePath: string, protocol = 'asset') => {
      try {
        return `${protocol}://localhost/${encodeURIComponent(filePath)}`;
      } catch {
        return filePath;
      }
    },
  };

  w['__TAURI_INTERNALS__'] = internals;
  (w as Record<string, unknown>)['__TAURI_EVENT_PLUGIN_INTERNALS__'] = {
    unregisterListener: (event: string, eventId: number) => demoUnregisterListener(event, eventId),
  };
  try {
    w['__YEZI_DEMO_DISPLAY_DEFAULTS__'] = DEMO_DISPLAY_DEFAULTS_MARKER;
  } catch {
    // 忽略异常——标记仅用于方便构建后 grep 检索，属于尽力而为（best-effort）
  }
  w['__YEZI_DEMO_MOCK__'] = true;
}

if (typeof window !== 'undefined') {
  try {
    const flag = (import.meta as unknown as { env?: Record<string, unknown> }).env?.['VITE_DEMO'];
    if (flag) installDemoMock();
  } catch {
    // 绝不阻断模块求值流程
  }
}
