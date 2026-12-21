import { VirtualFeed } from './shared/VirtualFeed';
import '../styles/components-manage.css';
import React, { useEffect, useMemo, useRef, useState } from 'react';
import { CountBadge } from '../components/CountBadge';
import { useReportPlatformCounts } from '../app/hooks/useReportPlatformCounts';
import { useTranslation } from 'react-i18next';
import '../i18n';
import {
  AlertTriangle,
  ArrowRight,
  ArrowUpDown,
  Check,
  CheckCircle2,
  Copy,
  DownloadCloud,
  FolderOpen,
  EyeOff,
  Lock,
  MoreHorizontal,
  Package,
  Pencil,
  RotateCcw,
  ScanLine,
  Search,
  Share2,
  Shield,
} from 'lucide-react';
import {
  AppSummary,
  DownloadTaskItem,
  InstalledApp,
  isInstalledVersionEditable,
  UpdateCheckProgressPayload,
  UpdateItem,
  UpdateRule,
} from '../types';
import { InlineNotice } from '../components/InlineNotice';
import { EmptyState } from '../components/EmptyState';
import { EMPTY_IDS, FilterEmptyState, ViewShell, resolvePlatformReset } from './ViewShell';
import { libraryFields, useAppContextProps, type AppContextProps } from '../app/AppContext';
import type { MyAppsState } from '../app/hooks/useMyAppsState';
import type { PlatformId } from '../lib/platformFilter';
import { selectPlatformCounts, type InstalledPlatformRow } from '../app/selectors';
import {
  copyTextToClipboard,
  formatAppDate,
  resolveAppIconInfo,
  resolveInstalledAppName,
} from '../utils/appHelper';
import {
  InstalledItemActions,
  type ConfirmActionKind,
  type RowUpdateActions,
} from './InstalledView/InstalledItemActions';
import { rowClickHandler } from './manage/rowClick';
import { PathText } from './InstalledView/PathText';
import { InlineVersionEditor } from './InstalledView/InlineVersionEditor';
import { useDownloadTaskRows } from '../services/downloadTasksStore';
import { CheckProgressBanner } from './InstalledView/CheckProgressBanner';
import { DownloadTaskRow } from './InstalledView/DownloadTaskRow';
import { lazyNamed } from '../lib/lazyNamed';
import { queueAssembledRowIcons } from '../services/iconStore';
import { normalizeId, parseCanonicalCoord } from '../services/normalizeId';
import { AppIconFrame } from '../components/AppIconFrame';
import { ManageHeader } from './manage/ManageHeader';
import { ManageFilterBar, type ManageFilterTab } from './manage/ManageFilterBar';
import { ManageMenuItem } from './manage/ManageMenuItem';
import { FlyoutMenu } from '../components/FlyoutMenu';
import {
  buildCatalogLookup,
  buildRulesMap,
  buildUpdatesMap,
  computeInstalledStats,
  filterAndSortDownloadTasks,
  inferInstalledFallbackPlatforms,
  selectUpdatableInstalled,
  filterAndSortInstalledApps,
  formatInstallMethodLabel,
  matchesInstalledSearch,
  type InstalledFilterTabId,
  type InstalledSortOrder,
} from './manage/manageModel';
import { DEFAULT_ICON_BG } from '../styles/tokens';

// 更新日志抽屉连同 Markdown 渲染（marked）单独分块，展开日志时才加载。
const ChangelogDrawer = lazyNamed(() => import('./InstalledView/ChangelogDrawer'), 'ChangelogDrawer');
const CollectionShareModal = lazyNamed(() => import('../components/CollectionShareModal'), 'CollectionShareModal');

const EMPTY_INSTALLED: InstalledApp[] = [];
const EMPTY_APPS: AppSummary[] = [];
const EMPTY_UPDATES: UpdateItem[] = [];
const EMPTY_RULES: UpdateRule[] = [];
const NOOP = () => {};

