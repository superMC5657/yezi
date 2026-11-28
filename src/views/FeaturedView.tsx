import React, { useCallback, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import '../i18n';
import {
  AlertTriangle,
  ArrowRight,
  Clock,
  Compass,
  LayoutGrid,
  Lock,
  RefreshCw,
  Search,
  SlidersHorizontal,
  Sparkles,
  X,
} from 'lucide-react';
import { EmptyState } from '../components/EmptyState';
import type { AppSummary, FeaturedPick, FeaturedShelf, FeedbackScope } from '../types';
import type { InstallStatus } from '../components/InstallActionButton';
import { EMPTY_IDS, FilterEmptyState, ViewAppActions, ViewShell, noopAction, resolvePlatformReset } from './ViewShell';
import { useAppContextProps } from '../app/AppContext';
import { isInstalled as selectIsInstalled, selectManagedState } from '../app/selectors';
import { normalizeId } from '../services/normalizeId';
import { tauriApi } from '../services/api';
import { visitSeed } from '../services/visitSeed';
import { notifyToast } from '../useToasts';
import { useRowAnnotator, useRowIconBackfill } from './shared/useRowAnnotations';
import { useFeaturedPage } from './FeaturedView/useFeaturedPage';
import { InterestPicker } from './FeaturedView/InterestPicker';
import { categoryName, formatReasons, seedDisplayName, seedPhrase } from './FeaturedView/reasons';
import { HeroBanner, pickHeroPeers } from './FeaturedView/HeroBanner';
import { SHELF_CARD_MAX, ShelfCard } from './FeaturedView/ShelfCard';
import { RecentStrip } from './FeaturedView/RecentStrip';

/** 「最近浏览 / 继续查看」区块最多展示的卡片数量。 */
const RECENT_SECTION_MAX = 8;

// 会话内记住用户关掉的提示（不落库：下次启动再出现一次）。
let interestPickerSkipped = false;
let affinityOffHintClosed = false;

interface FeaturedViewProps extends ViewAppActions {
  recentlyViewedApps?: AppSummary[];
  onClearRecentViews?: () => void;
  onOpenCategory: (category: string) => void;
  onNavigateLatest: () => void;
  /** 打开设置页隐私看板（`#settings-affinity`）。 */
  onOpenAffinitySettings: () => void;
}

export const FeaturedView: React.FC<FeaturedViewProps> = (props) => {
  const {
    apps,
    installedIds = EMPTY_IDS,
    installingIds,
    managedIds = null,
    recentlyViewedApps = [],
    onOpenDetail = noopAction,
    onQuickInstall = noopAction,
    onClearRecentViews,
    onResetPlatformFilter,
    localApps,
    onOpenCategory,
    onNavigateLatest,
    onOpenAffinitySettings,
  } = useAppContextProps(props);
  const { t } = useTranslation();
  const seed = useMemo(() => visitSeed(), []);
  const allowedIds = useMemo(() => apps.map((a) => a.id), [apps]);
  const { page, loading, failed, reload, dismissedIds, dismiss } = useFeaturedPage(allowedIds, seed);
  const annotate = useRowAnnotator(apps, localApps);

  const appById = useMemo(() => {
    const m = new Map<string, AppSummary>();
    for (const a of apps) {
      const k = a.id.toLowerCase();
      if (!m.has(k)) m.set(k, a);
    }
    return m;
  }, [apps]);

  const state = page?.profile_state ?? 'off';
  const personalized = state === 'warm' || state === 'rich';

  // 推荐行以合并目录中的同 id 行为准（图标、星数、平台随目录补齐），再叠加收录标记。
  const toRow = useCallback(
    (pick: FeaturedPick): AppSummary => annotate(appById.get(pick.app.id.toLowerCase()) ?? pick.app),
    [annotate, appById],
  );
  const visible = useCallback(
    (pick: FeaturedPick) => !dismissedIds.has(pick.app.id.toLowerCase()),
    [dismissedIds],
  );

  const [pickerHidden, setPickerHidden] = useState(interestPickerSkipped);
  // 冷启动时兴趣选择卡占 hero 位；跳过后 hero 回到该位置。
  const showPicker = state === 'cold' && !pickerHidden;

  // hero 位置固定：大卡与小卡各自就地移除，不互相补位。
  const heroSlots = useMemo(() => (showPicker ? [] : (page?.hero ?? [])), [showPicker, page]);
  const mainHero = heroSlots[0] && visible(heroSlots[0]) ? heroSlots[0] : undefined;
  const sideHero = useMemo(() => heroSlots.slice(1).filter(visible), [heroSlots, visible]);
  const hero = useMemo(() => (mainHero ? [mainHero, ...sideHero] : sideHero), [mainHero, sideHero]);
  const shelves = useMemo(
    () =>
      (page?.shelves ?? [])
        .map((s) => ({ ...s, items: s.items.filter(visible).slice(0, SHELF_CARD_MAX) }))
        .filter((s) => s.items.length > 0),
    [page, visible],
  );
  const recentRows = useMemo(
    () =>
      recentlyViewedApps
        .slice(0, RECENT_SECTION_MAX)
        .map((r) => annotate(appById.get(r.id.toLowerCase()) ?? r)),
    [recentlyViewedApps, appById, annotate],
  );

  const iconRows = useMemo(
    () => [
      ...hero.map(toRow),
      ...shelves.flatMap((s) => s.items.map(toRow)),
      ...recentRows,
    ],
    [hero, shelves, toRow, recentRows],
  );
  useRowIconBackfill(iconRows);

  const mainHeroRow = mainHero ? toRow(mainHero) : undefined;
  const heroPeers = useMemo(() => (mainHeroRow ? pickHeroPeers(mainHeroRow, apps) : []), [mainHeroRow, apps]);
  const heroTitle = personalized ? t('featured.hero_title') : t('featured.hero_title_editorial');

  const handleDismiss = useCallback(
    (app: AppSummary, scope: FeedbackScope) => {
      void dismiss(app.id, scope, app.category).then((ok) => {
        if (!ok) notifyToast(t('featured.feedback.failed'), 'error');
      });
    },
    [dismiss, t],
  );

  const [offHintHidden, setOffHintHidden] = useState(affinityOffHintClosed);
  const saveInterests = useCallback(
    async (categories: string[]) => {
      try {
        await tauriApi.saveInterestSeeds(categories);
        reload();
        return true;
      } catch {
        notifyToast(t('featured.interest.failed'), 'error');
        return false;
      }
    },
    [reload, t],
  );

  if (apps.length === 0) {
    return (
      <ViewShell viewClass="home-view featured-view">
        <FilterEmptyState
          style={{ marginTop: '40px' }}
          icon={<Search size={40} strokeWidth={1.5} />}
          title={t('featured.empty_title')}
          description={t('featured.empty_desc')}
          resetLabel={t('featured.reset_device_filter')}
          onReset={resolvePlatformReset(onResetPlatformFilter)}
        />
      </ViewShell>
    );
  }

  const installStatus = (id: string): InstallStatus => ({
    isInstalled: selectIsInstalled(id, installedIds),
    isManaged: selectManagedState(id, managedIds),
    isInstalling: Boolean(installingIds?.has(normalizeId(id))),
  });

  const shelfCard = (app: AppSummary, reasonText?: string, eager = false) => (
    <ShelfCard
      key={app.id}
      app={app}
      eager={eager}
      reasonText={reasonText}
      install={installStatus(app.id)}
      onOpenDetail={onOpenDetail}
      onQuickInstall={onQuickInstall}
      onDismiss={handleDismiss}
    />
  );

  const shelfHeader = (shelf: FeaturedShelf) => {
    switch (shelf.kind) {
      case 'because_you':
        return {
          icon: <Sparkles size={16} />,
          title: seedPhrase(t, shelf.seed_relation ?? 'favorite', seedDisplayName(shelf.seed_id ?? '', appById)),
        };
      case 'category_pick': {
        const cat = categoryName(t, shelf.category ?? '');
        return {
          icon: <LayoutGrid size={16} />,
          title: personalized
            ? t('featured.shelf.category_for_you', { category: cat })
            : t('featured.shelf.category_editorial', { category: cat }),
          action: shelf.category
            ? { label: t('featured.shelf.open_category'), onClick: () => onOpenCategory(shelf.category!) }
            : undefined,
        };
      }
      case 'explore':
        return {
          icon: <Compass size={16} />,
          title: t('featured.shelf.explore'),
          subtitle: t('featured.shelf.explore_desc'),
        };
      case 'fresh':
        return {
          icon: <Clock size={16} />,
          title: t('featured.shelf.fresh'),
          action: { label: t('featured.shelf.view_all'), onClick: onNavigateLatest },
        };
      default:
        return { icon: <Sparkles size={16} />, title: '' };
    }
  };

  return (
    <ViewShell viewClass="home-view featured-view">
      {page && personalized && (
        <div className="featured-status" data-testid="featured-status">
          <span className="featured-status-text">
            <Lock size={13} aria-hidden="true" />
            <span>{t('featured.status.signals', { count: page.signal_count })}</span>
          </span>
          <span className="featured-status-side">
            {page.top_categories.map((c) => (
              <span key={c} className="featured-chip">
                {categoryName(t, c)}
              </span>
            ))}
            <button
              type="button"
              className="btn-fluent btn-secondary btn-sm"
              data-testid="featured-open-preferences"
              onClick={onOpenAffinitySettings}
            >
              <SlidersHorizontal size={12} aria-hidden="true" />
              <span>{t('featured.status.preferences')}</span>
            </button>
          </span>
        </div>
      )}
      {page && state === 'off' && !offHintHidden && (
        <div className="featured-status" data-testid="featured-off-hint">
          <span className="featured-status-text">
            <Lock size={13} aria-hidden="true" />
            <span>{t('featured.status.off')}</span>
          </span>
          <span className="featured-status-side">
            <button type="button" className="btn-fluent btn-secondary btn-sm" onClick={onOpenAffinitySettings}>
              <span>{t('featured.status.turn_on')}</span>
            </button>
            <button
              type="button"
              className="btn-fluent btn-ghost btn-sm"
              aria-label={t('featured.status.close_hint')}
              title={t('featured.status.close_hint')}
              onClick={() => {
                affinityOffHintClosed = true;
                setOffHintHidden(true);
              }}
            >
              <X size={12} aria-hidden="true" />
            </button>
          </span>
        </div>
      )}

      {showPicker && (
        <InterestPicker
          onSave={saveInterests}
          onSkip={() => {
            interestPickerSkipped = true;
            setPickerHidden(true);
          }}
        />
      )}

      {!page && loading && (
        <div className="hero-banner featured-hero-skeleton" data-testid="featured-skeleton" aria-hidden="true">
          <div className="feed-skeleton-lines">
            <div className="skeleton-box feed-skeleton-line-main" />
            <div className="skeleton-box feed-skeleton-line-sub" />
          </div>
        </div>
      )}

      {!page && !loading && failed && (
        <EmptyState
          icon={<AlertTriangle size={40} strokeWidth={1.5} />}
          title={t('latest.list_error')}
          action={
            <button
              type="button"
              className="btn-fluent btn-secondary"
              data-testid="featured-retry"
              onClick={reload}
            >
              <RefreshCw size={14} strokeWidth={1.5} aria-hidden="true" />
              <span>{t('latest.retry')}</span>
            </button>
          }
        />
      )}

      {hero.length > 0 && (
        <>
          {/* 有大卡时区块标题渲染为大卡顶部的小标题；只有小卡时单列一行。 */}
          {!mainHero && (
            <div className="section-header">
              <h3 className="section-title">
                <Sparkles size={16} />
                <span>{heroTitle}</span>
              </h3>
            </div>
          )}
          {mainHero && mainHeroRow && (
            <HeroBanner
              app={mainHeroRow}
              eyebrow={heroTitle}
              peers={heroPeers}
              reasonText={formatReasons(t, mainHero.reasons, appById)}
              install={installStatus(mainHeroRow.id)}
              onOpenDetail={onOpenDetail}
              onQuickInstall={onQuickInstall}
              onDismiss={handleDismiss}
            />
          )}
          {sideHero.length > 0 && (
            <div className="featured-card-grid featured-card-grid-pair" data-testid="featured-hero-side">
              {sideHero.map((p) => shelfCard(toRow(p), formatReasons(t, p.reasons, appById), true))}
            </div>
          )}
        </>
      )}

      {shelves.map((shelf, i) => {
        const head = shelfHeader(shelf);
        return (
          <section key={`${shelf.kind}-${shelf.seed_id ?? shelf.category ?? i}`} data-testid={`featured-shelf-${shelf.kind}`}>
            <div className="section-header">
              <h3 className="section-title">
                {head.icon}
                <span>{head.title}</span>
              </h3>
              {head.action && (
                <button type="button" className="btn-fluent btn-ghost btn-sm" onClick={head.action.onClick}>
                  <span>{head.action.label}</span>
                  <ArrowRight size={12} aria-hidden="true" />
                </button>
              )}
            </div>
            {head.subtitle && <p className="featured-shelf-subtitle">{head.subtitle}</p>}
            <div className="featured-card-grid" data-testid="featured-shelf-cards">
              {shelf.items.map((p) => shelfCard(toRow(p), formatReasons(t, p.reasons, appById)))}
            </div>
          </section>
        );
      })}

      {recentRows.length > 0 && (
        <RecentStrip apps={recentRows} onOpenDetail={onOpenDetail} onClear={onClearRecentViews} />
      )}
    </ViewShell>
  );
};
