import { hasTauriBridge } from '../../services/tauriRuntime';
import { isResolvedLocalAssetUrl, isVersionedAssetUrl } from '../../services/localAssetUrl';
import { lazyNamed } from '../../lib/lazyNamed';
import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  User,
  Bug,
  Clock,
  AlertTriangle,
  Share2,
  X,
  Globe,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AppDetailViewModel, OAuthUser, ReleaseAsset } from '../../types';
import { tauriApi, type AppIconCycleResult } from '../../services/api';
import { normalizeId } from '../../services/normalizeId';
import { formatStars } from '../../services/trends';
import { CatalogCommands } from '../plugins/Selection';
import { AppIconFrame } from '../AppIconFrame';
import { admitIconCycleResult, pickCyclePersistIconUrl } from '../../services/iconStore';
import { notifyToast } from '../../useToasts';
import { VerifiedBadge, resolveVerifiedBadgeVariant } from '../VerifiedBadge';
import { resolveMoveInState } from '../moveInState';
import {
  buildAppRepoUrl,
  formatBytes,
  formatHomepageDisplay,
  isCatalogedFailClosed,
  resolveExternalHomepageUrl,
} from '../../utils/appHelper';
import { PlatformIcon, ForgeIcon, WatchEyeIcon } from '../icons/PlatformIcons';
import { formatPlatformLabels } from '../../lib/platformFilter';
import { useDetailStarVerify } from './useDetailStarVerify';
import { IconLevelBadge, ICON_LEVEL_NAME_KEYS } from './IconLevelBadge';
import { zlogWarn } from '../../lib/z-log';
import { BookmarkGlyph, StarGlyph } from '../icons/AccentGlyphs';

const ShareBadgeModal = lazyNamed(() => import('../ShareBadgeModal'), 'ShareBadgeModal');

const isTauri = hasTauriBridge();

/** 外链经系统浏览器打开：阻止默认跳转与事件冒泡，避免触发外层卡片/弹层点击。 */
export function handleOpenExternal(e: React.MouseEvent, url: string): void {
  e.preventDefault();
  e.stopPropagation();
  // 失败不冒泡为 unhandledrejection，仅记录单行告警
  void tauriApi.openUrl(url).catch((err: unknown) => {
    zlogWarn(`open external url failed: ${err instanceof Error ? err.message : String(err)}`);
  });
}

interface HeaderProps {
  app: AppDetailViewModel;
  displayName: string;
  displayDesc: string;
  displayCategory: string;
  primaryAsset?: ReleaseAsset;
  platformLoading: boolean;
  oauthUser?: OAuthUser | null;
  targetAlternatives?: readonly string[];
  isFavorite?: boolean;
  isWatched?: boolean;
  onClose: () => void;
  onRefresh?: (id: string) => void;
  onToggleFavorite?: (id: string) => void;
  onToggleWatch?: (id: string) => void;
  onOpenDeveloperProfile?: (developer: string) => void;
  /** 收录草稿已存在（含 owner/repo 别名与乐观移入），与富卡同口径。 */
  isCustomExisting?: boolean;
  /** 移入进行中（防重复提交）。 */
  isMovingIn?: boolean;
  /** 移入收录回调：缺席时不渲染移入收录按钮。 */
  onMoveIn?: () => void;
}

/** 旋转中的刷新箭头（标星与移入收录进行中共用）。 */
const SpinningArrowIcon: React.FC = () => (
  <svg className="icon-spin" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5">
    <path d="M21.5 2v6h-6M21.34 15.57a10 10 0 1 1-.57-8.38l5.67-5.67" />
  </svg>
);

/** 收件箱图标：已移入时主体半透明填充，与关注眼睛的按下态同形。 */
const MoveInIcon: React.FC<{ movedIn: boolean }> = ({ movedIn }) => (
  <svg
    width="14"
    height="14"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    strokeWidth="1.5"
    strokeLinecap="round"
    strokeLinejoin="round"
    aria-hidden="true"
  >
    <path
      d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"
      fill={movedIn ? 'color-mix(in srgb, currentColor 16%, transparent)' : 'none'}
    />
    <polyline points="22 12 16 12 14 15 10 15 8 12 2 12" />
  </svg>
);