interface InstalledViewProps extends AppContextProps {
  /** 「我的应用」状态域整包注入；各平级属性仍可单独覆盖（供独立渲染与单测使用）。 */
  myApps?: MyAppsState;
  /** 一次性落点请求：为 true 时切到「有更新」签并清空搜索，随后调用 onFocusConsumed。 */
  focusUpdates?: boolean;
  onFocusConsumed?: () => void;
  installedApps?: InstalledApp[];
  apps?: AppSummary[];
  uninstallingAppIds?: Set<string>;
  downloadTasks?: DownloadTaskItem[];
  onCancelDownload?: (id: string) => Promise<void> | void;
  onDismissDownloadTask?: (id: string) => void;
  onClearFinishedDownloads?: () => void;
  onRetryDownloadTask?: (task: DownloadTaskItem) => void;
  onRevealDownloadFile?: (path: string) => void;
  /** 可用更新快照（读库或手动检查结果）；命中的已装行就地呈现版本差与更新动作。 */
  updates?: UpdateItem[];
  isChecking?: boolean;
  isUpdatingAll?: boolean;
  checkProgress?: UpdateCheckProgressPayload | null;
  /** 联网检查更新：本页唯一的网络入口。 */
  onCheckUpdates?: () => Promise<void>;
  onApplyUpdate?: (id: string) => Promise<void>;
  /** 批量更新：参数为当前「有更新」口径下的全部目标（不含被平台筛选或隐藏规则排除的项）。 */
  onBatchUpdateAll?: (targets: UpdateItem[]) => Promise<void>;
  onSkipVersion?: (id: string, version: string) => Promise<boolean | void>;
  onLaunch?: (id: string) => void;
  onPreviewUninstall?: (id: string) => void;
  onUnmanage?: (id: string) => void;
  /** 手动探测单个无静态版本源应用的版本（运行其主程序 `--version`）；返回是否成功。 */
  onProbeVersion?: (id: string) => Promise<boolean>;
  /** 手动设置或清空单个无静态版本源应用的版本号；返回是否成功。 */
  onSetVersion?: (id: string, version: string) => Promise<boolean>;
  onScanSystemApps?: () => void;
  updateRules?: UpdateRule[];
  /** 规则按钮角标；缺席时按 `updateRules.length` 计。 */
  updateRulesCount?: number;
  onToggleRuleFrozen?: (appId: string, isFrozen: boolean) => Promise<boolean | void>;
  onToggleRuleHidden?: (appId: string, isHidden: boolean) => Promise<boolean | void>;
  onOpenRules?: () => void;
  /** 初始加载错误（非空且列表为空时呈现错误卡，与空态区分）；重试经 onRetryLoad。 */
  loadError?: string | null;
  onRetryLoad?: () => void;
  /** 平台筛选前的已装总数：大于 0 而 `installedApps` 为空即「被平台筛空」，与真正未安装区分。 */
  totalInstalledCount?: number;
  /** 全部已装应用（未过平台筛选）的平台行，供侧栏平台分布上报。 */
  installedPlatformRows?: readonly InstalledPlatformRow[];
  /** 上报侧栏平台分布：未隐藏的已装应用；卸载时上报 null。 */
  onDisplayPlatformCounts?: (counts: Record<PlatformId, number> | null) => void;
}

const viewFields = libraryFields('installingIds', 'platformResolvedOtherIds', 'visibleAppsById');

const installedRowKey = (app: InstalledApp) => app.app_id;

