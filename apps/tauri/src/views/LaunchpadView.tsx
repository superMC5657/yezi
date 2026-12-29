import '../styles/components-launchpad.css';
import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import '../i18n';
import { BookOpen, FilePlus, Pin, Plus, RefreshCw, Rocket, SearchCheck, WifiOff } from 'lucide-react';
import { useReportPlatformCounts } from '../app/hooks/useReportPlatformCounts';
import { tauriApi } from '../services/api';
import { CountBadge } from '../components/CountBadge';
import { PageHeader } from '../components/PageHeader';
import { SearchBox } from '../components/SearchBox';
import { SegmentedControl } from '../components/SegmentedControl';
import { SelectMenu } from '../components/SelectMenu';
import { FlyoutMenu } from '../components/FlyoutMenu';
import { StatusBanner } from '../components/StatusBanner';
import { EMPTY_IDS, FilterEmptyState, ViewShell, noopAction, resolvePlatformReset } from './ViewShell';
import { libraryFields, useAppContextProps, type AppContextProps } from '../app/AppContext';
import { useLatestCallback } from '../app/hooks/mountCtx';
import { LaunchpadCard } from './LaunchpadView/LaunchpadCard';
import { lazyNamed } from '../lib/lazyNamed';
import { sortLaunchpadItems } from './LaunchpadView/sortLaunchpad';
import {
  matchPlatformSet,
  PLATFORM_IDS,
  type PlatformId,
} from '../lib/platformFilter';
import {
  hasIdAliasMatch,
  isInstalled as selectIsInstalled,
  selectManagedState,
  selectPlatformCounts,
} from '../app/selectors';
import { useMoveInToDraft } from '../app/hooks/useMoveInToDraft';
import { normalizeId, parseLaunchpadCoord, projectUrl } from '../services/normalizeId';
import type { LaunchpadEntry, LaunchpadSortMode } from '../types';
import { LAUNCHPAD_CATEGORIES } from '../utils/launchpadSubmit';
import {
  EMPTY_LAUNCHPAD_FILTER,
  isLaunchpadFilterActive,
  matchesLaunchpadFilter,
  type LaunchpadFilter,
} from '../utils/launchpadFilter';
import { discussionLink, hasDiscussion, useLaunchpadFeed } from './LaunchpadView/useLaunchpadFeed';
import { scrollBehavior } from '../lib/motion';

const LaunchpadSubmitModal = lazyNamed(() => import('./LaunchpadView/LaunchpadSubmitModal'), 'LaunchpadSubmitModal');

const ShareBadgeModal = lazyNamed(() => import('../components/ShareBadgeModal'), 'ShareBadgeModal');

interface LaunchpadViewProps extends AppContextProps {
  /** 深链定位的新品 id（高亮并滚动到卡片后经 `onFocusConsumed` 清除）。 */
  focusAppId?: string | null;
  onDismissNavigation?: () => void;
  onFocusConsumed?: () => void;
  /** 向侧栏上报页内匹配条目在设备筛选前的平台分布；卸载时上报 `null`。 */
  onDisplayPlatformCounts?: (counts: Record<PlatformId, number> | null) => void;
}

// 讨论弹窗连同 Markdown 渲染（marked）单独分块，打开讨论时才加载。
const LaunchpadDiscussionModal = lazyNamed(
  () => import('./LaunchpadView/LaunchpadDiscussionModal'),
  'LaunchpadDiscussionModal',
);
/** 未提供全局平台选择时视为全选。 */
const ALL_PLATFORMS: ReadonlySet<string> = new Set<string>(PLATFORM_IDS);

const viewFields = libraryFields('installedIds', 'installingIds', 'managedIds', 'customIds', 'selectedPlatforms', 'oauthUser');

