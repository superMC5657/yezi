import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  User,
  Bug,
  Clock,
  AlertTriangle,
  Share2,
  X,
  Globe,
  Inbox,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AppDetailViewModel, OAuthUser, ReleaseAsset } from '../../types';
import { tauriApi, type AppIconCycleResult } from '../../services/api';
import { normalizeId } from '../../services/normalizeId';
import { AppIconFrame } from '../AppIconFrame';
import { ShareBadgeModal } from '../ShareBadgeModal';
import { admitIconCycleResult, pickCyclePersistIconUrl } from '../../services/iconStore';
import { notifyToast } from '../../useToasts';
import { VerifiedBadge, resolveVerifiedBadgeVariant } from '../VerifiedBadge';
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

const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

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
  /** 收录草稿已存在（含 owner/repo 别名与乐观移入），与富卡「移入收录」抑制集同口径。 */
  isDraftExisting?: boolean;
  /** 移入进行中（防重复提交）。 */
  isMovingIn?: boolean;
  /** 移入收录回调：缺席时不渲染收录按钮。 */
  onMoveIn?: () => void;
}

/**
 * 详情顶栏收录按钮状态：官方收录（蓝标或远端目录行）不渲染；
 * 本地收录、草稿行或草稿已存在为已收录（按下态）；其余为可移入。
 */