export const InstalledView: React.FC<InstalledViewProps> = (props) => {
  const {
    myApps,
    focusUpdates = false,
    onFocusConsumed,
    installedApps: rawInstalledApps,
    apps = EMPTY_APPS,
    installingIds,
    uninstallingAppIds: rawUninstallingAppIds,
    downloadTasks: rawDownloadTasks,
    visibleAppsById,
    onCancelDownload: rawOnCancelDownload,
    onDismissDownloadTask: rawOnDismissDownloadTask,
    onClearFinishedDownloads: rawOnClearFinishedDownloads,
    onRetryDownloadTask: rawOnRetryDownloadTask,
    onRevealDownloadFile: rawOnRevealDownloadFile,
    updates: rawUpdates,
    isChecking: rawIsChecking,
    isUpdatingAll: rawIsUpdatingAll,
    checkProgress: rawCheckProgress,
    onCheckUpdates: rawOnCheckUpdates,
    onApplyUpdate: rawOnApplyUpdate,
    onBatchUpdateAll: rawOnBatchUpdateAll,
    onSkipVersion: rawOnSkipVersion,
    onOpenDetail,
    onLaunch: rawOnLaunch,
    onPreviewUninstall: rawOnPreviewUninstall,
    onUnmanage: rawOnUnmanage,
    onProbeVersion: rawOnProbeVersion,
    onSetVersion: rawOnSetVersion,
    onScanSystemApps,
    updateRules: rawUpdateRules,
    updateRulesCount,
    onToggleRuleFrozen: rawOnToggleRuleFrozen,
    onToggleRuleHidden: rawOnToggleRuleHidden,
    onOpenRules,
    loadError: rawLoadError,
    onRetryLoad: rawOnRetryLoad,
    totalInstalledCount: rawTotalInstalledCount,
    installedPlatformRows: rawInstalledPlatformRows,
    platformResolvedOtherIds = EMPTY_IDS,
    onResetPlatformFilter,
    onDisplayPlatformCounts,
  } = useAppContextProps(props, viewFields);
  const installedApps = rawInstalledApps ?? myApps?.filteredInstalledApps ?? EMPTY_INSTALLED;
  const effectiveInstallingIds = installingIds ?? myApps?.installingAppIds;
  const uninstallingAppIds = rawUninstallingAppIds ?? myApps?.uninstallingAppIds;
  const downloadTasksStore = rawDownloadTasks === undefined ? myApps?.downloadTasksStore : undefined;
  const taskRows = useDownloadTaskRows(downloadTasksStore);
  const downloadTasks = rawDownloadTasks ?? taskRows;
  const onCancelDownload = rawOnCancelDownload ?? myApps?.handleCancelDownload;
  const onDismissDownloadTask = rawOnDismissDownloadTask ?? myApps?.handleDismissDownloadTask;
  const onClearFinishedDownloads = rawOnClearFinishedDownloads ?? myApps?.handleClearFinishedDownloads;
  const onRetryDownloadTask = rawOnRetryDownloadTask ?? myApps?.handleRetryDownloadTask;
  const onRevealDownloadFile = rawOnRevealDownloadFile ?? myApps?.handleRevealDownloadFile;
  const updates = rawUpdates ?? myApps?.filteredUpdates ?? EMPTY_UPDATES;
  const isChecking = rawIsChecking ?? myApps?.isCheckingUpdates ?? false;
  const hasLiftedBatchState = rawIsUpdatingAll !== undefined || myApps !== undefined;
  const progressStore = rawCheckProgress === undefined ? myApps?.updateProgressStore : undefined;
  const onCheckUpdates = rawOnCheckUpdates ?? myApps?.checkUpdatesAndRefresh;
  const onApplyUpdate = rawOnApplyUpdate ?? myApps?.handleApplyUpdate;
  const onBatchUpdateAll = rawOnBatchUpdateAll ?? myApps?.handleBatchUpdateAll;
  const onSkipVersion = rawOnSkipVersion ?? myApps?.handleSkipVersion;
  const onLaunch = rawOnLaunch ?? myApps?.handleLaunchApp ?? NOOP;
  const onPreviewUninstall = rawOnPreviewUninstall ?? myApps?.requestUninstallPreview ?? NOOP;
  const onUnmanage = rawOnUnmanage ?? myApps?.handleUnmanageApp;
  const onProbeVersion = rawOnProbeVersion ?? myApps?.handleProbeVersion;
  const onSetVersion = rawOnSetVersion ?? myApps?.handleSetVersion;
  const updateRules = rawUpdateRules ?? myApps?.updateRules ?? EMPTY_RULES;
  const onToggleRuleFrozen = rawOnToggleRuleFrozen ?? myApps?.handleToggleRuleFrozen;
  const onToggleRuleHidden = rawOnToggleRuleHidden ?? myApps?.handleToggleRuleHidden;
  const loadError = rawLoadError !== undefined ? rawLoadError : (myApps?.installLoadError ?? null);
  const onRetryLoad = rawOnRetryLoad ?? myApps?.loadInstalledApps;
  const totalInstalledCount = rawTotalInstalledCount ?? myApps?.installedApps.length;
  const installedPlatformRows = rawInstalledPlatformRows ?? myApps?.installedPlatformRows;
  const { t, i18n } = useTranslation();
  const [pendingConfirm, setPendingConfirm] = useState<{ kind: ConfirmActionKind; id: string } | null>(null);
  const [probingIds, setProbingIds] = useState<ReadonlySet<string>>(() => new Set());
  const [editingVersionId, setEditingVersionId] = useState<string | null>(null);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const resetTimersRef = useRef(new Set<ReturnType<typeof setTimeout>>());
  useEffect(() => {
    const timers = resetTimersRef.current;
    return () => {
      timers.forEach(clearTimeout);
      timers.clear();
    };
  }, []);
  /** 二次确认与「已复制」态的自动复位；卸载时清理未触发的定时器。 */
  const resetLater = (reset: () => void, ms: number) => {
    const timer = setTimeout(() => {
      resetTimersRef.current.delete(timer);
      reset();
    }, ms);
    resetTimersRef.current.add(timer);
  };
  const [activeMenuId, setActiveMenuId] = useState<string | null>(null);
  const [isHeaderMenuOpen, setIsHeaderMenuOpen] = useState(false);
  const [activeTab, setActiveTab] = useState<InstalledFilterTabId>(
    focusUpdates ? 'updatable' : 'all',
  );
  const [searchQuery, setSearchQuery] = useState('');
  const [sortOrder, setSortOrder] = useState<InstalledSortOrder>('recent');
  const [expandedChangelogId, setExpandedChangelogId] = useState<string | null>(null);
  const [localUpdatingId, setLocalUpdatingId] = useState<string | null>(null);
  const [localIsUpdatingAll, setLocalIsUpdatingAll] = useState(false);
  const isUpdatingAll = rawIsUpdatingAll ?? myApps?.isUpdatingAll ?? localIsUpdatingAll;
  const [isShareModalOpen, setIsShareModalOpen] = useState(false);

  const catalogById = useMemo(() => visibleAppsById ?? buildCatalogLookup(apps), [apps, visibleAppsById]);

  // 组装落盘补齐：已装列表展示图标入队本地缓存。
  useEffect(() => {
    if (installedApps.length === 0) return;
    queueAssembledRowIcons(
      installedApps.map((a) => ({
        id: a.app_id,
        icon: a.icon || catalogById.get(a.app_id.toLowerCase())?.icon || '',
      })),
    );
  }, [installedApps, catalogById]);

  useEffect(() => {
    if (!focusUpdates) return;
    setActiveTab('updatable');
    setSearchQuery('');
    onFocusConsumed?.();
  }, [focusUpdates, onFocusConsumed]);

  const rulesByAppId = useMemo(() => buildRulesMap(updateRules), [updateRules]);
  const updatesById = useMemo(() => buildUpdatesMap(updates), [updates]);

  const shareableApps = useMemo<AppSummary[]>(() => {
    const out: AppSummary[] = [];
    for (const app of installedApps) {
      if (rulesByAppId.get(app.app_id.toLowerCase())?.is_hidden) continue;
      const coord = parseCanonicalCoord(app.app_id);
      const hit =
        catalogById.get(app.app_id.toLowerCase()) ??
        (coord ? catalogById.get(coord.id) : undefined);
      if (hit) {
        out.push(hit);
        continue;
      }
      const cleanId = app.app_id.trim();
      out.push({
        id: coord ? coord.id : cleanId,
        name: app.app_name || coord?.repo || cleanId,
        owner: coord?.owner ?? '',
        repo: coord?.repo ?? '',
        icon: app.icon || '',
        icon_bg: app.icon_bg || DEFAULT_ICON_BG,
        description: '',
        stars: 0,
        forks: 0,
        license: '',
        latest_version: app.version || 'latest',
        category: 'external',
        category_name: '',
        is_verified: false,
        forge: coord?.forge ?? '',
        forge_host: coord?.forge_host ?? '',
        homepage: null,
        platforms: inferInstalledFallbackPlatforms(app.install_method),
      });
    }
    return out;
  }, [installedApps, rulesByAppId, catalogById]);
  // 筛选签计数按页内搜索词同步收窄，任一签上的数字恒等于切到该签时的可见行数。
  const searchMatchedApps = useMemo(
    () => installedApps.filter((a) => matchesInstalledSearch(a, catalogById, searchQuery)),
    [installedApps, catalogById, searchQuery],
  );
  const stats = useMemo(
    () => computeInstalledStats(searchMatchedApps, rulesByAppId, updatesById),
    [searchMatchedApps, rulesByAppId, updatesById],
  );
  // 「全部更新」目标不受页内搜索词裁剪。
  const updatableItems = useMemo(
    () => selectUpdatableInstalled(installedApps, rulesByAppId, updatesById),
    [installedApps, rulesByAppId, updatesById],
  );
  const hasUpdates = updatableItems.length > 0;

  const visibleDownloadTasks = useMemo(
    () => filterAndSortDownloadTasks(downloadTasks, searchQuery),
    [downloadTasks, searchQuery],
  );
  const hasFinishedDownloads = useMemo(
    () => downloadTasks.some((task) => task.status !== 'downloading' && task.status !== 'installing'),
    [downloadTasks],
  );

  const visibleApps = useMemo(
    () =>
      filterAndSortInstalledApps(
        installedApps,
        catalogById,
        rulesByAppId,
        activeTab,
        searchQuery,
        sortOrder,
        updatesById,
      ),
    [installedApps, catalogById, rulesByAppId, activeTab, searchQuery, sortOrder, updatesById],
  );

  const displayPlatformCounts = useMemo(() => {
    if (!installedPlatformRows) return null;
    const rows = installedPlatformRows.filter(
      (row) => Boolean(rulesByAppId.get(row.id.toLowerCase())?.is_hidden) === (activeTab === 'hidden'),
    );
    return selectPlatformCounts(rows, platformResolvedOtherIds);
  }, [installedPlatformRows, rulesByAppId, platformResolvedOtherIds, activeTab]);

  useReportPlatformCounts(displayPlatformCounts, onDisplayPlatformCounts, {
    view: 'installed',
    resetOnUnmount: true,
  });

  const isPlatformFilteredEmpty = installedApps.length === 0 && (totalInstalledCount ?? 0) > 0;

  const handleApplyUpdate = async (id: string) => {
    if (!onApplyUpdate) return;
    const key = normalizeId(id);
    if (effectiveInstallingIds?.has(key) || localUpdatingId === key) return;
    if (myApps) {
      await onApplyUpdate(id);
      return;
    }
    try {
      setLocalUpdatingId(key);
      await onApplyUpdate(id);
    } finally {
      setLocalUpdatingId(null);
    }
  };

  const handleUpdateAll = async () => {
    if (!onBatchUpdateAll || isUpdatingAll) return;
    if (hasLiftedBatchState) {
      await onBatchUpdateAll(updatableItems);
      return;
    }
    try {
      setLocalIsUpdatingAll(true);
      await onBatchUpdateAll(updatableItems);
    } finally {
      setLocalIsUpdatingAll(false);
    }
  };

  const confirmOrRun = (kind: ConfirmActionKind, id: string, run: () => void) => {
    if (pendingConfirm?.kind === kind && pendingConfirm.id === id) {
      setPendingConfirm(null);
      run();
      return;
    }
    setPendingConfirm({ kind, id });
    resetLater(
      () => setPendingConfirm((prev) => (prev?.kind === kind && prev.id === id ? null : prev)),
      4000,
    );
  };

  const handleTriggerUninstall = (id: string) => {
    if (uninstallingAppIds?.has(normalizeId(id))) return;
    // Confirmation requires the core-bound plan shown by UninstallReviewDialog.
    onPreviewUninstall(id);
  };

  const handleTriggerUnmanage = (id: string) => {
    confirmOrRun('unmanage', id, () => {
      onUnmanage?.(id);
    });
  };

  // 探测版本直接执行，进行中不可重复触发。
  const handleTriggerProbeVersion = (id: string) => {
    if (!onProbeVersion || probingIds.has(id)) return;
    setEditingVersionId((prev) => (prev === id ? null : prev));
    setProbingIds((prev) => new Set(prev).add(id));
    void onProbeVersion(id).finally(() => {
      setProbingIds((prev) => {
        const next = new Set(prev);
        next.delete(id);
        return next;
      });
    });
  };

  const handleCopyPath = async (id: string, path: string) => {
    const ok = await copyTextToClipboard(path);
    if (!ok) return;
    setCopiedId(id);
    resetLater(() => setCopiedId((prev) => (prev === id ? null : prev)), 2000);
  };

  const filterTabs: ManageFilterTab<InstalledFilterTabId>[] = [
    { id: 'all', label: t('installed.filter_all'), count: stats.allCount },
    { id: 'updatable', label: t('installed.filter_updatable'), count: stats.updatableCount },
    { id: 'frozen', label: t('installed.filter_frozen'), count: stats.frozenCount },
    { id: 'hidden', label: t('installed.hidden'), count: stats.hiddenCount },
    { id: 'downloads', label: t('installed.filter_downloads'), count: visibleDownloadTasks.length },
  ];

  const hasBatchUpdatePrimary = Boolean(hasUpdates && onBatchUpdateAll);
  const effectiveRulesCount = updateRulesCount ?? updateRules.length;
  const hasHeaderMenuItems = Boolean(onScanSystemApps || onOpenRules || shareableApps.length > 0);

  return (
    <ViewShell viewClass="installed-view manage-view">
      <ManageHeader
        icon={<Package size={16} strokeWidth={1.5} />}
        title={t('installed.title_label')}
        actions={
          <>
            {onCheckUpdates && (
              <button
                type="button"
                className={
                  hasBatchUpdatePrimary
                    ? 'btn-fluent btn-compact btn-ghost btn-icon-only'
                    : 'btn-fluent btn-primary btn-compact'
                }
                onClick={() => void onCheckUpdates()}
                disabled={isChecking || isUpdatingAll}
                aria-label={
                  hasBatchUpdatePrimary
                    ? isChecking
                      ? t('installed.checking')
                      : t('installed.check_updates')
                    : undefined
                }
                title={isChecking ? t('installed.checking') : t('installed.check_tooltip')}
              >
                <RotateCcw
                  size={hasBatchUpdatePrimary ? 14 : 13}
                  strokeWidth={1.5}
                  className={isChecking ? 'icon-spin' : ''}
                  aria-hidden="true"
                />
                {!hasBatchUpdatePrimary && (
                  <span>{isChecking ? t('installed.checking') : t('installed.check_updates')}</span>
                )}
              </button>
            )}

            {hasBatchUpdatePrimary && (
              <button
                type="button"
                className="btn-fluent btn-primary btn-compact"
                onClick={() => void handleUpdateAll()}
                disabled={isUpdatingAll || isChecking}
                title={t('installed.update_all')}
              >
                <DownloadCloud size={13} strokeWidth={1.5} />
                <span>{isUpdatingAll ? t('installed.updating_all') : t('installed.update_all')}</span>
              </button>
            )}

            {hasHeaderMenuItems && (
              <div style={{ position: 'relative' }}>
                <button
                  type="button"
                  className="btn-fluent btn-compact btn-ghost btn-icon-only"
                  aria-expanded={isHeaderMenuOpen}
                  aria-label={t('installed.header_more_options')}
                  title={t('installed.header_more_options')}
                  onClick={(e) => {
                    e.stopPropagation();
                    setActiveMenuId(null);
                    setIsHeaderMenuOpen((open) => !open);
                  }}
                >
                  <MoreHorizontal size={14} strokeWidth={1.5} />
                </button>

                <FlyoutMenu
                  isOpen={isHeaderMenuOpen}
                  onClose={() => setIsHeaderMenuOpen(false)}
                  align="right"
                  width={196}
                >
                  {onScanSystemApps && (
                    <ManageMenuItem
                      icon={<ScanLine size={13} strokeWidth={1.5} />}
                      label={t('installed.scan_local_apps')}
                      title={t('installed.scan_local_tooltip')}
                      onClick={() => {
                        setIsHeaderMenuOpen(false);
                        onScanSystemApps();
                      }}
                    />
                  )}

                  {onOpenRules && (
                    <ManageMenuItem
                      icon={<Shield size={13} strokeWidth={1.5} />}
                      label={t('installed.rules')}
                      title={t('installed.rules_tooltip')}
                      trailing={<CountBadge value={effectiveRulesCount} hideZero />}
                      onClick={() => {
                        setIsHeaderMenuOpen(false);
                        onOpenRules();
                      }}
                    />
                  )}

                  {shareableApps.length > 0 && (
                    <ManageMenuItem
                      icon={<Share2 size={13} strokeWidth={1.5} />}
                      label={t('installed.share_collection')}
                      title={t('installed.share_collection_tooltip')}
                      onClick={() => {
                        setIsHeaderMenuOpen(false);
                        setIsShareModalOpen(true);
                      }}
                    />
                  )}
                </FlyoutMenu>
              </div>
            )}
          </>
        }
      />

      {isChecking && <CheckProgressBanner progress={rawCheckProgress} store={progressStore} />}

      {(installedApps.length > 0 || isPlatformFilteredEmpty || downloadTasks.length > 0) && (
        <ManageFilterBar<InstalledFilterTabId>
          tabs={filterTabs}
          activeTab={activeTab}
          onTabChange={setActiveTab}
          tabsAriaLabel={t('installed.filter_tabs_aria')}
          search={{
            query: searchQuery,
            onChange: setSearchQuery,
            placeholder: t('installed.search_placeholder'),
            clearLabel: t('installed.clear_search'),
          }}
          rightExtra={
            activeTab === 'downloads' ? (
              hasFinishedDownloads && onClearFinishedDownloads ? (
                <button
                  type="button"
                  className="btn-fluent btn-secondary btn-compact"
                  onClick={onClearFinishedDownloads}
                >
                  <span>{t('installed.downloads_clear_finished')}</span>
                </button>
              ) : undefined
            ) : (
              <button
                type="button"
                className="btn-fluent btn-secondary btn-compact"
                onClick={() => setSortOrder((prev) => (prev === 'recent' ? 'name' : 'recent'))}
                title={`${t('installed.sort_tooltip')} · ${
                  sortOrder === 'recent' ? t('installed.sort_recent') : t('installed.sort_name')
                }`}
              >
                <ArrowUpDown size={13} strokeWidth={1.5} />
                <span className="manage-sort-label">
                  {sortOrder === 'recent' ? t('installed.sort_recent') : t('installed.sort_name')}
                </span>
              </button>
            )
          }
        />
      )}

      {activeTab !== 'downloads' && installedApps.length > 0 && loadError && (
        <InlineNotice role="alert" tone="warning">
          {t('installed.stale_inventory', { error: loadError })}{' '}
          {onRetryLoad && <button type="button" className="btn-fluent btn-secondary btn-compact"
            onClick={() => void onRetryLoad()}>{t('installed.retry_load')}</button>}
        </InlineNotice>
      )}
      {activeTab === 'downloads' ? (
        visibleDownloadTasks.length === 0 ? (
          downloadTasks.length === 0 ? (
            <EmptyState
              icon={<DownloadCloud size={40} strokeWidth={1.5} />}
              title={t('installed.downloads_empty_title')}
              description={t('installed.downloads_empty_desc')}
            />
          ) : (
            <EmptyState
              icon={<Search size={36} strokeWidth={1.5} />}
              title={t('installed.no_match_title')}
              description={t('installed.no_match_desc')}
              action={
                <button
                  type="button"
                  className="btn-fluent btn-secondary btn-compact"
                  onClick={() => setSearchQuery('')}
                >
                  {t('installed.clear_search')}
                </button>
              }
            />
          )
        ) : (
          <div className="installed-list-container manage-panel">
            {visibleDownloadTasks.map((task) => (
              <DownloadTaskRow
                key={task.appId}
                task={task}
                store={downloadTasksStore}
                catalogById={catalogById}
                onOpenDetail={onOpenDetail}
                onCancel={onCancelDownload}
                onRetry={onRetryDownloadTask}
                onRecheck={onRetryLoad}
                onDismiss={onDismissDownloadTask}
                onRevealFile={onRevealDownloadFile}
              />
            ))}
          </div>
        )
      ) : installedApps.length === 0 && loadError ? (
        <EmptyState
          icon={<AlertTriangle size={40} strokeWidth={1.5} />}
          title={t('installed.load_failed_title')}
          description={t('installed.load_failed_desc', { error: loadError })}
          action={
            onRetryLoad && (
              <button
                type="button"
                className="btn-fluent btn-secondary"
                onClick={() => void onRetryLoad()}
              >
                <RotateCcw size={14} strokeWidth={1.5} />
                <span>{t('installed.retry_load')}</span>
              </button>
            )
          }
        />
      ) : isPlatformFilteredEmpty ? (
        <FilterEmptyState
          icon={<Package size={40} strokeWidth={1.5} />}
          title={t('installed.filter_empty_title')}
          description={t('installed.filter_empty_desc')}
          resetLabel={t('installed.reset_device_filter')}
          onReset={resolvePlatformReset(onResetPlatformFilter)}
        />
      ) : installedApps.length === 0 ? (
        <EmptyState
          icon={<FolderOpen size={40} strokeWidth={1.5} />}
          title={t('installed.empty_title')}
          description={t('installed.empty_desc')}
          action={
            onScanSystemApps && (
              <button
                type="button"
                className="btn-fluent btn-secondary"
                onClick={onScanSystemApps}
              >
                <ScanLine size={14} strokeWidth={1.5} />
                <span>{t('installed.scan_local_apps')}</span>
              </button>
            )
          }
        />
      ) : visibleApps.length === 0 && activeTab === 'hidden' && searchQuery.trim() === '' ? (
        <EmptyState
          icon={<EyeOff size={36} strokeWidth={1.5} />}
          title={t('installed.hidden_empty_title')}
        />
      ) : visibleApps.length === 0 && activeTab === 'updatable' && searchQuery.trim() === '' ? (
        isChecking ? (
          <EmptyState
            icon={
              <div
                className="spinner-icon"
                style={{ width: '36px', height: '36px', borderWidth: '3px' }}
              />
            }
            title={t('installed.stream_checking_title')}
          />
        ) : (
          <EmptyState
            icon={<CheckCircle2 size={40} strokeWidth={1.5} style={{ color: 'var(--status-success)' }} />}
            title={t('installed.all_latest_title')}
          />
        )
      ) : visibleApps.length === 0 ? (
        <EmptyState
          icon={<Search size={36} strokeWidth={1.5} />}
          title={t('installed.no_match_title')}
          description={t('installed.no_match_desc')}
          action={
            <button
              type="button"
              className="btn-fluent btn-secondary btn-compact"
              onClick={() => {
                setActiveTab('all');
                setSearchQuery('');
              }}
            >
              {t('installed.reset_filters')}
            </button>
          }
        />
      ) : (
        <VirtualFeed
          className="installed-list-container manage-panel"
          items={visibleApps}
          rowKey={installedRowKey}
          estimateSize={56}
          gap={0}
          keepMountedKeys={[activeMenuId, editingVersionId, pendingConfirm?.id, expandedChangelogId]}
          renderRow={(app) => {
            const rule = rulesByAppId.get(app.app_id.toLowerCase());
            const isFrozen = Boolean(rule?.is_frozen);
            const isHidden = Boolean(rule?.is_hidden);
            const update = isHidden ? undefined : updatesById.get(app.app_id.toLowerCase());
            const isChangelogOpen = Boolean(update) && expandedChangelogId === app.app_id;
            const isMenuOpen = activeMenuId === app.app_id;
            const isCopied = copiedId === app.app_id;
            const appKey = normalizeId(app.app_id);
            const updateActions: RowUpdateActions | undefined =
              update && onApplyUpdate
                ? {
                    item: update,
                    isUpdating: Boolean(effectiveInstallingIds?.has(appKey)) || localUpdatingId === appKey,
                    isBlocked: isUpdatingAll || isChecking,
                    isChangelogOpen,
                    onToggleChangelog: () =>
                      setExpandedChangelogId((prev) => (prev === app.app_id ? null : app.app_id)),
                    onApply: () => void handleApplyUpdate(app.app_id),
                    onSkip: onSkipVersion
                      ? () => onSkipVersion(app.app_id, update.latest_version)
                      : undefined,
                  }
                : undefined;
            const iconInfo = resolveAppIconInfo(app.app_id, catalogById, app.icon);
            const appDisplayName = resolveInstalledAppName(app, catalogById);
            const methodLabel = formatInstallMethodLabel(app.install_method);
            const isProbing = probingIds.has(app.app_id);
            const isEditingVersion = editingVersionId === app.app_id;
            const canEditVersion = Boolean(onSetVersion) && isInstalledVersionEditable(app);
            // A Debian release label is independent of the local package version.
            const installedVersion = app.install_method === 'deb' ? app.version : (update?.current_version ?? app.version);
            const displayVersion = installedVersion.trim() || t('installed.version_unknown');
            const versionTitle = update
              ? canEditVersion
                ? `${t('installed.current_version', { version: installedVersion })} — ${t('installed.click_to_edit_version')}`
                : t('installed.current_version', { version: installedVersion })
              : canEditVersion
                ? app.version.trim()
                  ? t('installed.click_to_edit_version')
                  : t('installed.click_to_set_version')
                : undefined;
            const currentVersionNode = isEditingVersion && onSetVersion ? (
              <InlineVersionEditor
                initialVersion={app.version}
                onSave={(ver) => onSetVersion(app.app_id, ver)}
                onCancel={() => setEditingVersionId(null)}
              />
            ) : canEditVersion ? (
              <button
                type="button"
                className="manage-version-chip is-neutral is-editable"
                disabled={isProbing}
                onClick={() => setEditingVersionId(app.app_id)}
                title={versionTitle}
                aria-label={versionTitle}
              >
                <span className="manage-version-chip-text">{displayVersion}</span>
                <Pencil size={10} strokeWidth={1.5} className="manage-version-edit-icon" aria-hidden="true" />
              </button>
            ) : (
              <span className="manage-version-chip is-neutral" title={versionTitle}>
                {displayVersion}
              </span>
            );

            return (
              <div
                key={app.app_id}
                className={`installed-list-row manage-row ${isMenuOpen ? 'is-menu-open' : ''}`.trim()}
              >
                <div
                  className={`manage-row-main ${onOpenDetail ? 'is-clickable' : ''}`.trim()}
                  onClick={rowClickHandler(onOpenDetail ? () => onOpenDetail(app.app_id) : undefined)}
                >
                  <div className="manage-identity">
                    <AppIconFrame
                      size="md"
                      icon={iconInfo.icon}
                      name={appDisplayName}
                      appId={app.app_id}

                      onClick={onOpenDetail ? () => onOpenDetail(app.app_id) : undefined}
                      title={onOpenDetail ? t('app.view_details') : undefined}
                    />

                    <div className="manage-identity-text">
                      <div className="manage-title-line">
                        <span
                          className={`manage-app-name ${onOpenDetail ? 'is-clickable' : ''}`.trim()}
                          title={onOpenDetail ? t('app.view_details') : undefined}
                        >
                          {appDisplayName}
                        </span>
                        {update ? (
                          <span
                            className="manage-version-inline-diff"
                            aria-label={t('installed.update_available')}
                          >
                            {currentVersionNode}
                            <ArrowRight
                              size={12}
                              strokeWidth={1.5}
                              className="manage-version-arrow"
                              aria-hidden="true"
                            />
                            <span
                              className="manage-version-chip is-target"
                              title={t('installed.latest_version', { version: update.latest_version })}
                            >
                              {update.latest_version}
                            </span>
                          </span>
                        ) : (
                          currentVersionNode
                        )}
                        {methodLabel && <span className="manage-micro-tag is-method">{methodLabel}</span>}
                        {isFrozen && (
                          <span className="app-tag app-tag-locked" title={t('installed.locked')}>
                            <Lock size={10} strokeWidth={1.5} />
                            <span>{t('installed.locked')}</span>
                          </span>
                        )}
                      </div>

                      <div className="manage-meta-line">
                        <span className="manage-date-text">
                          {t('installed.installed_date', {
                            date: formatAppDate(app.installed_at, i18n.language),
                          })}
                        </span>
                        {app.install_path && (
                          <>
                            <span className="manage-meta-sep" aria-hidden="true">
                              ·
                            </span>
                            <button
                              type="button"
                              className={`manage-path-chip ${isCopied ? 'is-copied' : ''}`.trim()}
                              onClick={() => void handleCopyPath(app.app_id, app.install_path)}
                              title={`${app.install_path} — ${t('installed.copy_path_tooltip')}`}
                              aria-label={t('installed.copy_path_tooltip')}
                            >
                              <PathText path={app.install_path} />
                              <span className="manage-path-copy-badge">
                                {isCopied ? (
                                  <>
                                    <Check size={11} strokeWidth={1.75} />
                                    <span>{t('installed.copied_short')}</span>
                                  </>
                                ) : (
                                  <Copy size={11} strokeWidth={1.5} />
                                )}
                              </span>
                            </button>
                          </>
                        )}
                      </div>
                    </div>
                  </div>

                  <div className="manage-row-actions" data-row-click-ignore>
                    <InstalledItemActions
                      app={app}
                      isFrozen={isFrozen}
                      isHidden={isHidden}
                      isMenuOpen={isMenuOpen}
                      isUninstallingLoading={uninstallingAppIds?.has(appKey)}
                      busy={effectiveInstallingIds?.has(appKey) || localUpdatingId === appKey}
                      confirmingKind={pendingConfirm?.id === app.app_id ? pendingConfirm.kind : null}
                      isProbingVersion={isProbing}
                      isEditingVersion={isEditingVersion}
                      onTriggerUninstall={handleTriggerUninstall}
                      onTriggerUnmanage={handleTriggerUnmanage}
                      onTriggerProbeVersion={onProbeVersion ? handleTriggerProbeVersion : undefined}
                      onEditVersion={onSetVersion ? (id) => setEditingVersionId(id) : undefined}
                      onCancelConfirm={() => setPendingConfirm(null)}
                      onLaunch={onLaunch}
                      onOpenDetail={onOpenDetail}
                      onCopyPath={(id, path) => void handleCopyPath(id, path)}
                      onToggleMenu={(id, e) => {
                        e.stopPropagation();
                        setIsHeaderMenuOpen(false);
                        setActiveMenuId(activeMenuId === id ? null : id);
                      }}
                      onCloseMenu={() => setActiveMenuId(null)}
                      onToggleRuleFrozen={onToggleRuleFrozen}
                      onToggleRuleHidden={onToggleRuleHidden}
                      updateActions={updateActions}
                    />
                  </div>
                </div>

                {update && isChangelogOpen && (
                  <React.Suspense fallback={null}>
                    <ChangelogDrawer
                      update={update}
                      onOpenDetail={onOpenDetail ? () => onOpenDetail(app.app_id) : undefined}
                    />
                  </React.Suspense>
                )}
              </div>
            );
          }}
        />
      )}

      {isShareModalOpen && (
        <React.Suspense fallback={null}>
          <CollectionShareModal
            apps={shareableApps}
            defaultTitle={t('collection.share.default_installed_title')}
            onClose={() => setIsShareModalOpen(false)}
          />
        </React.Suspense>
      )}
    </ViewShell>
  );
};