export const LaunchpadView: React.FC<LaunchpadViewProps> = (props) => {
  const {
    selectedPlatforms = ALL_PLATFORMS,
    installedIds = EMPTY_IDS,
    installingIds,
    managedIds = null,
    customIds,
    oauthUser = null,
    focusAppId,
    onDismissNavigation,
    onFocusConsumed,
    onOpenDetail = noopAction,
    onQuickInstall = noopAction,
    onOpenDeveloper = noopAction,
    onOpenAccount = noopAction,
    onResetPlatformFilter,
    onDisplayPlatformCounts,
  } = useAppContextProps(props, viewFields);
  const { t } = useTranslation();
  const [sortMode, setSortMode] = useState<LaunchpadSortMode>('recommended');
  const [filter, setFilter] = useState<LaunchpadFilter>(EMPTY_LAUNCHPAD_FILTER);
  const [openSubmitMenu, setOpenSubmitMenu] = useState<'header' | 'empty' | null>(null);
  const [submitWizardOpen, setSubmitWizardOpen] = useState(false);
  const [shareEntry, setShareEntry] = useState<LaunchpadEntry | null>(null);
  const [discussionAppId, setDiscussionAppId] = useState<string | null>(null);
  const [highlightId, setHighlightId] = useState<string | null>(null);
  const { isMovingIn, handleMoveIn } = useMoveInToDraft();

  const loggedIn = Boolean(oauthUser && !oauthUser.is_expired);
  const authKey = loggedIn ? `1:${oauthUser?.login ?? ''}` : '0';
  const launchpad = useLaunchpadFeed({ loggedIn, authKey, onRequireLogin: onOpenAccount });
  const { feed, allEntries, loading, error, load } = launchpad;

  const discussionEntry = useMemo(
    () =>
      discussionAppId
        ? allEntries.find((e) => e.summary.id.toLowerCase() === discussionAppId) ?? null
        : null,
    [allEntries, discussionAppId],
  );

  // 页内匹配的作品计入平台分布，设备勾选只影响实际显示的卡片。
  const page = useMemo(() => {
    const matches = (e: LaunchpadEntry) => matchesLaunchpadFilter(e, filter);
    const spotlight = feed?.spotlight.filter(matches) ?? [];
    const items = feed?.items.filter(matches) ?? [];
    const summaries = [...spotlight, ...items].map((e) => e.summary);
    const other = new Set(summaries.filter((s) => !s.platforms.length).map((s) => s.id.toLowerCase()));
    return { spotlight, items, counts: feed ? selectPlatformCounts(summaries, other) : null };
  }, [feed, filter]);
  useReportPlatformCounts(page.counts, onDisplayPlatformCounts, { view: 'launchpad', resetOnUnmount: true });

  const matchesDevice = useCallback(
    (e: LaunchpadEntry) => matchPlatformSet(e.summary, selectedPlatforms as ReadonlySet<string>),
    [selectedPlatforms],
  );
  const visibleSpotlight = useMemo(() => page.spotlight.filter(matchesDevice), [page, matchesDevice]);
  const visibleRecent = useMemo(
    () => sortLaunchpadItems(page.items.filter(matchesDevice), sortMode),
    [page, matchesDevice, sortMode],
  );

  // 高亮滚动与自动清除定时器独立由 highlightId 驱动，避免 onFocusConsumed 清空 focusAppId 时立即取消定时器。
  useEffect(() => {
    if (!highlightId) return;
    const timer = window.setTimeout(() => {
      const escaped =
        typeof CSS !== 'undefined' && typeof CSS.escape === 'function'
          ? CSS.escape(highlightId)
          : highlightId.replace(/["\\]/g, '\\$&');
      const el = document.querySelector(`[data-launchpad-id="${escaped}"]`);
      el?.scrollIntoView?.({ behavior: scrollBehavior(), block: 'center' });
    }, 60);
    const clear = window.setTimeout(() => setHighlightId(null), 4000);
    return () => {
      window.clearTimeout(timer);
      window.clearTimeout(clear);
    };
  }, [highlightId]);

  useEffect(() => {
    if (!error || feed) return;
    setDiscussionAppId(null);
    setHighlightId(null);
    setShareEntry(null);
  }, [feed, error]);

  const closeDiscussion = useCallback(() => {
    setDiscussionAppId(null);
  }, []);

  const handleOpenDiscussion = useLatestCallback((entry: LaunchpadEntry) => {
    if (hasDiscussion(entry)) setDiscussionAppId(entry.summary.id.toLowerCase());
    else {
      const link = discussionLink(entry);
      if (link) void tauriApi.openUrl(link);
    }
  });

  // 卡片主点击：有绑定讨论时打开项目弹窗（详情从弹窗内跳转），否则直接打开应用详情。
  const handleOpenCard = useLatestCallback((entry: LaunchpadEntry) => {
    const id = entry.summary.id.toLowerCase();
    if (hasDiscussion(entry)) setDiscussionAppId(id);
    else onOpenDetail(entry.summary.id);
  });

  // 深链定位：清单就绪后消费一次性焦点目标，与点击卡片同一结果；不在清单里的作品打开应用详情。
  const consumeFocus = useLatestCallback((appId: string) => {
    const key = appId.toLowerCase();
    const target = allEntries.find((e) => e.summary.id.toLowerCase() === key);
    setFilter(EMPTY_LAUNCHPAD_FILTER);
    setHighlightId(key);
    setDiscussionAppId(null);
    if (target) handleOpenCard(target);
    else onOpenDetail(appId);
    onFocusConsumed?.();
  });
  const focusSettled = feed !== null || error !== null;
  useEffect(() => {
    if (focusAppId && focusSettled) consumeFocus(focusAppId);
  }, [focusAppId, focusSettled, consumeFocus]);

  const handleUpvote = useLatestCallback((entry: LaunchpadEntry) => {
    // 未登录或无讨论绑定时不发写请求：转交讨论入口（弹窗登录引导或外链回落）。
    if (!loggedIn || !hasDiscussion(entry)) {
      handleOpenDiscussion(entry);
      return;
    }
    void launchpad.upvote(entry);
  });

  const handleOpenMaker = useLatestCallback((entry: LaunchpadEntry) => {
    const login = entry.maker.login || entry.summary.owner;
    if ((entry.summary.forge || 'github') === 'github') onOpenDeveloper(login);
    else if (entry.maker.html_url) void tauriApi.openUrl(entry.maker.html_url);
  });

  const handleOpenSource = useLatestCallback((entry: LaunchpadEntry) => {
    const app = entry.summary;
    const host = app.forge_host || 'github.com';
    const coord = parseLaunchpadCoord(app.id);
    void tauriApi.openUrl(coord?.forge === 'gitlab' ? projectUrl(coord) : `https://${host}/${app.owner}/${app.repo}`);
  });

  const submitIssueUrl = feed?.submit_issue_url;
  const submitWebUrl = feed?.submit_web_url;
  const openSubmit = (url: string | undefined) => {
    setOpenSubmitMenu(null);
    if (url) void tauriApi.openUrl(url);
  };

  const renderCard = (entry: LaunchpadEntry, variant: 'spotlight' | 'recent') => {
    const id = entry.summary.id;
    const key = id.toLowerCase();
    return (
      <LaunchpadCard
        key={key}
        entry={entry}
        variant={variant}
        highlighted={highlightId === key}
        platformLoading={false}
        isInstalled={selectIsInstalled(id, installedIds)}
        isManaged={selectManagedState(id, managedIds)}
        isInstalling={installingIds?.has(normalizeId(id)) ?? false}
        isStarring={launchpad.isStarring(id)}
        isUpvoting={launchpad.isUpvoting(id)}
        upvoted={Boolean(entry.viewer_has_upvoted)}
        isMovingIn={isMovingIn(id)}
        isCustomExisting={hasIdAliasMatch(entry.summary, customIds)}
        onOpen={handleOpenCard}
        onOpenDetail={onOpenDetail}
        onQuickInstall={onQuickInstall}
        onOpenMaker={handleOpenMaker}
        onToggleStar={launchpad.toggleStar}
        onUpvote={handleUpvote}
        onOpenDiscussion={handleOpenDiscussion}
        onOpenSource={handleOpenSource}
        onMoveInApp={handleMoveIn}
        onShareBadge={setShareEntry}
      />
    );
  };

  const settled = !loading && !error;
  const rawEmpty = feed !== null && allEntries.length === 0;
  const filteredOut =
    selectedPlatforms.size === 0 || (allEntries.length > 0 && visibleSpotlight.length === 0 && visibleRecent.length === 0);
  const pageFiltered = isLaunchpadFilterActive(filter);
  const patchFilter = (patch: Partial<LaunchpadFilter>) => setFilter((prev) => ({ ...prev, ...patch }));
  const categoryOptions = useMemo(
    () => [
      { value: '', label: t('launchpad.filter.all_categories') },
      ...LAUNCHPAD_CATEGORIES.map((key) => ({ value: key as string, label: t(`categories.cat_${key}_name`) })),
    ],
    [t],
  );

  const sortOptions = [
    { value: 'recommended' as const, label: t('launchpad.sort.recommended') },
    { value: 'latest' as const, label: t('launchpad.sort.latest') },
    { value: 'discussions' as const, label: t('launchpad.sort.discussions') },
  ];

  const submitButton = (
    slot: 'header' | 'empty',
    variant: 'fill' | 'primary',
    align: 'right' | 'center',
  ) => {
    const isOpen = openSubmitMenu === slot;
    return (
      <span className="launchpad-submit">
        <button
          type="button"
          className={`btn-fluent btn-${variant} btn-compact`}
          aria-haspopup="menu"
          aria-expanded={isOpen}
          onClick={() => setOpenSubmitMenu((v) => (v === slot ? null : slot))}
        >
          <Plus size={13} strokeWidth={1.5} aria-hidden="true" />
          <span>{t('launchpad.submit')}</span>
        </button>
        <FlyoutMenu isOpen={isOpen} onClose={() => setOpenSubmitMenu(null)} align={align} width={280}>
          <button
            type="button"
            role="menuitem"
            className="flyout-item"
            onClick={() => {
              setOpenSubmitMenu(null);
              setSubmitWizardOpen(true);
            }}
          >
            <span className="flyout-item-icon"><SearchCheck size={14} strokeWidth={1.5} /></span>
            <span className="flyout-item-content">
              <span className="flyout-item-title"><span>{t('launchpad.submit_wizard')}</span></span>
            </span>
          </button>
          <button type="button" role="menuitem" className="flyout-item" onClick={() => openSubmit(submitIssueUrl)}>
            <span className="flyout-item-icon"><FilePlus size={14} strokeWidth={1.5} /></span>
            <span className="flyout-item-content">
              <span className="flyout-item-title"><span>{t('launchpad.submit_issue')}</span></span>
            </span>
          </button>
          <button type="button" role="menuitem" className="flyout-item" onClick={() => openSubmit(submitWebUrl)}>
            <span className="flyout-item-icon"><BookOpen size={14} strokeWidth={1.5} /></span>
            <span className="flyout-item-content">
              <span className="flyout-item-title"><span>{t('launchpad.submit_web')}</span></span>
            </span>
          </button>
        </FlyoutMenu>
      </span>
    );
  };

  return (
    <ViewShell viewClass="launchpad-view">
      <PageHeader
        title={t('launchpad.title')}
        actions={
          <>
            <button
              type="button"
              className="btn-fluent btn-ghost btn-compact btn-icon-only"
              title={t('launchpad.refresh')}
              aria-label={t('launchpad.refresh')}
              disabled={loading}
              onClick={() => load(true)}
            >
              <RefreshCw size={13} strokeWidth={1.5} aria-hidden="true" className={loading ? 'icon-spin' : ''} />
            </button>
            {submitButton('header', 'fill', 'right')}
          </>
        }
      />

      {feed?.is_stale && !loading && (
        <StatusBanner
          tone="warning"
          icon={<WifiOff size={13} strokeWidth={1.5} aria-hidden="true" />}
          className="launchpad-stale-bar"
          actions={
            <button type="button" className="btn-fluent btn-ghost btn-compact" onClick={() => load(true)}>
              {t('launchpad.refresh')}
            </button>
          }
        >
          {t('launchpad.stale_notice')}
        </StatusBanner>
      )}

      {allEntries.length > 0 && (
        <div className="launchpad-toolbar" role="search">
          <SearchBox
            className="launchpad-search"
            query={filter.query}
            onChange={(query) => patchFilter({ query })}
            placeholder={t('launchpad.filter.search')}
            clearLabel={t('launchpad.filter.clear_search')}
          />
          <SelectMenu
            value={filter.category}
            options={categoryOptions}
            onChange={(category) => patchFilter({ category })}
            label={t('launchpad.filter.category')}
            testId="launchpad-category-filter"
          />
        </div>
      )}

      {error && allEntries.length === 0 ? (
        <FilterEmptyState
          className="launchpad-error"
          icon={<WifiOff size={40} strokeWidth={1.5} />}
          title={t('launchpad.error_title')}
          description={t('launchpad.error_desc')}
          resetLabel={t('launchpad.retry')}
          onReset={() => load(true)}
        />
      ) : feed === null ? null : filteredOut ? (
        pageFiltered && selectedPlatforms.size > 0 ? (
          <FilterEmptyState
            title={t('launchpad.filter.empty_title')}
            description={t('launchpad.filter.empty_desc')}
            resetLabel={t('launchpad.filter.reset')}
            onReset={() => setFilter(EMPTY_LAUNCHPAD_FILTER)}
            variant="secondary"
          />
        ) : (
          <FilterEmptyState
            title={t('launchpad.filter_empty_title')}
            description={t('launchpad.filter_empty_desc')}
            resetLabel={t('launchpad.reset_device_filter')}
            onReset={resolvePlatformReset(onResetPlatformFilter)}
          />
        )
      ) : rawEmpty ? (
        <div className="empty-state-card launchpad-empty">
          <Rocket size={32} strokeWidth={1.5} aria-hidden="true" />
          <h4>{t('launchpad.empty_title')}</h4>
          <p>{t('launchpad.empty_desc')}</p>
          {submitButton('empty', 'primary', 'center')}
        </div>
      ) : (
        <>
          {visibleSpotlight.length > 0 && (
            <section className="launchpad-section" aria-labelledby="launchpad-spotlight-title">
              <h3 className="section-title launchpad-section-title" id="launchpad-spotlight-title">
                <Pin size={15} strokeWidth={1.5} aria-hidden="true" />
                <span>{t('launchpad.spotlight_title')}</span>
                <CountBadge value={visibleSpotlight.length} />
              </h3>
              <div className="card-grid card-grid-wide">
                {visibleSpotlight.map((e) => renderCard(e, 'spotlight'))}
              </div>
            </section>
          )}
          <section className="launchpad-section" aria-labelledby="launchpad-recent-title">
            <div className="launchpad-section-head">
              <h3 className="section-title launchpad-section-title" id="launchpad-recent-title">
                <span>{t('launchpad.recent_title')}</span>
                {settled && <CountBadge value={visibleRecent.length} />}
              </h3>
              <SegmentedControl<LaunchpadSortMode>
                value={sortMode}
                onChange={setSortMode}
                options={sortOptions}
                size="compact"
                ariaLabel={t('launchpad.sort_aria')}
              />
            </div>
            <div className="card-grid card-grid-wide" data-testid="launchpad-recent-grid">
              {visibleRecent.map((e) => renderCard(e, 'recent'))}
            </div>
          </section>
        </>
      )}

      {discussionEntry && (
        <React.Suspense fallback={null}>
          <LaunchpadDiscussionModal
            key={`${authKey}:${discussionEntry.summary.id.toLowerCase()}`}
            entry={discussionEntry}
            oauthUser={oauthUser}
            actions={launchpad}
            onClose={() => { onDismissNavigation?.(); closeDiscussion(); }}
            onOpenDetail={onOpenDetail}
            onOpenDeveloper={onOpenDeveloper}
            onOpenMaker={handleOpenMaker}
            onOpenAccount={onOpenAccount}
          />
        </React.Suspense>
      )}

      {submitWizardOpen && (
        <React.Suspense fallback={null}>
          <LaunchpadSubmitModal
            submitIssueUrl={submitIssueUrl}
            oauthUser={oauthUser}
            onClose={() => setSubmitWizardOpen(false)}
          />
        </React.Suspense>
      )}

      {shareEntry && (
        <React.Suspense fallback={null}>
          <ShareBadgeModal
            id={shareEntry.summary.id}
            name={shareEntry.summary.name}
            kind="launchpad"
            layer="base"
            onClose={() => setShareEntry(null)}
          />
        </React.Suspense>
      )}
    </ViewShell>
  );
};
