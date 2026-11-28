import React, { memo } from 'react';
import { useTranslation } from 'react-i18next';
import '../i18n';
import { Inbox, Download } from 'lucide-react';
import { AppSummary, FeedbackScope } from '../types';
import { AppIconFrame } from './AppIconFrame';
import { FeedbackMenu } from './FeedbackMenu';
import { InstallActionButton } from './InstallActionButton';
import { StarTag } from './StarTag';
import { cardActivationKeyDown, cardDescription } from './cardDisplay';
import { VerifiedBadge, resolveVerifiedBadgeVariant } from './VerifiedBadge';
import { PlatformIcon, ForgeIcon, WatchEyeIcon } from './icons/PlatformIcons';
import { PLATFORM_META, type PlatformId } from '../lib/platformFilter';
import { arePlatformsEqual, getCategoryLabel, isAppCataloged } from '../utils/appHelper';

interface AppCardProps {
  app: AppSummary;
  isInstalled: boolean;
  /** 已纳管状态：`null` 表示列表尚未加载（已安装命中时渲染中性占位）。 */
  isManaged: boolean | null;
  isInstalling?: boolean;
  isFavorite?: boolean;
  isWatched?: boolean;
  /** 加载中态（summary 为空且详情尚未落定）：此时不渲染 Other 徽标，改以占位保持布局稳定。 */
  platformLoading: boolean;
  /** 趋势榜涨星数（>0 才渲染徽标，缺席时不渲染）。 */
  trendGain?: number;
  /** 已按当前语言格式化好的涨星文案，如“本周 +1.2k”。 */
  trendGainText?: string;
  className?: string;
  /** 首屏卡片传入 true（图标 eager），其余默认 lazy，避免全网格抢加载。 */
  eager?: boolean;
  /** 收录时间徽标（最新入库视图传入 true）：透出收录日期。不传则不渲染。 */
  showAddedAtBadge?: boolean;
  onOpenDetail: (id: string) => void;
  onQuickInstall: (id: string) => void;
  onToggleFavorite?: (id: string) => void;
  onToggleWatch?: (id: string) => void;
  /** 移入收录回调：仅未收录非草稿行且 `isCustomExisting` 为假时渲染。 */
  onMoveInApp?: (app: AppSummary) => void;
  /** 移入进行中（禁用态，防重复提交）。 */
  isMovingIn?: boolean;
  /** 草稿已存在（隐藏移入入口，避免重复添加）。 */
  isCustomExisting?: boolean;
  /** 占位行手动加载详情开关（点击触发 `onLoadDetail`）。 */
  showLoadDetail?: boolean;
  onLoadDetail?: (id: string) => void;
  /** 推荐理由（精选页传入，已格式化）：描述下方一行次要文字，缺席不渲染。 */
  reasonText?: string;
  /** 商业软件平替命中词（搜索结果页按需传入）：以 `.status-tag` 展示「可替代 X」。 */
  alternativeHint?: string;
  /** 推荐负反馈入口（精选页推荐区块传入）：「不感兴趣」与「少推这类」，缺席不渲染菜单。 */
  onDismiss?: (app: AppSummary, scope: FeedbackScope) => void;
}

function isAppVisualEqual(prev: AppSummary, next: AppSummary): boolean {
  if (prev === next) return true;
  const prevCataloged = (prev as { is_cataloged?: unknown }).is_cataloged;
  const nextCataloged = (next as { is_cataloged?: unknown }).is_cataloged;
  const prevSource = (prev as { source?: unknown }).source;
  const nextSource = (next as { source?: unknown }).source;
  const prevStatus = (prev as { status?: unknown }).status;
  const nextStatus = (next as { status?: unknown }).status;
  return (
    prev.id === next.id &&
    prev.icon === next.icon &&
    prev.icon_bg === next.icon_bg &&
    prev.name === next.name &&
    prev.description === next.description &&
    prev.description_en === next.description_en &&
    prev.owner === next.owner &&
    prev.repo === next.repo &&
    prev.stars === next.stars &&
    prev.forks === next.forks &&
    prev.license === next.license &&
    prev.latest_version === next.latest_version &&
    prev.category === next.category &&
    prev.category_name === next.category_name &&
    prev.is_verified === next.is_verified &&
    prev.forge === next.forge &&
    prev.forge_host === next.forge_host &&
    prev.homepage === next.homepage &&
    prev.added_at === next.added_at &&
    prevCataloged === nextCataloged &&
    prevSource === nextSource &&
    prevStatus === nextStatus &&
    arePlatformsEqual(prev.platforms, next.platforms)
  );
}