export const Header: React.FC<HeaderProps> = ({
  app,
  displayName,
  displayDesc,
  displayCategory,
  primaryAsset,
  platformLoading,
  oauthUser = null,
  targetAlternatives,
  isFavorite = false,
  isWatched = false,
  onClose,
  onRefresh,
  onToggleFavorite,
  onToggleWatch,
  onOpenDeveloperProfile,
  isCustomExisting = false,
  isMovingIn = false,
  onMoveIn,
}) => {
  const { t } = useTranslation();
  // 加载中且收录位未落定时先不渲染，避免精选应用首帧闪出可移入态。
  const moveInPending = Boolean(app.isLoading) && typeof app.is_cataloged !== 'boolean';
  const moveInState =
    onMoveIn && !moveInPending ? resolveMoveInState(app, isCustomExisting) : 'official';
  const isMovedIn = moveInState === 'moved_in';

  const [iconCycle, setIconCycle] = useState<AppIconCycleResult | null>(null);
  const [isCyclingIcon, setIsCyclingIcon] = useState(false);
  const [shareBadgeOpen, setShareBadgeOpen] = useState(false);
  // 初次展示同步去重：同一 id+url 只 dispatch 一次，避免重复事件刷榜
  const iconSyncDispatchedRef = useRef<Set<string>>(new Set());
  const currentAppIdRef = useRef(normalizeId(app.id));
  currentAppIdRef.current = normalizeId(app.id);
  const isMountedRef = useRef(true);
  const refreshSuccessTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const clearRefreshTimers = () => {
    if (refreshSuccessTimerRef.current !== null) {
      clearTimeout(refreshSuccessTimerRef.current);
      refreshSuccessTimerRef.current = null;
    }
  };

  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
      clearRefreshTimers();
    };
  }, []);

  // 传递给 admitIconCycleResult 的空 patch 回调：
  // Header 不直持列表 setters，列表由订阅侧经 subscribeIconWrites → patchAppIconList 扇出落定。
  const iconPatch = (_tid: string, _icon: string): void => {};

  const [isRefreshing, setIsRefreshing] = useState(false);
  const [refreshSuccessNotice, setRefreshSuccessNotice] = useState(false);
  const [refreshErrorNotice, setRefreshErrorNotice] = useState<string | null>(null);

  useEffect(() => {
    let isMounted = true;
    const reqAppId = normalizeId(app.id);
    const rawAppId = app.id;
    clearRefreshTimers();
    setIconCycle(null);
    setIsCyclingIcon(false);
    setShareBadgeOpen(false);
    setIsRefreshing(false);
    setRefreshSuccessNotice(false);
    setRefreshErrorNotice(null);
    if (!isTauri || !rawAppId) {
      return () => {
        isMounted = false;
      };
    }

    tauriApi
      .restoreOrFetchIconCycle(rawAppId)
      .then((data) => {
        if (!isMounted || !isMountedRef.current || currentAppIdRef.current !== reqAppId || !data) return;
        setIconCycle(data);
        // data: 仅供弹窗即时展示；可持久化 URL 与 L5 徽标经 iconStore 准入写透（同 id+url 只准入一次）
        const persistUrl = pickCyclePersistIconUrl(data);
        const curIcon = typeof app.icon === 'string' ? app.icon.trim() : '';
        if (persistUrl !== '' && persistUrl === curIcon && !isVersionedAssetUrl(data.url)) return;
        const dedupKey = `${reqAppId}::${isVersionedAssetUrl(data.url) ? data.url : persistUrl}`;
        if (iconSyncDispatchedRef.current.has(dedupKey)) return;
        iconSyncDispatchedRef.current.add(dedupKey);
        admitIconCycleResult(rawAppId, data, { patch: iconPatch });
      })
      .catch(() => {
        // 降级不崩；收录位按显式 is_cataloged 判定。
      });

    return () => {
      isMounted = false;
    };
  }, [app.id]);

  // 收录判定见 isCatalogedFailClosed（utils/appHelper）：iconCycle 落定值优先，其次详情显式标记。
  const isCataloged = iconCycle?.is_cataloged ?? isCatalogedFailClosed(app.is_cataloged);

  const totalLevels = iconCycle?.total_levels ?? 5;
  const currentLevel = iconCycle?.level ?? 1;
  const nextLevel = currentLevel >= totalLevels ? 1 : currentLevel + 1;
  const nextLevelKey = ICON_LEVEL_NAME_KEYS[nextLevel];
  const nextLevelName = nextLevelKey ? t(nextLevelKey) : `L${nextLevel}`;
  const nextLevelTitle = t('detail.icon_next_level_title', {
    level: nextLevel,
    name: nextLevelName,
    total: totalLevels,
  });

  const effectiveIconOverride = useMemo(() => {
    if (!iconCycle) return undefined;
    // 收录应用锁定官方图标：只要 app.icon 有实图，仅放行 data: 即时展示或同源 URL，
    // 其余情况回落 undefined 让 AppIcon 直显官方图。
    if (isCataloged && typeof app.icon === 'string' && app.icon.trim() !== '') {
      const rawUrl = typeof iconCycle.url === 'string' ? iconCycle.url.trim() : '';
      if (isResolvedLocalAssetUrl(rawUrl) || rawUrl === app.icon.trim()) return rawUrl;
      return undefined;
    }
    if (iconCycle.level === 5 || iconCycle.is_fallback) {
      return iconCycle.url || '';
    }
    // 收录首开冷返回 {url:"", remote_url:L1实图, level:1}：空 url 不覆盖，
    // 让 AppIcon 回落 app.icon/缓冲真图，避免首帧首字母徽章。
    const rawUrl = typeof iconCycle.url === 'string' ? iconCycle.url.trim() : '';
    return rawUrl !== '' ? iconCycle.url : undefined;
  }, [iconCycle, isCataloged, app.icon]);

  const handleCycleIcon = async (e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    // 收录恒 L1 禁切：收录应用不给切（与 L1 官方锁定同语义）。
    if (isCyclingIcon || !isTauri || !app.id || isCataloged) return;
    const reqAppId = normalizeId(app.id);
    const rawAppId = app.id;
    setIsCyclingIcon(true);
    try {
      const res = await tauriApi.cycleAppIcon(rawAppId);
      if (!isMountedRef.current || currentAppIdRef.current !== reqAppId) return;
      if (res) {
        // 未收录手动定 Logo：选中即默认。data: 经 iconOverride 即时直显，
        // 可持久化 URL 与 L5 徽标经 iconStore 准入写透列表与镜像。
        setIconCycle(res);
        admitIconCycleResult(rawAppId, res, { patch: iconPatch });
        const total = res.total_levels ?? 5;
        const levelKey = ICON_LEVEL_NAME_KEYS[res.level];
        const name = levelKey ? t(levelKey) : '';
        notifyToast(
          t('toast.icon_cycle_success', { level: res.level, name, total }),
          'success',
        );
      }
    } catch (err) {
      if (!isMountedRef.current || currentAppIdRef.current !== reqAppId) return;
      notifyToast(
        t('toast.icon_cycle_failed', {
          error: err instanceof Error ? err.message : String(err),
        }),
        'error',
      );
    } finally {
      if (isMountedRef.current && currentAppIdRef.current === reqAppId) {
        setIsCyclingIcon(false);
      }
    }
  };

  // GitHub 标星（见 useDetailStarVerify）；已认证蓝标由 catalog 驱动展示（is_verified + VerifiedBadge）
  const {
    stars: repositoryStars,
    isStarred,
    isStarring,
    starDisabled,
    handleToggleStar,
  } = useDetailStarVerify({
    appId: app.id,
    owner: app.owner,
    repo: app.repo,
    oauthLogin: oauthUser?.is_expired ? null : oauthUser?.login,
    isRefreshing: isRefreshing || app.isRefreshing,
    isLoading: app.isLoading,
  });

  const effectiveRefreshing = Boolean(isRefreshing || app.isRefreshing);

  const handleTriggerRefresh = async () => {
    if (!onRefresh || effectiveRefreshing) return;
    const reqAppId = normalizeId(app.id);
    const rawAppId = app.id;
    clearRefreshTimers();
    setIsRefreshing(true);
    setRefreshSuccessNotice(false);
    setRefreshErrorNotice(null);

    try {
      await onRefresh(rawAppId);
      if (!isMountedRef.current || currentAppIdRef.current !== reqAppId) return;
      setRefreshSuccessNotice(true);
      refreshSuccessTimerRef.current = setTimeout(() => {
        refreshSuccessTimerRef.current = null;
        if (isMountedRef.current && currentAppIdRef.current === reqAppId) {
          setRefreshSuccessNotice(false);
        }
      }, 2800);
    } catch (err) {
      if (!isMountedRef.current || currentAppIdRef.current !== reqAppId) return;
      setRefreshErrorNotice(String(err));
    } finally {
      if (isMountedRef.current && currentAppIdRef.current === reqAppId) {
        setIsRefreshing(false);
      }
    }
  };

  const repoUrl = useMemo(
    () => buildAppRepoUrl({ forge_host: app.forge_host, owner: app.owner, repo: app.repo }),
    [app.forge_host, app.owner, app.repo],
  );
  // 主页与仓库自身地址等价（或非合法 http(s)）时不展示，避免与仓库外链重复
  const homepageUrl = useMemo(
    () => resolveExternalHomepageUrl(app.homepage, repoUrl),
    [app.homepage, repoUrl],
  );
  // 标签栏只展示裁剪后的域名，完整网址留在悬停提示
  const homepageDisplay = useMemo(() => formatHomepageDisplay(homepageUrl), [homepageUrl]);

  // 问题反馈 → 预填标题与正文直达仓库 Issues 新建页（复用 openUrl 外链通道）
  const handleOpenIssueFeedback = (e: React.MouseEvent) => {
    const title = encodeURIComponent(
      t('detail.issue_feedback_title', { name: displayName, version: app.latest_version }),
    );
    const body = encodeURIComponent(
      t('detail.issue_feedback_body', {
        version: app.latest_version,
        platform: navigator.platform,
      }),
    );
    handleOpenExternal(e, `${repoUrl}/issues/new?title=${title}&body=${body}`);
  };

  const effectiveAlternatives = useMemo(() => {
    const raw = app.alternatives && app.alternatives.length > 0 ? app.alternatives : (targetAlternatives ?? []);
    return raw.map((item) => item.trim()).filter(Boolean);
  }, [app.alternatives, targetAlternatives]);

  return (
    <div className="modal-header modal-header-hero">
      <div className="modal-actions-header">
        {hasTauriBridge() && <CatalogCommands key={app.id} current={app.id} />}
        {onRefresh && (
          <button
            className={`modal-header-btn ${effectiveRefreshing ? 'btn-refreshing' : ''}`}
            onClick={handleTriggerRefresh}
            disabled={effectiveRefreshing}
            aria-label={t('detail.refresh_aria')}
            title={effectiveRefreshing ? t('detail.refresh_title_syncing') : t('detail.refresh_title')}
            style={{ color: effectiveRefreshing ? 'var(--brand-primary)' : 'var(--text-secondary)' }}
          >
            <svg
              className={effectiveRefreshing ? 'icon-spin' : ''}
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.5"
              strokeLinecap="round"
              strokeLinejoin="round"
            >
              <path d="M21.5 2v6h-6M21.34 15.57a10 10 0 1 1-.57-8.38l5.67-5.67" />
            </svg>
          </button>
        )}
        {onToggleWatch && (
          <button
            type="button"
            className="modal-header-btn"
            onClick={() => onToggleWatch(app.id)}
            aria-label={isWatched ? t('detail.watch_aria_active') : t('detail.watch_aria_inactive')}
            style={{ color: isWatched ? 'var(--brand-primary)' : 'var(--text-secondary)' }}
            title={isWatched ? t('detail.watch_title_active') : t('detail.watch_title_inactive')}
          >
            <WatchEyeIcon isWatched={isWatched} />
          </button>
        )}
        {onToggleFavorite && (
          <button
            type="button"
            className="modal-header-btn"
            onClick={() => onToggleFavorite(app.id)}
            aria-label={isFavorite ? t('detail.fav_aria_active') : t('detail.fav_aria_inactive')}
            style={{ color: isFavorite ? 'var(--accent-star)' : 'var(--text-secondary)' }}
            title={isFavorite ? t('app.fav_active') : t('detail.fav_title_inactive')}
          >
            <BookmarkGlyph size={14} active={isFavorite} />
          </button>
        )}
        <button
          type="button"
          className="modal-header-btn"
          onClick={handleToggleStar}
          disabled={starDisabled}
          aria-label={isStarred ? t('detail.star_aria_active') : t('detail.star_aria_inactive')}
          style={{
            color: isStarred ? 'var(--accent-star)' : 'var(--text-secondary)',
            opacity: 1,
          }}
          title={
            isStarred
              ? t('detail.star_title_active')
              : oauthUser
              ? oauthUser.has_list_scope
                ? t('detail.star_title_default')
                : t('detail.star_title_no_user_scope')
              : t('detail.star_title_need_auth')
          }
        >
          {isStarring ? (
            <SpinningArrowIcon />
          ) : (
            <StarGlyph size={14} active={isStarred} />
          )}
        </button>
        {moveInState !== 'official' && (
          <button
            type="button"
            className="modal-header-btn"
            data-testid="detail-move-in-btn"
            // 已移入为按下态而非禁用态：不走 disabled 的半透明样式，点击由此处拦截。
            onClick={() => {
              if (!isMovedIn) onMoveIn?.();
            }}
            disabled={isMovingIn}
            aria-pressed={isMovedIn}
            aria-disabled={isMovedIn || undefined}
            aria-label={isMovedIn ? t('custom.moved_in_state') : isMovingIn ? t('custom.moving_in') : t('custom.move_in')}
            title={isMovedIn ? t('custom.moved_in_state_title') : t('custom.move_in_hint')}
            style={{
              color: isMovedIn ? 'var(--brand-primary)' : 'var(--text-secondary)',
              cursor: isMovedIn ? 'default' : undefined,
            }}
          >
            {isMovingIn ? <SpinningArrowIcon /> : <MoveInIcon movedIn={isMovedIn} />}
          </button>
        )}
        <button
          type="button"
          className="modal-header-btn"
          data-testid="detail-share-badge-btn"
          onClick={() => setShareBadgeOpen(true)}
          aria-label={t('share_badge.entry_button')}
          title={t('share_badge.entry_button')}
          style={{ color: 'var(--text-secondary)' }}
        >
          <Share2 size={14} strokeWidth={1.5} aria-hidden="true" />
        </button>
        <button
          type="button"
          className="modal-header-btn modal-close-btn"
          onClick={onClose}
          aria-label={t('detail.close_aria')}
        >
          <X size={14} strokeWidth={1.5} />
        </button>
      </div>

      {shareBadgeOpen && (
        <React.Suspense fallback={null}>
          <ShareBadgeModal
            id={app.id}
            name={displayName}
            kind="catalog"
            layer="confirm"
            onClose={() => setShareBadgeOpen(false)}
          />
        </React.Suspense>
      )}

      <AppIconFrame
        size="lg"
        key={`${app.id}-${iconCycle?.level ?? 1}`}
        icon={app.icon}
        iconOverride={effectiveIconOverride}
        name={displayName}
        appId={app.id}
      />

      <div className="modal-header-info">
        <div className="modal-hero-title">
          <span>{displayName}</span>
          {(() => {
            const variant = resolveVerifiedBadgeVariant(
              app as { is_verified?: unknown; source?: unknown; status?: unknown },
            );
            if (variant === 'verified') return <VerifiedBadge size="md" variant="verified" />;
            if (variant === 'local') return <VerifiedBadge size="md" variant="local" />;
            return null;
          })()}
        </div>
        <div className="modal-app-repo">
          {onOpenDeveloperProfile ? (
            <button
              type="button"
              onClick={() => onOpenDeveloperProfile(app.owner)}
              className="btn-fluent btn-secondary btn-sm modal-owner-btn"
              style={{ borderRadius: 'var(--radius-xs)' }}
              title={t('detail.owner_profile_title', { owner: app.owner })}
            >
              <User size={12} strokeWidth={1.5} />
              <span>{app.owner}</span>
            </button>
          ) : (
            <span>{app.owner}</span>
          )}
          <span className="modal-meta-sep" aria-hidden="true">/</span>
          <a
            href={repoUrl}
            draggable={false}
            onClick={(e) => handleOpenExternal(e, repoUrl)}
            target="_blank"
            rel="noopener noreferrer"
            className="modal-meta-link"
            title={t('detail.repo_open_title')}
          >
            <span>{app.repo}</span>
            <span className="modal-link-arrow" aria-hidden="true"> ↗</span>
          </a>
          <span className="modal-meta-sep" aria-hidden="true">·</span>
          {app.release && app.release.repo.toLowerCase() !== app.id.toLowerCase() && (
            <span>{t('detail.install.release_repo')} · {app.release.repo}</span>
          )}
          {app.release?.page ? (
            <a className="modal-meta-link" href={app.release.page} target="_blank" rel="noopener noreferrer"
              onClick={(e) => handleOpenExternal(e, app.release!.page!)}>
              {t('detail.latest_release', { version: app.latest_version })} ↗
            </a>
          ) : app.latest_version && <span>{t('detail.latest_release', { version: app.latest_version })}</span>}
          {app.release?.status === 'unavailable' && onRefresh && (
            <button type="button" className="modal-meta-link" disabled={effectiveRefreshing}
              onClick={() => onRefresh(app.id)}>{t('detail.install.retry_release')}</button>
          )}
          {/* owner/repo 缺失时 repoUrl 为空，反馈地址会退化为相对路径，故不渲染 */}
          {repoUrl && (
            <>
              <span className="modal-meta-sep" aria-hidden="true">·</span>
              <a
                href={`${repoUrl}/issues/new`}
                draggable={false}
                onClick={handleOpenIssueFeedback}
                target="_blank"
                rel="noopener noreferrer"
                className="modal-meta-link"
                title={t('detail.issue_link_title')}
              >
                <Bug size={12} strokeWidth={1.5} aria-hidden="true" />
                <span>{t('detail.issue_link')}</span>
              </a>
            </>
          )}
          <IconLevelBadge
            isCataloged={isCataloged}
            isCyclingIcon={isCyclingIcon}
            nextLevelTitle={nextLevelTitle}
            onCycleIcon={handleCycleIcon}
            isCycleReady={true}
          />
        </div>
        {displayDesc && (
          <p
            className="modal-app-desc"
            style={{
              fontSize: 'var(--font-base)',
              color: 'var(--text-secondary)',
              margin: '4px 0 8px 0',
              lineHeight: '1.5',
            }}
          >
            {displayDesc}
          </p>
        )}
        <div className="modal-tags">
          <span className="modal-tag modal-tag-star">
            <StarGlyph size={11} />
            <span>{formatStars(repositoryStars ?? app.stars ?? 0)}</span>
          </span>
          <span className="modal-tag">{app.license}</span>
          <span className="modal-tag">{displayCategory}</span>
          {(() => {
            const hasModalPlatforms = !!app.platforms && app.platforms.length > 0;
            // loading-empty 骨架占位，已确认-empty 才 Other。
            const isModalLoading = Boolean(platformLoading);
            const showModalLoadingPlaceholder = !hasModalPlatforms && isModalLoading;
            // 与卡片平台角标同形：只显示平台图标（平台名在 title），三态共用同一外框，加载完成时宽度不跳。
            const platformTagBox: React.CSSProperties = { display: 'inline-flex', alignItems: 'center', gap: '4px', minWidth: '52px', justifyContent: 'center' };
            if (hasModalPlatforms) {
              const platformsLabel = `${t('app.supported_devices')}: ${formatPlatformLabels(app.platforms!)}`;
              return (
                <span
                  className="modal-tag"
                  style={platformTagBox}
                  title={platformsLabel}
                  role="img"
                  aria-label={platformsLabel}
                >
                  {app.platforms!.map((p) => (
                    <PlatformIcon key={p} platform={p} size={12} />
                  ))}
                </span>
              );
            }
            if (showModalLoadingPlaceholder) {
              return (
                <span
                  className="modal-tag"
                  style={{ ...platformTagBox, opacity: 0.55 }}
                  title={t('app.supported_devices')}
                  aria-label={t('app.supported_devices')}
                >
                  <span
                    aria-hidden="true"
                    style={{ width: '34px', height: '10px', borderRadius: '3px', background: 'var(--border-subtle)', display: 'inline-block' }}
                  />
                </span>
              );
            }
            return (
              <span
                className="modal-tag"
                style={platformTagBox}
                title={`${t('app.supported_devices')}: ${t('nav.platforms_other')}`}
              >
                <PlatformIcon platform="other" size={12} />
                <span>{t('nav.platforms_other')}</span>
              </span>
            );
          })()}
          {app.forge && app.forge !== 'github' && (
            <span
              className="modal-tag"
              style={{
                background: 'var(--brand-subtle)',
                color: 'var(--brand-primary)',
                border: '1px solid var(--border-nav-active)',
                fontWeight: 510,
                display: 'inline-flex',
                alignItems: 'center',
                gap: '4px',
              }}
            >
              <ForgeIcon forge={app.forge} size={12} />
              <span>{app.forge === 'codeberg' ? t('detail.forge_codeberg') : app.forge === 'gitea' ? t('detail.forge_gitea') : `${app.forge_host || app.forge}`}</span>
            </span>
          )}
          {primaryAsset && (
            <span className="modal-tag">{t('detail.size_label', { size: formatBytes(primaryAsset.size_bytes) })}</span>
          )}
          {effectiveAlternatives.length > 0 && (
            <span
              className="modal-tag"
              data-testid="detail-alternatives-tag"
              title={t('detail.alternatives_title', { targets: effectiveAlternatives.join(' · ') })}
            >
              {t('detail.alternatives_badge', { targets: effectiveAlternatives.slice(0, 2).join(' · ') })}
            </span>
          )}
          {homepageUrl && homepageDisplay && (
            <a
              href={homepageUrl}
              draggable={false}
              onClick={(e) => handleOpenExternal(e, homepageUrl)}
              target="_blank"
              rel="noopener noreferrer"
              className="modal-tag modal-homepage-tag"
              data-testid="detail-homepage-link"
              title={t('detail.homepage_open_title', { url: homepageUrl })}
              aria-label={t('detail.homepage_aria', { domain: homepageDisplay })}
            >
              <Globe size={11} strokeWidth={1.5} aria-hidden="true" />
              <span className="modal-homepage-tag-text">{homepageDisplay}</span>
            </a>
          )}
          {app.is_stale && (
            <span
              className="modal-tag"
              style={{
                background: 'var(--status-warning-bg)',
                color: 'var(--status-warning)',
                border: '1px solid color-mix(in srgb, var(--status-warning) 30%, transparent)',
                fontWeight: 510,
                display: 'inline-flex',
                alignItems: 'center',
                gap: '4px',
              }}
              title={t('detail.stale_title')}
            >
              <AlertTriangle size={11} strokeWidth={1.5} />
              <span>{t('detail.stale_badge')}</span>
            </span>
          )}

          {/* 刷新状态与微动效反馈 */}
          {refreshSuccessNotice ? (
            <span
              className="modal-tag modal-tag-success tag-spring-in"
              title={t('detail.sync_success_title')}
            >
              <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round">
                <polyline points="20 6 9 17 4 12" />
              </svg>
              <span>{t('detail.sync_success')}</span>
            </span>
          ) : refreshErrorNotice ? (
            <span
              className="modal-tag modal-tag-error tag-spring-in"
              title={t('detail.sync_error_title', { error: refreshErrorNotice })}
              style={{ display: 'inline-flex', alignItems: 'center', gap: '4px' }}
            >
              <AlertTriangle size={11} strokeWidth={1.5} />
              <span>{t('detail.sync_error')}</span>
            </span>
          ) : effectiveRefreshing ? (
            <span className="modal-tag modal-tag-refreshing tag-spring-in">
              <span className="spinner-icon" style={{ width: '10px', height: '10px', borderWidth: '1.5px' }} />
              <span>{t('detail.syncing')}</span>
            </span>
          ) : (
            app.cached_at && !app.is_stale && (
              <span
                className="modal-tag"
                style={{ fontSize: 'var(--font-xs)', opacity: 0.8, display: 'inline-flex', alignItems: 'center', gap: '4px' }}
                title={t('detail.cached_at_title', { time: new Date(app.cached_at * 1000).toLocaleString() })}
              >
                <Clock size={11} strokeWidth={1.5} />
                <span>{t('detail.cached_suffix', { time: new Date(app.cached_at * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) })}</span>
              </span>
            )
          )}
        </div>
      </div>
    </div>
  );
};
