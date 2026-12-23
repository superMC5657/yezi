import React, { memo } from 'react';
import { useTranslation } from 'react-i18next';
import '../i18n';
import { Inbox } from 'lucide-react';
import { AppSummary } from '../types';
import { AppIconFrame } from './AppIconFrame';
import { InstallActionButton } from './InstallActionButton';
import { StarTag } from './StarTag';
import { cardActivationKeyDown, cardDescription } from './cardDisplay';
import { VerifiedBadge, resolveVerifiedBadgeVariant } from './VerifiedBadge';
import { PlatformIcon, ForgeIcon, WatchEyeIcon } from './icons/PlatformIcons';
import { PLATFORM_META, type PlatformId } from '../lib/platformFilter';
import { arePlatformsEqual, getCategoryLabel } from '../utils/appHelper';
import { resolveMoveInState } from './moveInState';
import { BookmarkGlyph } from './icons/AccentGlyphs';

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
  /** 已格式化的发版时间文案，如“3 天前更新”；空值不渲染。 */
  releasedText?: string;
  className?: string;
  /** 首屏卡片传入 true（图标 eager），其余默认 lazy，避免全网格抢加载。 */
  eager?: boolean;
  /** 需要仅显示内联图标的行不用共享图标读取、订阅和落盘路径。 */
  iconOverride?: string;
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
  /** 商业软件平替命中词（搜索结果页按需传入）：以 `.status-tag` 展示「可替代 X」。 */
  alternativeHint?: string;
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
    prev.iconOverride === next.iconOverride &&
    (prev.isMovingIn ?? false) === (next.isMovingIn ?? false) &&
    (prev.isCustomExisting ?? false) === (next.isCustomExisting ?? false) &&
    prev.alternativeHint === next.alternativeHint &&
    prev.releasedText === next.releasedText &&
    prev.onOpenDetail === next.onOpenDetail &&
    prev.onQuickInstall === next.onQuickInstall &&
    prev.onToggleFavorite === next.onToggleFavorite &&
    prev.onToggleWatch === next.onToggleWatch &&
    prev.onMoveInApp === next.onMoveInApp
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
  releasedText,
  className,
  eager = false,
  iconOverride,
  onOpenDetail,
  onQuickInstall,
  onToggleFavorite,
  onToggleWatch,
  onMoveInApp,
  isMovingIn = false,
  isCustomExisting = false,
  alternativeHint,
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
  // 已认证徽标优先，本地收录徽标次之，其余无标。
  const badgeVariant = resolveVerifiedBadgeVariant(app);
  // 仅按 source=custom 判定自维护角标，不随 category external 触发。
  const isCustomRow = (app as { source?: unknown }).source === 'custom';
  const customBadgeLabel = t('app.custom_badge');
  // 移入收录入口仅对未收录行渲染（精选收录与已移入的行一律不渲染，避免误点）。
  const showMoveIn =
    Boolean(onMoveInApp) && resolveMoveInState(app, isCustomExisting) === 'available';
  const moveInLabel = isMovingIn
    ? t('custom.moving_in')
    : t('custom.move_in');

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
          appId={iconOverride === undefined ? app.id : undefined}
          iconOverride={iconOverride}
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
            <BookmarkGlyph size={14} active={isFavorite} />
          </button>
        ) : (
          <span className="btn-fav-card btn-fav-placeholder" aria-hidden="true" />
        )}
      </div>

      <p className="app-desc" title={displayDesc}>{displayDesc}</p>

      <div className="app-card-footer">
        <div className="app-tags">
          <StarTag stars={app.stars} />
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
          {releasedText && <span className="app-tag">{releasedText}</span>}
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
        <InstallActionButton
          app={app}
          status={{ isInstalled, isManaged, isInstalling }}
          actions={{ onOpenDetail, onQuickInstall }}
        />
      </div>
    </div>
  );
}, areAppCardPropsEqual);
