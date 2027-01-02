import type { AppSettings, AppSummary, ReadmeVariant } from '../types';
import { PROJECT_CONFIG } from '../config/projectConfig';
import * as catalogApi from './api/catalog';
import * as installerApi from './api/installer';
import * as launchpadApi from './api/launchpad';
import * as pluginsApi from './api/plugins';
import * as settingsApi from './api/settings';
import * as socialApi from './api/social';
import { isTauri, tauriInvoke } from './api/client';

export { isTauri, tauriInvoke };
export { readInstallApproval, UNVERIFIED_ASSET_MARKER, DOWNLOAD_CANCELLED_MARKER, isCancelledDownloadError } from './api/installer';
export type { ReadmeVariant };

/** 分类页 / 最新入库页的后端分页结果。 */
export interface FeedPageResult {
  items: AppSummary[];
  total: number;
  has_more: boolean;
  /** 平台预过滤前的全部非隐藏 ID（后端带出时透出）。 */
  matched_ids?: string[];
}

export type FeedPageRaw = {
  items?: AppSummary[];
  total?: number;
  has_more?: boolean;
  matched_ids?: string[];
} | null | undefined;

export interface ReadmeVariantsResult {
  variants: ReadmeVariant[];
  /** 有语言没有读到的原因。结果不完整，不能缓存。 */
  failure?: string;
}

/** 平台轻量回填结果；`is_stale` 为 true 时视为降级数据，不能确认 Other。 */
export interface PlatformsLiteResult {
  id: string;
  is_private?: boolean;
  platforms: string[];
  from_cache?: boolean;
  is_stale?: boolean | null;
}

export interface PlatformLiteBatchItem {
  outcome: 'known' | 'confirmed_other' | 'temporary_other';
  id: string;
  input_ids: string[];
  result?: PlatformsLiteResult;
  error?: string;
}

export interface AppIconCycleResult {
  url: string;
  level: number;
  source?: string;
  // 后端规范字段（snake_case，调用方按需直读 `remote_url` 等）。
  remote_url?: string;
  is_fallback?: boolean;
  total_levels?: number;
  is_cataloged?: boolean;
}