function areAppCardPropsEqual(prev: AppCardProps, next: AppCardProps): boolean {
  // managed 三态比较：null（未知）与 boolean 严格区分，未知→已知必重渲染（消灭占位残留）。
  const managedKey = (v: boolean | null): string =>
    v === null ? 'unknown' : String(v);
  return (
    isAppVisualEqual(prev.app, next.app) &&
    prev.isInstalled === next.isInstalled &&
    managedKey(prev.isManaged) === managedKey(next.isManaged) &&
    (prev.isInstalling ?? false) === (next.isInstalling ?? false) &&
    (prev.isFavorite ?? false) === (next.isFavorite ?? false) &&
    (prev.isWatched ?? false) === (next.isWatched ?? false) &&
    (prev.platformLoading) === (next.platformLoading) &&
    prev.trendGain === next.trendGain &&
    prev.trendGainText === next.trendGainText &&
    prev.className === next.className &&
    (prev.eager ?? false) === (next.eager ?? false) &&
    (prev.showAddedAtBadge ?? false) === (next.showAddedAtBadge ?? false) &&
    (prev.isMovingIn ?? false) === (next.isMovingIn ?? false) &&
    (prev.isCustomExisting ?? false) === (next.isCustomExisting ?? false) &&
    (prev.showLoadDetail ?? false) === (next.showLoadDetail ?? false) &&
    prev.reasonText === next.reasonText &&
    prev.alternativeHint === next.alternativeHint &&
    prev.onDismiss === next.onDismiss &&
    prev.onOpenDetail === next.onOpenDetail &&
    prev.onQuickInstall === next.onQuickInstall &&
    prev.onToggleFavorite === next.onToggleFavorite &&
    prev.onToggleWatch === next.onToggleWatch &&
    prev.onMoveInApp === next.onMoveInApp &&
    prev.onLoadDetail === next.onLoadDetail
  );
}