export function resolveDetailCollectState(
  app: { is_cataloged?: unknown; is_verified?: unknown; source?: unknown; status?: unknown },
  isDraftExisting: boolean,
): 'hidden' | 'collected' | 'available' {
  const variant = resolveVerifiedBadgeVariant(app);
  if (variant === 'verified') return 'hidden';
  if (isDraftExisting || variant === 'local' || app.source === 'custom') return 'collected';
  return isCatalogedFailClosed(app.is_cataloged) ? 'hidden' : 'available';
}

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
  isDraftExisting = false,
  isMovingIn = false,
  onMoveIn,
}) => {
  const { t } = useTranslation();
  // 加载中且收录位未落定时先不渲染，避免官方收录应用首帧闪出可移入态。
  const collectPending = Boolean(app.isLoading) && typeof app.is_cataloged !== 'boolean';
  const collectState =
    onMoveIn && !collectPending ? resolveDetailCollectState(app, isDraftExisting) : 'hidden';
  const isCollected = collectState === 'collected';

  // 图标轮换态（T3 刷新图标）
  const [iconCycle, setIconCycle] = useState<AppIconCycleResult | null>(null);
  const [isCyclingIcon, setIsCyclingIcon] = useState(false);
  const [shareBadgeOpen, setShareBadgeOpen] = useState(false);
  // 初次展示同步去重：同一 id+url 只 dispatch 一次，避免重复事件刷榜
  const iconSyncDispatchedRef = useRef<Set<string>>(new Set());
  const currentAppIdRef = useRef(normalizeId(app.id));
  currentAppIdRef.current = normalizeId(app.id);
  const isMountedRef = useRef(true);
  const refreshSuccessTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const refreshErrorTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const clearRefreshTimers = () => {
    if (refreshSuccessTimerRef.current !== null) {
      clearTimeout(refreshSuccessTimerRef.current);
      refreshSuccessTimerRef.current = null;
    }
    if (refreshErrorTimerRef.current !== null) {
      clearTimeout(refreshErrorTimerRef.current);
      refreshErrorTimerRef.current = null;
    }
  };

  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
      clearRefreshTimers();
    };
  }, []);

  // 图标写透 patch（与 useDetailCacheSync 的 iconPatch 同效）：
  // Header 不直持四列表 setters，显式 patch 声明与 App 侧 `subscribeIconWrites` 扇出幂等，
  // 实际四列表落定经扇出完成；此处传 patch 保证 `admitIconCycleResult→patch→扇出` 同 tick 可观测（L2/L3/L4/L5 即默认）。
  const iconPatch = (_tid: string, _icon: string): void => {
    // 无直写：四列表经 App 扇出 `patchAppIconList` 落定（与详情同步侧 iconPatch 同体同效，幂等）。
  };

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
        if (persistUrl !== '' && persistUrl === curIcon) return;
        const dedupKey = `${reqAppId}::${persistUrl}`;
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
      if (rawUrl.startsWith('data:') || rawUrl === app.icon.trim()) return rawUrl;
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
    isStarred,
    isStarring,
    handleToggleStar,
  } = useDetailStarVerify({
    appId: app.id,
    owner: app.owner,
    repo: app.repo,
    appName: app.name,
    oauthLogin: oauthUser?.login,
    onRefresh,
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
      refreshErrorTimerRef.current = setTimeout(() => {
        refreshErrorTimerRef.current = null;
        if (isMountedRef.current && currentAppIdRef.current === reqAppId) {
          setRefreshErrorNotice(null);
        }
      }, 3500);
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
    <div className="modal-header">
      <div className="modal-actions-header" style={{ position: 'absolute', top: '16px', right: '16px', display: 'flex', gap: '8px', zIndex: 10 }}>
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
        {onToggleFavorite && (
          <button
            type="button"
            className="modal-header-btn"
            onClick={() => onToggleFavorite(app.id)}
            aria-label={isFavorite ? t('detail.fav_aria_active') : t('detail.fav_aria_inactive')}
            style={{ color: isFavorite ? '#eab308' : 'var(--text-secondary)' }}
            title={isFavorite ? t('app.fav_active') : t('detail.fav_title_inactive')}
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill={isFavorite ? '#eab308' : 'none'} stroke={isFavorite ? '#eab308' : 'currentColor'} strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
              <path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z" />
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
        <button
          type="button"
          className="modal-header-btn"
          onClick={handleToggleStar}
          disabled={isStarring}
          aria-label={isStarred ? t('detail.star_aria_active') : t('detail.star_aria_inactive')}
          style={{
            color: isStarred ? '#eab308' : 'var(--text-secondary)',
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
            <svg className="icon-spin" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5">
              <path d="M21.5 2v6h-6M21.34 15.57a10 10 0 1 1-.57-8.38l5.67-5.67" />
            </svg>
          ) : (
            <svg width="14" height="14" viewBox="0 0 24 24" fill={isStarred ? '#eab308' : 'none'} stroke={isStarred ? '#eab308' : 'currentColor'} strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
              <polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2" />
            </svg>
          )}
        </button>
        {collectState !== 'hidden' && (
          <button
            type="button"
            className="modal-header-btn"
            data-testid="detail-collect-btn"
            onClick={() => {
              if (!isCollected && !isMovingIn) onMoveIn?.();
            }}
            aria-pressed={isCollected}
            aria-disabled={isCollected || isMovingIn}
            aria-label={isCollected ? t('custom.collected') : isMovingIn ? t('custom.moving_in') : t('custom.move_in')}
            title={isCollected ? t('custom.collected_title') : t('custom.move_in_hint')}
            style={{
              color: isCollected ? 'var(--brand-primary)' : 'var(--text-secondary)',
              background: isCollected ? 'var(--brand-subtle)' : undefined,
              borderColor: isCollected ? 'var(--border-nav-active)' : undefined,
              cursor: isCollected || isMovingIn ? 'default' : undefined,
            }}
          >
            {isMovingIn ? (
              <svg className="icon-spin" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5">
                <path d="M21.5 2v6h-6M21.34 15.57a10 10 0 1 1-.57-8.38l5.67-5.67" />
              </svg>
            ) : (
              <Inbox size={14} strokeWidth={isCollected ? 2 : 1.5} aria-hidden="true" />
            )}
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
        <ShareBadgeModal
          id={app.id}
          name={displayName}
          kind="catalog"
          layer="confirm"
          onClose={() => setShareBadgeOpen(false)}
        />
      )}

      <AppIconFrame
        size="lg"
        key={`${app.id}-${iconCycle?.level ?? 1}`}
        icon={app.icon}
        iconOverride={effectiveIconOverride}
        name={displayName}
        appId={app.id}
        iconBg={app.icon_bg}
      />

      <div className="modal-header-info">
        <div className="modal-app-title">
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
              className="btn-fluent btn-secondary btn-sm"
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
            onClick={(e) => handleOpenExternal(e, repoUrl)}
            target="_blank"
            rel="noopener noreferrer"
            className="modal-meta-link"
            title={t('detail.repo_open_title')}
          >
            {app.repo} ↗
          </a>
          <span className="modal-meta-sep" aria-hidden="true">·</span>
          <span>{t('detail.latest_release', { version: app.latest_version })}</span>
          {/* owner/repo 缺失时 repoUrl 为空，反馈地址会退化为相对路径，故不渲染 */}
          {repoUrl && (
            <>
              <span className="modal-meta-sep" aria-hidden="true">·</span>
              <a
                href={`${repoUrl}/issues/new`}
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
              margin: '4px 0 10px 0',
              lineHeight: '1.5',
            }}
          >
            {displayDesc}
          </p>
        )}
        <div className="modal-tags">
          <span className="modal-tag">★ {((app.stars || 0) / 1000).toFixed(1)}k</span>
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
                background: 'rgba(245, 158, 11, 0.15)',
                color: '#f59e0b',
                border: '1px solid rgba(245, 158, 11, 0.3)',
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
              <AlertTriangle size={11} />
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
                <Clock size={11} />
                <span>{t('detail.cached_suffix', { time: new Date(app.cached_at * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) })}</span>
              </span>
            )
          )}
        </div>
      </div>
    </div>
  );
};