/** 全部 Tauri 命令名的唯一来源。 */
export const CMD = {
  pluginAction: 'plugin_action',
  pluginReference: 'plugin_reference',
  pluginPreview: 'plugin_preview',
  search: 'search_apps',
  searchOnline: 'search_apps_online',
  enrichTrendRepos: 'enrich_trend_repos',
  cachedCardActions: 'cached_card_actions',
  getAppDetails: 'get_app_details',
  getSimilarApps: 'get_similar_apps',
  buildCollectionDeepLink: 'build_collection_deeplink',
  resolveCollectionApps: 'resolve_collection_apps',
  getCachedAppDetailsBatch: 'get_cached_app_details_batch',
  getConfirmedIconsBatch: 'get_confirmed_icons_batch',
  getRepoCardsBatch: 'get_repo_cards_batch',
  getSearchListCache: 'get_search_list_cache',
  saveSearchListCache: 'save_search_list_cache',
  getPlatformsLite: 'get_platforms_lite',
  getPlatformsLiteBatch: 'get_platforms_lite_batch',
  getStartupSnapshot: 'get_startup_snapshot',
  getStartupCatalogSyncToken: 'get_startup_catalog_sync_token',
  acknowledgeStartupCatalogSync: 'acknowledge_startup_catalog_sync',
  getInstalledApps: 'get_installed_apps',
  installApp: 'install_app',
  downloadAsset: 'download_asset',
  downloadProgressSnapshot: 'download_progress_snapshot',
  cancelDownload: 'cancel_download',
  showFileInFolder: 'show_file_in_folder',
  openFolder: 'open_folder',
  uninstallApp: 'uninstall_app',
  uninstallHistory: 'uninstall_history_page',
  revokeReview: 'revoke_review',
  previewFileConsent: 'preview_file_consent',
  previewAction: 'preview_action',
  applyAction: 'apply_action',
  toolOptions: 'tool_options',
  launchTerminal: 'launch_terminal',
  previewInstallDir: 'preview_install_dir',
  rescanLeftovers: 'rescan_leftovers',
  cleanLeftovers: 'clean_leftovers',
  openLeftoverDirectory: 'open_leftover_directory',
  unmanageApp: 'unmanage_app',
  hasKeptBackups: 'has_kept_backups',
  clearKeptBackups: 'clear_kept_backups',
  openInstalledAppsSettings: 'open_installed_apps_settings',
  launchApp: 'launch_app',
  probeAppVersion: 'probe_app_version',
  setAppVersion: 'set_app_version',
  checkForUpdates: 'check_for_updates',
  clientUpdateCheck: 'client_update_check',
  clientUpdateDownload: 'client_update_download',
  clientUpdateCancel: 'client_update_cancel',
  clientUpdateRestart: 'client_update_restart',
  getCachedUpdates: 'get_cached_updates',
  switchMirror: 'switch_mirror',
  testProxy: 'test_proxy',
  getTrendBoard: 'get_trend_board',
  zlogGetDir: 'zlog_get_dir',
  zlogExportBundle: 'zlog_export_bundle',
  getRuntimeConfig: 'get_runtime_config',
  getSettings: 'get_settings',
  saveSetting: 'save_setting',
  getFavorites: 'get_favorites',
  getFavoriteEntries: 'get_favorite_entries',
  addFavorite: 'add_favorite',
  toggleFavorite: 'toggle_favorite',
  getCategoryApps: 'get_category_apps',
  getLatestCatalogApps: 'get_latest_catalog_apps',
  getLaunchpadFeed: 'get_launchpad_feed',
  syncLaunchpadDiscussions: 'sync_launchpad_discussions',
  getLaunchpadDiscussion: 'get_launchpad_discussion',
  addLaunchpadComment: 'add_launchpad_comment',
  toggleLaunchpadUpvote: 'toggle_launchpad_upvote',
  toggleLaunchpadCommentUpvote: 'toggle_launchpad_comment_upvote',
  toggleLaunchpadReaction: 'toggle_launchpad_reaction',
  buildLaunchpadIssueUrl: 'build_launchpad_issue_url',
  validateLaunchpadInvites: 'validate_launchpad_invites',
  preflightLaunchpadSubmission: 'preflight_launchpad_submission',
  getAffinityProfileSummary: 'get_affinity_profile_summary',
  getFeaturedPage: 'get_featured_page',
  saveInterestSeeds: 'save_interest_seeds',
  dismissFeatured: 'dismiss_featured',
  clearFeedFeedback: 'clear_feed_feedback',
  scanAndMatchLocalApps: 'scan_and_match_local_apps',
  listUnavailableLinks: 'list_unavailable_links',
  forgetUnavailableLink: 'forget_unavailable_link',
  importMatchedApps: 'import_matched_apps',
  listCustomScanDirs: 'list_custom_scan_dirs',
  saveCustomScanDirs: 'save_custom_scan_dirs',
  getUpdateRules: 'get_update_rules',
  setAppSkipVersion: 'set_app_skip_version',
  setAppFrozen: 'set_app_frozen',
  setAppHidden: 'set_app_hidden',
  getDeveloperProfile: 'get_developer_profile',
  listGithubStarred: 'list_github_starred',
  getStarredFeedCache: 'get_starred_feed_cache',
  saveStarredFeedCache: 'save_starred_feed_cache',
  syncAffinitySignals: 'sync_affinity_signals',
  recordSearchQuery: 'record_search_query',
  getSearchHistory: 'get_search_history',
  clearSearchHistory: 'clear_search_history',
  removeSearchQuery: 'remove_search_query',
  recordAppView: 'record_app_view',
  getRecentlyViewedApps: 'get_recently_viewed_apps',
  handleDeepLink: 'handle_deep_link',
  getCliDeepLink: 'get_cli_deep_link',
  syncCatalog: 'sync_catalog',
  consumeStartupCatalogSynced: 'consume_startup_catalog_synced',
  selectFolder: 'select_folder',
  getOrFetchIcon: 'get_or_fetch_icon',
  cycleAppIcon: 'cycle_app_icon',
  restoreOrFetchIconCycle: 'restore_or_fetch_icon_cycle',
  prepareReadme: 'prepare_readme',
  getReadmeVariants: 'get_readme_variants',
  fetchOrCacheAssetUrl: 'fetch_or_cache_asset_url',
  getWatchedApps: 'get_watched_apps',
  watchApp: 'watch_app',
  unwatchApp: 'unwatch_app',
  getWatchNotifications: 'get_watch_notifications',
  checkWatchedUpdates: 'check_watched_updates',
  dismissWatchNotification: 'dismiss_watch_notification',
  getDismissedWatchNotifications: 'get_dismissed_watch_notifications',
  restoreWatchNotification: 'restore_watch_notification',
  oauthDeviceStart: 'oauth_device_start',
  oauthDevicePoll: 'oauth_device_poll',
  getOAuthUser: 'get_oauth_user',
  oauthLogout: 'oauth_logout',
  repositoryStar: 'repository_star',
  starApp: 'star_app',
  unstarApp: 'unstar_app',
  fetchStarredStatus: 'fetch_starred_status',
  checkGithubFollowing: 'check_github_following',
  followGithubUser: 'follow_github_user',
  unfollowGithubUser: 'unfollow_github_user',
  importUserData: 'import_user_data',
  exportBackupTo: 'export_backup_to',
  validateCustomDraft: 'validate_custom_draft',
  listHostQuotas: 'list_host_quotas',
  uiPrefsGet: 'ui_prefs_get',
  uiPrefsSet: 'ui_prefs_set',
  openUrl: 'open_url',
  listCustomApps: 'list_custom_apps',
  moveInToDraft: 'move_in_to_draft',
  draftFromRepo: 'draft_from_repo',
  saveCustomApp: 'save_custom_app',
  deleteCustomApp: 'delete_custom_app',
  markCustomSubmitted: 'mark_submitted',
  collectLocalApp: 'collect_local_app',
  revertCollectedApp: 'revert_collected_to_draft',
  withdrawSubmitted: 'withdraw_submitted',
  getCustomAppPrUrl: 'get_custom_app_pr_url',
  getCustomAppPrPayload: 'get_custom_app_pr_payload',
  getLicenseAllowlist: 'get_license_allowlist',
} as const;