export const AppCard: React.FC<AppCardProps> = memo(({
  app,
  isInstalled,
  isManaged,
  isInstalling = false,
  isFavorite = false,
  isWatched = false,
  platformLoading,
  trendGain,
  trendGainText,
  className,
  eager = false,
  showAddedAtBadge = false,
  onOpenDetail,
  onQuickInstall,
  onToggleFavorite,
  onToggleWatch,
  onMoveInApp,
  isMovingIn = false,
  isCustomExisting = false,
  showLoadDetail = false,
  onLoadDetail,
  reasonText,
  alternativeHint,
  onDismiss,
}) => {
  const { t, i18n } = useTranslation();
  const displayName = app.name;
  const displayDesc = cardDescription(app, i18n.language, t('trends.no_desc'));
  const displayCategory = getCategoryLabel(app.category, app.category_name, t);
  // 平台徽标三态：有平台展示 OS 图标；已确认 other 展示 Other 徽标；
  // 加载中（summary 为空且详情未落定）不展示 Other，改以同尺寸占位避免布局跳动。
  const hasPlatforms = !!app.platforms && app.platforms.length > 0;
  const showLoadingPlaceholder = !hasPlatforms && platformLoading;
  const showOther = !hasPlatforms && !platformLoading;
  const otherLabel = t('nav.platforms_other');
  const supportedDevicesLabel = t('app.supported_devices');
  // 已认证蓝标优先，本地收录橘黄次之，其余无标（verified 蓝不动）。
  const badgeVariant = resolveVerifiedBadgeVariant(app);
  // 自维护角标：source=custom 即本地草稿行；category external 原样保留，
  // 判定仅看 source，不改 isAppCataloged 口径。
  const isCustomRow = (app as { source?: unknown }).source === 'custom';
  const customBadgeLabel = t('app.custom_badge');
  // 移入收录入口门控：仅未收录且未认证/未本地收录的行生效；
  // 已收录 / 已认证蓝标 / 本地收录黄标 / custom 草稿行 / custom 已存在一律不渲染，避免误点。
  const showMoveIn =
    Boolean(onMoveInApp) &&
    !isAppCataloged(app) &&
    !isCustomRow &&
    badgeVariant === null &&
    !isCustomExisting;
  const moveInLabel = isMovingIn
    ? t('custom.moving_in')
    : t('custom.move_in');
  // 占位行手动加载：仅调用方显式传入 showLoadDetail 时渲染，点击拉详情升级富卡。
  const showLoadRow = showLoadDetail && typeof onLoadDetail === 'function';
  const loadDetailLabel = t('favorites.load_detail');

  return (
    <div
      className={className ? `app-card ${className}` : 'app-card'}
      onClick={() => onOpenDetail(app.id)}
      role="button"
      tabIndex={0}
      onKeyDown={cardActivationKeyDown(() => onOpenDetail(app.id))}
    >
      <div className="app-card-header">
        <AppIconFrame
          size="md"
          icon={app.icon}
          name={displayName}
          appId={app.id}
          iconBg={app.icon_bg}
          loading={eager ? 'eager' : 'lazy'}
        />
        <div className="app-meta">
          <div className="app-title">
            <span className="app-name">{displayName}</span>
            {badgeVariant === 'verified' && <VerifiedBadge size="sm" variant="verified" />}
            {badgeVariant === 'local' && <VerifiedBadge size="sm" variant="local" />}
          </div>
          <div className="app-owner">
            {app.owner} · {displayCategory}
          </div>
        </div>

        {onToggleWatch ? (
          <button
            className={`btn-fav-card ${isWatched ? 'active' : ''}`}
            onClick={(e) => {
              e.stopPropagation();
              onToggleWatch(app.id);
            }}
            title={isWatched ? t('app.watch_active') : t('app.watch_inactive')}
            aria-label={isWatched ? t('app.watch_active') : t('app.watch_inactive')}
            style={isWatched ? { color: 'var(--brand-primary)' } : undefined}
          >
            <WatchEyeIcon isWatched={isWatched} />
          </button>
        ) : (
          <span className="btn-fav-card btn-fav-placeholder" aria-hidden="true" />
        )}
        {onToggleFavorite ? (
          <button
            className={`btn-fav-card ${isFavorite ? 'active' : ''}`}
            onClick={(e) => {
              e.stopPropagation();
              onToggleFavorite(app.id);
            }}
            title={isFavorite ? t('app.fav_active') : t('app.fav_inactive')}
            aria-label={isFavorite ? t('app.fav_active') : t('app.fav_inactive')}
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill={isFavorite ? '#eab308' : 'none'} stroke={isFavorite ? '#eab308' : 'currentColor'} strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
              <path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z" />
            </svg>
          </button>
        ) : (
          <span className="btn-fav-card btn-fav-placeholder" aria-hidden="true" />
        )}
      </div>

      <p className="app-desc" title={displayDesc}>{displayDesc}</p>
      {reasonText && (
        <p className="app-reason" title={reasonText} data-testid={`reason-${app.id}`}>
          {reasonText}
        </p>
      )}

      <div className="app-card-footer">
        <div className="app-tags">
          <StarTag stars={app.stars} />
          {showAddedAtBadge && app.added_at && (
            <span
              className="app-tag"
              title={t('latest.added_at_badge', { date: app.added_at })}
              style={{
                fontSize: '11px',
                color: 'var(--text-tertiary)',
              }}
            >
              <span>{t('latest.added_at_badge', { date: app.added_at })}</span>
            </span>
          )}
          {isCustomRow && (
            <span
              className="app-tag app-tag-custom"
              title={customBadgeLabel}
              aria-label={customBadgeLabel}
              style={{
                border: '1px dashed var(--border-nav-active)',
                color: 'var(--brand-primary)',
                fontWeight: 600,
              }}
            >
              <span>{customBadgeLabel}</span>
            </span>
          )}
          {typeof trendGain === 'number' && trendGain > 0 && trendGainText && (
            <span className="app-tag trend-gain" title={trendGainText}>
              {trendGainText}
            </span>
          )}
          {alternativeHint && (
            <span
              className="status-tag"
              data-testid={`alt-hint-${app.id}`}
              title={t('search.alternative_to', { target: alternativeHint })}
            >
              {t('search.alternative_to', { target: alternativeHint })}
            </span>
          )}
          {showLoadingPlaceholder ? (
            <span
              className="app-tag app-tag-platforms app-tag-platforms-loading"
              title={supportedDevicesLabel}
              aria-label={supportedDevicesLabel}
              style={{ display: 'inline-flex', alignItems: 'center', gap: '4px', padding: '2px 6px', cursor: 'default', opacity: 0.55, minWidth: '52px', justifyContent: 'center' }}
            >
              <span
                aria-hidden="true"
                style={{ width: '34px', height: '10px', borderRadius: '3px', background: 'var(--border-subtle)', display: 'inline-block' }}
              />
            </span>
          ) : (
            <span
              className="app-tag app-tag-platforms"
              title={hasPlatforms ? `${supportedDevicesLabel}: ${app.platforms!.map((p) => PLATFORM_META[p.toLowerCase() as PlatformId]?.label || p).join(', ')}` : `${supportedDevicesLabel}: ${otherLabel}`}
              style={{ display: 'inline-flex', alignItems: 'center', gap: '4px', padding: '2px 6px', cursor: 'default', minWidth: '52px', justifyContent: 'center' }}
            >
              {hasPlatforms ? (
                app.platforms!.map((p) => (
                  <PlatformIcon key={p} platform={p} size={11} />
                ))
              ) : showOther ? (
                <>
                  <PlatformIcon platform="other" size={11} />
                  <span>{otherLabel}</span>
                </>
              ) : null}
            </span>
          )}
          {app.forge && app.forge !== 'github' && (
            <span
              className="app-tag"
              style={{
                background: 'var(--brand-subtle)',
                color: 'var(--brand-primary)',
                border: '1px solid var(--border-nav-active)',
                fontWeight: 600,
                display: 'inline-flex',
                alignItems: 'center',
                gap: '4px',
              }}
              title={`${t('app.code_source')}: ${app.forge_host || app.forge}`}
            >
              <ForgeIcon forge={app.forge} size={12} />
              <span>{app.forge_host || app.forge}</span>
            </span>
          )}
        </div>

        {showMoveIn && (
          <button
            type="button"
            data-testid={`move-in-${app.id}`}
            className="btn-fluent btn-secondary btn-compact"
            disabled={isMovingIn}
            onClick={(e) => {
              e.stopPropagation();
              onMoveInApp?.(app);
            }}
            onKeyDown={(e) => e.stopPropagation()}
            title={t('custom.move_in_hint')}
            aria-label={moveInLabel}
          >
            <Inbox size={13} strokeWidth={1.5} aria-hidden="true" />
            <span>{moveInLabel}</span>
          </button>
        )}
        {showLoadRow && (
          <button
            type="button"
            data-testid={`load-detail-${app.id}`}
            className="btn-fluent btn-secondary btn-compact"
            onClick={(e) => {
              e.stopPropagation();
              onLoadDetail?.(app.id);
            }}
            onKeyDown={(e) => e.stopPropagation()}
            title={loadDetailLabel}
            aria-label={loadDetailLabel}
          >
            <Download size={13} strokeWidth={1.5} aria-hidden="true" />
            <span>{loadDetailLabel}</span>
          </button>
        )}
        <InstallActionButton
          app={app}
          status={{ isInstalled, isManaged, isInstalling }}
          onOpenDetail={onOpenDetail}
          onQuickInstall={onQuickInstall}
        />
        {onDismiss && <FeedbackMenu app={app} categoryLabel={displayCategory} onDismiss={onDismiss} />}
      </div>
    </div>
  );
}, areAppCardPropsEqual);
