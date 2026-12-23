import { usePaginatedFeed } from './shared/usePaginatedFeed';
import { VirtualFeed } from './shared/VirtualFeed';
import { useCatalogFeedFilter } from './shared/useCatalogFeedFilter';
import React, { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { TFunction } from 'i18next';
import '../i18n';
import { Clock, Calendar } from 'lucide-react';
import { useReportPlatformCounts } from '../app/hooks/useReportPlatformCounts';
import { AppCard } from '../components/AppCard';
import { SegmentedControl } from '../components/SegmentedControl';
import { CountBadge } from '../components/CountBadge';
import {
  EMPTY_IDS,
  FilterEmptyState,
  ViewAppActions,
  ViewShell,
  noopAction,
  resolvePlatformReset,
} from './ViewShell';
import { libraryFields, useAppContextProps } from '../app/AppContext';
import { isPlatformLoading } from '../lib/platformFilter';
import {
  LATEST_APPS_PER_PAGE,
  LatestAppsWindow,
  getLatestCatalogApps,
} from '../services/api/catalog';
import type { AppSummary } from '../types';
import type { PlatformId } from '../lib/platformFilter';
import { daysSince } from '../lib/daysSince';
import {
  isInstalled as selectIsInstalled,
  selectManagedState,
  selectPlatformCounts,
} from '../app/selectors';
import { queueAssembledRowIcons } from '../services/iconStore';
import { normalizeId } from '../services/normalizeId';

type LatestTimeWindow = '7d' | '30d' | '90d' | 'released';

const EMPTY_APPS: readonly AppSummary[] = [];
const feedRowKey = (app: AppSummary) => app.id.toLowerCase();

function windowRange(win: LatestTimeWindow): LatestAppsWindow {
  switch (win) {
    case '7d': return { minDays: 0, maxDays: 7 };
    case '30d': return { minDays: 7, maxDays: 30 };
    case '90d': return { minDays: 30, maxDays: 90 };
    case 'released': return { recentReleases: true };
  }
}

interface LatestViewProps extends ViewAppActions {
  onNavigateCategories?: () => void;
  /** 未按平台裁剪的全量合并目录，用于计算时间窗内的全平台分布；缺省回退 `apps`。 */
  allApps?: readonly AppSummary[];
  /** 向侧栏上报当前时间窗的平台分布。 */
  onDisplayPlatformCounts?: (counts: Record<PlatformId, number> | null) => void;
}

function releasedText(releasedAt: string | undefined, t: TFunction): string | undefined {
  const days = daysSince(releasedAt);
  if (days === null) return undefined;
  return days === 0 ? t('latest.released_today') : t('latest.released_days_ago', { count: days });
}

const appRowKey = (app: AppSummary) => app.id;
const viewFields = libraryFields('installedIds', 'installingIds', 'managedIds', 'favoriteIds', 'watchedIds', 'platformResolvedOtherIds', 'visibleAppsById', 'selectedPlatforms');

export const LatestView: React.FC<LatestViewProps> = (props) => {
  const {
    apps,
    visibleAppsById,
    selectedPlatforms,
    platformResolvedOtherIds = EMPTY_IDS,
    installedIds = EMPTY_IDS,
    installingIds,
    favoriteIds = EMPTY_IDS,
    managedIds = null,
    watchedIds,
    onOpenDetail = noopAction,
    onQuickInstall = noopAction,
    onToggleFavorite = noopAction,
    onToggleWatch,
    onResetPlatformFilter,
    onNavigateCategories,
    allApps,
    onDisplayPlatformCounts,
  } = useAppContextProps(props, viewFields);
  const { t } = useTranslation();
  const [activeWindow, setActiveWindow] = useState<LatestTimeWindow>('30d');

  // 平台过滤后的可见目录 ID（小写、排序），交给后端在分页前过滤。
  const { allowedIds, key: allowedKey } = useCatalogFeedFilter(apps, selectedPlatforms);
  // 清单同步可只改变日期。全平台参与 matched_ids，图标与 Star 补丁不应重置分页。
  const rankingRows = allApps ?? apps;
  const scope = useMemo(() => JSON.stringify([
    activeWindow, allowedKey,
    rankingRows.map(row => [row.id, activeWindow === 'released' ? row.released_at : row.added_at]),
  ]), [activeWindow, allowedKey, rankingRows]);
  const {
    items: fetchedApps = EMPTY_APPS, lastPage, hasMore, loading, error, loadMore, retry, sentinelRef,
  } = usePaginatedFeed<AppSummary, Awaited<ReturnType<typeof getLatestCatalogApps>>>({
    scope,
    load: (page, previous) => {
      const range = windowRange(activeWindow);
      if (previous?.matched_ids) range.rankedIds = previous.matched_ids;
      return getLatestCatalogApps(range, page, LATEST_APPS_PER_PAGE, allowedIds);
    },
    itemKey: feedRowKey,
  });
  // 回包 matched_ids 是该时间窗平台过滤前的全部 ID；旧接口可能不回传。
  const totalCount = lastPage?.total ?? null;
  const matchedIds = lastPage?.matched_ids ?? null;

  // 平台预过滤映射
  const appsById = useMemo(() => {
    if (visibleAppsById) return visibleAppsById;
    const map = new Map<string, AppSummary>();
    for (const a of apps) {
      map.set(a.id.toLowerCase(), a);
    }
    return map;
  }, [apps, visibleAppsById]);

  // 可见行：BE 已按 allowedIds 过滤（回包带 `matched_ids` 时信任之）；行数据优先取 `apps` 属性以跟进图标 patch。
  // 未回传 `matched_ids` 的旧接口回退为与平台预过滤 apps 取交集。
  const visibleApps = useMemo(() => {
    const rows = matchedIds
      ? fetchedApps
      : fetchedApps.filter((a) => appsById.has(a.id.toLowerCase()));
    return rows.map((a) => appsById.get(a.id.toLowerCase()) ?? a);
  }, [appsById, fetchedApps, matchedIds]);

  // 侧栏平台分布：该时间窗全平台命中条目（对照未裁剪目录）。
  const platformSource = allApps ?? apps;
  const windowPlatformCounts = useMemo(() => {
    if (!matchedIds) return null;
    const matched = new Set(matchedIds.map((id) => id.toLowerCase()));
    const rows = platformSource.filter((a) => matched.has(a.id.toLowerCase()));
    return selectPlatformCounts(rows, platformResolvedOtherIds);
  }, [matchedIds, platformSource, platformResolvedOtherIds]);

  useReportPlatformCounts(windowPlatformCounts, onDisplayPlatformCounts, { view: 'latest' });

  const settled = !loading && !error;
  // 该时间窗在全平台本身无新收录 → 时间窗切换引导；有新收录但被平台筛选排除 → FilterEmptyState。
  const windowEmpty =
    settled && (matchedIds ? matchedIds.length === 0 : apps.length > 0 && fetchedApps.length === 0);
  const filterEmpty = !windowEmpty && (apps.length === 0 || (settled && visibleApps.length === 0));

  // 组装落盘图标补齐
  useEffect(() => {
    queueAssembledRowIcons(visibleApps);
  }, [visibleApps]);

  const windowOptions = [
    { value: '7d' as const, label: t('latest.filter_7d') },
    { value: '30d' as const, label: t('latest.filter_30d') },
    { value: '90d' as const, label: t('latest.filter_90d') },
    { value: 'released' as const, label: t('latest.filter_released') },
  ];
  const isReleased = activeWindow === 'released';
  // 90 天是收录窗口的上限，最近更新没有更宽的档位：两者的空态都引导去分类浏览。
  const isWidest = activeWindow === '90d' || isReleased;

  return (
    <ViewShell viewClass="latest-view">
      <div className="section-header" style={{ marginBottom: '16px' }}>
        <div>
          <h3 className="section-title">
            <Clock size={18} strokeWidth={1.5} />
            <span>{t('latest.title')}</span>
            {!loading && !error && totalCount !== null && (
              <CountBadge value={totalCount} />
            )}
          </h3>
        </div>
      </div>

      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: '16px', flexWrap: 'wrap', gap: '8px' }}>
        <SegmentedControl<LatestTimeWindow>
          value={activeWindow}
          onChange={(next) => setActiveWindow(next)}
          options={windowOptions}
          ariaLabel={t('latest.title')}
        />
      </div>

      {filterEmpty ? (
        <FilterEmptyState
          title={t('categories.no_apps_device_filter')}
          description={t('categories.no_apps_device_filter_desc')}
          resetLabel={t('categories.reset_device_filter')}
          onReset={resolvePlatformReset(onResetPlatformFilter)}
        />
      ) : windowEmpty ? (
        <div
          className="empty-state-card"
          style={{
            padding: '36px 24px',
            textAlign: 'center',
            background: 'var(--bg-card)',
            border: '1px solid var(--border-color)',
            borderRadius: 'var(--radius-md)',
            display: 'flex',
            flexDirection: 'column',
            alignItems: 'center',
            gap: '12px',
          }}
        >
          <Calendar size={32} style={{ color: 'var(--text-tertiary)', marginBottom: '4px' }} />
          <h4 style={{ margin: 0, fontSize: '15px', fontWeight: 600 }}>{t(isReleased ? 'latest.empty_title_released' : 'latest.empty_title')}</h4>
          <p style={{ margin: 0, fontSize: '13px', color: 'var(--text-secondary)', maxWidth: '420px', lineHeight: 1.5 }}>
            {isReleased
              ? t('latest.empty_desc_released')
              : t(isWidest ? 'latest.empty_desc_90d' : 'latest.empty_desc')}
          </p>
          <div style={{ display: 'flex', gap: '8px', marginTop: '8px', flexWrap: 'wrap', justifyContent: 'center' }}>
            {activeWindow === '7d' && (
              <button
                type="button"
                className="btn-fluent btn-compact btn-secondary"
                onClick={() => setActiveWindow('30d')}
              >
                {t('latest.switch_to_30d')}
              </button>
            )}
            {!isWidest && (
              <button
                type="button"
                className="btn-fluent btn-compact btn-primary"
                onClick={() => setActiveWindow('90d')}
              >
                {t('latest.switch_to_90d')}
              </button>
            )}
            {isWidest && onNavigateCategories && (
              <button
                type="button"
                className="btn-fluent btn-compact btn-secondary"
                onClick={onNavigateCategories}
              >
                {t('latest.explore_categories')}
              </button>
            )}
          </div>
        </div>
      ) : (
        <div className="app-grid">
          {visibleApps.length > 0 && (
            <VirtualFeed
              className="latest-feed-rows"
              items={visibleApps}
              rowKey={appRowKey}
              renderRow={(app, index) => {
                const appKey = normalizeId(app.id);
                return (
                  <AppCard
                    key={app.id}
                    app={app}
                    eager={index < 6}
                    platformLoading={isPlatformLoading(app, platformResolvedOtherIds)}
                    isInstalled={selectIsInstalled(app.id, installedIds)}
                    isManaged={selectManagedState(app.id, managedIds)}
                    isInstalling={installingIds?.has(appKey)}
                    isFavorite={favoriteIds.has(appKey)}
                    isWatched={watchedIds?.has(appKey)}
                    releasedText={isReleased ? releasedText(app.released_at, t) : undefined}
                    onOpenDetail={onOpenDetail}
                    onQuickInstall={onQuickInstall}
                    onToggleFavorite={onToggleFavorite}
                    onToggleWatch={onToggleWatch}
                  />
                );
              }}
            />
          )}

          {loading && (
            <div style={{ width: '100%', padding: '16px 0', textAlign: 'center', color: 'var(--text-secondary)' }}>
              {t('latest.list_loading')}
            </div>
          )}

          {error && !loading && (
            <div style={{ width: '100%', display: 'flex', gap: '8px', alignItems: 'center', justifyContent: 'center', padding: '16px 0' }}>
              <span>{t('latest.list_error')}</span>
              <button type="button" className="btn-fluent btn-compact btn-secondary" onClick={retry}>
                {t('latest.retry')}
              </button>
            </div>
          )}

          {hasMore && !error && (
            <div ref={sentinelRef} style={{ width: '100%', height: '1px' }} />
          )}
        </div>
      )}

      {!filterEmpty && !windowEmpty && hasMore && settled && (
        <div className="feed-more-row">
          <button
            type="button"
            className="btn-fluent btn-secondary"
            onClick={loadMore}
          >
            {t('latest.load_more')}
          </button>
        </div>
      )}
    </ViewShell>
  );
};