export const DEFAULT_SETTINGS: AppSettings = {
  theme: 'dark',
  language: 'zh-CN',
  ui_scale: '100',
  font_size: '14',
  portable_dir: '%LOCALAPPDATA%\\Programs\\yezi-apps',
  shared_dir: '~/.local/bin',
  download_dir: '~/Downloads',
  active_mirror: 'direct',
  launch_on_startup: false,
  update_frequency: 'startup',
  detail_cache_ttl_minutes: PROJECT_CONFIG.cache.detailTtlMinutes,
  catalog_source_urls: '[]',
  watch_notify_frequency: 'daily',
};

/** 在线搜索默认页大小（与后端配置对齐，直查单条只返回 1 条）。 */
export const ONLINE_SEARCH_PER_PAGE = PROJECT_CONFIG.limits.onlineSearchPageSize;

export const tauriApi = {
  pluginAction: pluginsApi.pluginAction,
  pluginReference: pluginsApi.pluginReference,
  choosePlugin: pluginsApi.choosePlugin,
  observePlugins: pluginsApi.observePlugins,
  // Catalog / Discovery / Details
  searchApps: catalogApi.searchApps,
  getAffinityProfileSummary: catalogApi.getAffinityProfileSummary,
  syncAffinitySignals: catalogApi.syncAffinitySignals,
  getFeaturedPage: catalogApi.getFeaturedPage,
  saveInterestSeeds: catalogApi.saveInterestSeeds,
  dismissFeatured: catalogApi.dismissFeatured,
  clearFeedFeedback: catalogApi.clearFeedFeedback,
  searchAppsOnline: catalogApi.searchAppsOnline,
  enrichTrendRepos: catalogApi.enrichTrendRepos,
  onIconReady: catalogApi.onIconReady,
  onCatalogSynced: catalogApi.onCatalogSynced,
  consumeStartupCatalogSynced: catalogApi.consumeStartupCatalogSynced,
  cachedCardActions: installerApi.cachedCardActions,
  getAppDetails: catalogApi.getAppDetails,
  getSimilarApps: catalogApi.getSimilarApps,
  buildCollectionDeepLink: catalogApi.buildCollectionDeepLink,
  resolveCollectionApps: catalogApi.resolveCollectionApps,
  getCachedAppDetailsBatch: catalogApi.getCachedAppDetailsBatch,
  getConfirmedIconsBatch: catalogApi.getConfirmedIconsBatch,
  getRepoCardsBatch: catalogApi.getRepoCardsBatch,
  getSearchListCache: catalogApi.getSearchListCache,
  saveSearchListCache: catalogApi.saveSearchListCache,
  getPlatformsLite: catalogApi.getPlatformsLite,
  getPlatformsLiteBatch: catalogApi.getPlatformsLiteBatch,
  getStartupSnapshot: settingsApi.getStartupSnapshot,
  getStartupCatalogSyncToken: settingsApi.getStartupCatalogSyncToken,
  acknowledgeStartupCatalogSync: settingsApi.acknowledgeStartupCatalogSync,
  prepareReadme: catalogApi.prepareReadme,
  getReadmeVariants: catalogApi.getReadmeVariants,
  fetchOrCacheAssetUrl: catalogApi.fetchOrCacheAssetUrl,
  getCategoryApps: catalogApi.getCategoryApps,
  getLatestCatalogApps: catalogApi.getLatestCatalogApps,
  scanAndMatchLocalApps: catalogApi.scanAndMatchLocalApps,
  listUnavailableLinks: catalogApi.listUnavailableLinks,
  forgetUnavailableLink: catalogApi.forgetUnavailableLink,
  importMatchedApps: catalogApi.importMatchedApps,
  recordSearchQuery: catalogApi.recordSearchQuery,
  getSearchHistory: catalogApi.getSearchHistory,
  clearSearchHistory: catalogApi.clearSearchHistory,
  removeSearchQuery: catalogApi.removeSearchQuery,
  recordAppView: catalogApi.recordAppView,
  getRecentlyViewedApps: catalogApi.getRecentlyViewedApps,
  syncCatalog: catalogApi.syncCatalog,
  listCustomApps: catalogApi.listCustomApps,
  moveInToDraft: catalogApi.moveInToDraft,
  draftFromRepo: catalogApi.draftFromRepo,
  saveCustomApp: catalogApi.saveCustomApp,
  deleteCustomApp: catalogApi.deleteCustomApp,
  markCustomSubmitted: catalogApi.markCustomSubmitted,
  collectLocalApp: catalogApi.collectLocalApp,
  revertCollectedApp: catalogApi.revertCollectedApp,
  withdrawSubmitted: catalogApi.withdrawSubmitted,
  getCustomAppPrUrl: catalogApi.getCustomAppPrUrl,
  getCustomAppPrPayload: catalogApi.getCustomAppPrPayload,
  getLicenseAllowlist: catalogApi.getLicenseAllowlist,
  validateCustomDraft: catalogApi.validateCustomDraft,
  getOrFetchIcon: catalogApi.getOrFetchIcon,
  cycleAppIcon: catalogApi.cycleAppIcon,
  restoreOrFetchIconCycle: catalogApi.restoreOrFetchIconCycle,

  // Installer / Apps / Updates
  getInstalledApps: installerApi.getInstalledApps,
  reconciledInstallAttempts: installerApi.reconciledInstallAttempts,
  installApp: installerApi.installApp,
  downloadAsset: installerApi.downloadAsset,
  cancelDownload: installerApi.cancelDownload,
  showFileInFolder: installerApi.showFileInFolder,
  openFolder: installerApi.openFolder,
  uninstallApp: installerApi.uninstallApp,
  uninstallHistory: installerApi.uninstallHistory,
  previewUninstall: installerApi.previewUninstall,
  revokeReview: installerApi.revokeReview,
  previewFileConsent: installerApi.previewFileConsent,
  previewAction: installerApi.previewAction,
  applyAction: installerApi.applyAction,
  toolOptions: installerApi.toolOptions,
  launchTerminal: installerApi.launchTerminal,
  previewInstallDir: installerApi.previewInstallDir,
  rescanLeftovers: installerApi.rescanLeftovers,
  cleanLeftovers: installerApi.cleanLeftovers,
  openLeftoverDirectory: installerApi.openLeftoverDirectory,
  unmanageApp: installerApi.unmanageApp,
  hasKeptBackups: installerApi.hasKeptBackups,
  clearKeptBackups: installerApi.clearKeptBackups,
  openInstalledAppsSettings: installerApi.openInstalledAppsSettings,
  launchApp: installerApi.launchApp,
  probeAppVersion: installerApi.probeAppVersion,
  setAppVersion: installerApi.setAppVersion,
  checkForUpdates: installerApi.checkForUpdates,
  getCachedUpdates: installerApi.getCachedUpdates,
  onUpdateItemFound: installerApi.onUpdateItemFound,
  onUpdateCheckProgress: installerApi.onUpdateCheckProgress,
  onUpdateCheckFinished: installerApi.onUpdateCheckFinished,
  onDownloadProgress: installerApi.onDownloadProgress,
  getUpdateRules: installerApi.getUpdateRules,
  setAppSkipVersion: installerApi.setAppSkipVersion,
  setAppFrozen: installerApi.setAppFrozen,
  setAppHidden: installerApi.setAppHidden,
  selectFolder: installerApi.selectFolder,

  // Settings / Proxy / System
  switchMirror: settingsApi.switchMirror,
  testProxy: settingsApi.testProxy,
  getTrendBoard: catalogApi.getTrendBoard,
  getRuntimeConfig: settingsApi.getRuntimeConfig,
  getSettings: settingsApi.getSettings,
  saveSetting: settingsApi.saveSetting,
  listCustomScanDirs: settingsApi.listCustomScanDirs,
  saveCustomScanDirs: settingsApi.saveCustomScanDirs,
  handleDeepLink: settingsApi.handleDeepLink,
  getCliDeepLink: settingsApi.getCliDeepLink,
  importUserData: settingsApi.importUserData,
  exportBackupTo: settingsApi.exportBackupTo,
  listHostQuotas: settingsApi.listHostQuotas,
  onQuotaUpdated: settingsApi.onQuotaUpdated,
  uiPrefsGet: settingsApi.uiPrefsGet,
  uiPrefsSet: settingsApi.uiPrefsSet,
  openUrl: settingsApi.openUrl,

  // Social / Auth / Watched
  getFavorites: socialApi.getFavorites,
  getFavoriteEntries: socialApi.getFavoriteEntries,
  addFavorite: socialApi.addFavorite,
  toggleFavorite: socialApi.toggleFavorite,
  getDeveloperProfile: socialApi.getDeveloperProfile,
  listGithubStarred: socialApi.listGithubStarred,
  getStarredFeedCache: socialApi.getStarredFeedCache,
  saveStarredFeedCache: socialApi.saveStarredFeedCache,
  getWatchedApps: socialApi.getWatchedApps,
  watchApp: socialApi.watchApp,
  unwatchApp: socialApi.unwatchApp,
  getWatchNotifications: socialApi.getWatchNotifications,
  checkWatchedUpdates: socialApi.checkWatchedUpdates,
  dismissWatchNotification: socialApi.dismissWatchNotification,
  getDismissedWatchNotifications: socialApi.getDismissedWatchNotifications,
  restoreWatchNotification: socialApi.restoreWatchNotification,
  onWatchUpdated: socialApi.onWatchUpdated,
  onResyncSnapshot: socialApi.onResyncSnapshot,
  onOAuthExpired: socialApi.onOAuthExpired,
  oauthDeviceStart: socialApi.oauthDeviceStart,
  oauthDevicePoll: socialApi.oauthDevicePoll,
  getOAuthUser: socialApi.getOAuthUser,
  oauthLogout: socialApi.oauthLogout,
  repositoryStar: socialApi.repositoryStar,
  starApp: socialApi.starApp,
  unstarApp: socialApi.unstarApp,
  fetchStarredStatus: socialApi.fetchStarredStatus,
  checkGithubFollowing: socialApi.checkGithubFollowing,
  followGithubUser: socialApi.followGithubUser,
  unfollowGithubUser: socialApi.unfollowGithubUser,

  // Launchpad（广场）
  getLaunchpadFeed: launchpadApi.getLaunchpadFeed,
  syncLaunchpadDiscussions: launchpadApi.syncLaunchpadDiscussions,
  getLaunchpadDiscussion: launchpadApi.getLaunchpadDiscussion,
  addLaunchpadComment: launchpadApi.addLaunchpadComment,
  toggleLaunchpadUpvote: launchpadApi.toggleLaunchpadUpvote,
  toggleLaunchpadCommentUpvote: launchpadApi.toggleLaunchpadCommentUpvote,
  toggleLaunchpadReaction: launchpadApi.toggleLaunchpadReaction,
  buildLaunchpadIssueUrl: launchpadApi.buildLaunchpadIssueUrl,
  validateLaunchpadInvites: launchpadApi.validateLaunchpadInvites,
  preflightLaunchpadSubmission: launchpadApi.preflightLaunchpadSubmission,

  // Diagnostics / Logs
  getLogDir: settingsApi.getLogDir,
  exportLogBundle: settingsApi.exportLogBundle,
};
