import React from 'react';
import { CountBadge } from './CountBadge';
import { PanelLeft } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import '../i18n';
import { OAuthUser, VIEW_TYPES, ViewType } from '../types';
import { GitHubIcon, PlatformIcon } from './icons/PlatformIcons';
import { PLATFORM_IDS, PLATFORM_META, type PlatformId } from '../lib/platformFilter';
import { CachedAvatar } from './CachedAvatar';
import { BrandLogo } from './BrandLogo';

interface SidebarProps {
  oauthUser?: OAuthUser | null;
  currentView: ViewType;
  onSelectView: (view: ViewType) => void;
  onPreloadView?: (view: ViewType) => void;
  /** 「我的应用」角标：可用更新数（可操作的数字比已装总数更有用）；缺席/0 时不渲染。 */
  updatesCount?: number;
  /** 收藏应用计数；>0 时以数字徽标渲染，缺席/0 时不渲染。 */
  favoritesCount?: number;
  onOpenAccount: () => void;
  isCollapsed?: boolean;
  /** 展开 / 折叠侧栏；缺席时头部不渲染切换按钮。 */
  onToggleCollapsed?: () => void;
  /** 多选设备平台过滤器。空集合为有效状态（渲染空筛选提示界面）。 */
  selectedPlatforms?: Set<PlatformId>;
  /** 仅负责触发切换回调——切换运算逻辑统筹于 lib/platformFilter。 */
  onTogglePlatform?: (id: PlatformId) => void;
  /** 一键恢复全选（ sidebar 头部「全部」按钮用；未传入时回退为逐个补选）。 */
  onResetPlatforms?: () => void;
  /** 可选的各平台应用数量统计；由上层作为属性传入，本组件不自行计算。 */
  platformCounts?: Record<PlatformId, number>;
  /** 收录草稿与待提交条目的计数徽标；缺席或为 0 时不渲染。 */
  pendingCount?: number;
}

interface NavGroupConfig {
  id: 'discovery' | 'assets' | 'platforms';
  i18nKey: 'nav.groups.discovery' | 'nav.groups.assets' | 'nav.groups.platforms';
}

interface NavItemConfig {
  id: ViewType;
  label: string;
  /** 侧栏中的位置：所属导航分组，或 `footer`（固定在侧栏底部、账号胶囊之上，不带分组标题）。 */
  slot: 'discovery' | 'assets' | 'footer';
  icon: React.ReactNode;
  badge?: number;
}

/** 渲染次序。 */
const NAV_GROUPS: ReadonlyArray<NavGroupConfig> = [
  { id: 'discovery', i18nKey: 'nav.groups.discovery' },
  { id: 'assets', i18nKey: 'nav.groups.assets' },
  { id: 'platforms', i18nKey: 'nav.groups.platforms' },
];

/** 每个视图的导航元数据（键集即 VIEW_TYPES，缺项由类型检查兜住）。 */
const NAV_ITEM_META = {
  home: {
    slot: 'discovery',
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
        <path d="m3 9 9-7 9 7v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
        <polyline points="9 22 9 12 15 12 15 22" />
      </svg>
    ),
  },
  latest: {
    slot: 'discovery',
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
        <path d="M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 0-.962L8.5 9.936A2 2 0 0 0 9.937 8.5l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5A2 2 0 0 0 15.5 9.937l6.135 1.581a.5.5 0 0 1 0 .964L15.5 14.063a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0z" />
        <path d="M20 3v4" />
        <path d="M22 5h-4" />
        <path d="M4 17v2" />
        <path d="M5 18H3" />
      </svg>
    ),
  },
  categories: {
    slot: 'discovery',
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
        <rect width="7" height="7" x="3" y="3" rx="1.5" />
        <rect width="7" height="7" x="14" y="3" rx="1.5" />
        <rect width="7" height="7" x="14" y="14" rx="1.5" />
        <rect width="7" height="7" x="3" y="14" rx="1.5" />
      </svg>
    ),
  },
  trends: {
    slot: 'discovery',
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
        <path d="M4.5 16.5c-1.5 1.26-2 5-2 5s3.74-.5 5-2c.71-.84.7-2.13-.09-2.91a2.18 2.18 0 0 0-2.91-.09z" />
        <path d="m12 15-3-3a22 22 0 0 1 2-3.95A12.88 12.88 0 0 1 22 2c0 2.72-.78 7.5-6 11a22.35 22.35 0 0 1-4 2z" />
        <path d="M9 12H4s.55-3.03 2-4c1.62-1.08 5 0 5 0" />
        <path d="M12 15v5s3.03-.55 4-2c1.08-1.62 0-5 0-5" />
      </svg>
    ),
  },
  launchpad: {
    slot: 'discovery',
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
        <path d="m3 11 18-5v12L3 14v-3z" />
        <path d="M11.6 16.8a3 3 0 1 1-5.8-1.6" />
      </svg>
    ),
  },
  pending: {
    slot: 'discovery',
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
        <polyline points="22 12 16 12 14 15 10 15 8 12 2 12" />
        <path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z" />
      </svg>
    ),
  },
  installed: {
    slot: 'assets',
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
        <path d="m7.5 4.27 9 5.15" />
        <path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z" />
        <path d="m3.3 7 8.7 5 8.7-5" />
        <path d="M12 22V12" />
      </svg>
    ),
  },
  favorites: {
    slot: 'assets',
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
        <polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2" />
      </svg>
    ),
  },
  settings: {
    slot: 'footer',
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
        <path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z" />
        <circle cx="12" cy="12" r="3" />
      </svg>
    ),
  },
} satisfies Record<ViewType, Omit<NavItemConfig, 'id' | 'label' | 'badge'>>;

export const Sidebar = React.memo(function Sidebar({
  currentView,
  onSelectView,
  onPreloadView,
  updatesCount = 0,
  favoritesCount = 0,
  onOpenAccount,
  isCollapsed = false,
  onToggleCollapsed,
  selectedPlatforms = new Set<PlatformId>(PLATFORM_IDS),
  onTogglePlatform = () => {},
  onResetPlatforms,
  platformCounts,
  pendingCount = 0,
  oauthUser = null,
}: SidebarProps) {
  const { t } = useTranslation();
  const selectedCount = PLATFORM_IDS.filter((id) => selectedPlatforms.has(id)).length;
  const isAllPlatforms = selectedCount === PLATFORM_IDS.length;
  const handleResetPlatforms = () => {
    if (onResetPlatforms) {
      onResetPlatforms();
      return;
    }
    // 兜底：逐个补选未选中的平台（过滤运算仍在 lib/platformFilter 侧）。
    for (const id of PLATFORM_IDS) {
      if (!selectedPlatforms.has(id)) onTogglePlatform(id);
    }
  };
  const badgeOf = (id: ViewType): number | undefined => {
    if (id === 'installed') return updatesCount;
    if (id === 'favorites') return favoritesCount;
    if (id === 'pending') return pendingCount;
    return undefined;
  };
  // 导航项由 VIEW_TYPES 逐项展开：视图清单增删即侧栏同步，无第二份 id 列表。
  const navItems: NavItemConfig[] = VIEW_TYPES.map((id) => ({
    id,
    label: t(`nav.items.${id}`),
    slot: NAV_ITEM_META[id].slot,
    icon: NAV_ITEM_META[id].icon,
    badge: badgeOf(id),
  }));

  const toggleLabel = isCollapsed ? t('titlebar.nav_toggle_expand') : t('titlebar.nav_toggle_collapse');

  const renderNavItem = (item: NavItemConfig) => {
    const isSelected = currentView === item.id;
    return (
      <button
        key={item.id}
        className={`nav-item ${isSelected ? 'active' : ''}`}
        data-view-id={item.id}
        onClick={() => onSelectView(item.id)}
        onPointerEnter={() => onPreloadView?.(item.id)}
        onFocus={() => onPreloadView?.(item.id)}
        title={isCollapsed ? item.label : undefined}
        aria-label={item.label}
      >
        <span className="nav-icon">
          {item.icon}
        </span>
        <span className="nav-label">{item.label}</span>

        {typeof item.badge === 'number' && (
          <CountBadge value={item.badge} active={isSelected} hideZero />
        )}
      </button>
    );
  };

  return (
    <aside
      className={`sidebar ${isCollapsed ? 'collapsed' : ''}`}
      role="navigation"
      aria-label={t('sidebar.main_nav_aria')}
    >
      {/* 头部与右侧工具条等高，空白处可拖动窗口 */}
      <div className="sidebar-header" data-tauri-drag-region>
        <div className="app-brand-badge">
          <BrandLogo size={22} />
          <span>YeZi</span>
        </div>
        {onToggleCollapsed && (
          <button
            type="button"
            className="nav-toggle-btn"
            data-tauri-drag-region="false"
            onClick={onToggleCollapsed}
            title={toggleLabel}
            aria-label={toggleLabel}
            aria-expanded={!isCollapsed}
          >
            <PanelLeft size={16} strokeWidth={1.5} aria-hidden="true" />
          </button>
        )}
      </div>

      {NAV_GROUPS.map((group, groupIndex) => (
        <React.Fragment key={group.id}>
          {groupIndex > 0 && <div className="sidebar-divider" />}

          {group.id === 'platforms' ? (
            <>
              <div className="platform-head" title={t('nav.platforms_counts_hint')}>
                <div className="nav-group-title">{t(group.i18nKey)}</div>
                <span className="platform-summary" aria-hidden="true">
                  {selectedCount}/{PLATFORM_IDS.length}
                </span>
                {!isAllPlatforms && (
                  <button
                    type="button"
                    className="platform-reset"
                    onClick={handleResetPlatforms}
                    title={t('nav.platforms_show_all')}
                  >
                    {t('nav.platforms_show_all')}
                  </button>
                )}
              </div>
              <div className="platform-grid" role="group" aria-label={t(group.i18nKey)}>
                {PLATFORM_IDS.map((platformId) => {
                  const isChecked = selectedPlatforms.has(platformId);
                  const count = platformCounts?.[platformId];
                  // OS 名是专有名词无需翻译；虚拟 other 经 i18n 取“其他 / Other”。
                  const label = platformId === 'other' ? t('nav.platforms_other') : PLATFORM_META[platformId].label;
                  return (
                    <button
                      key={platformId}
                      type="button"
                      role="checkbox"
                      aria-checked={isChecked}
                      aria-label={typeof count === 'number' ? `${label} ${count}` : label}
                      data-platform-id={platformId}
                      className={`platform-chip ${isChecked ? 'active' : ''}`}
                      onClick={() => onTogglePlatform(platformId)}
                      title={isCollapsed ? label : typeof count === 'number' ? `${label} · ${count}` : label}
                    >
                      <span className="platform-chip-icon">
                        <PlatformIcon platform={platformId} />
                      </span>
                      {typeof count === 'number' && (
                        <span className="platform-chip-count">{count}</span>
                      )}
                    </button>
                  );
                })}
              </div>
            </>
          ) : (
            <>
              <div className="nav-group-title">{t(group.i18nKey)}</div>
              {navItems.filter((item) => item.slot === group.id).map(renderNavItem)}
            </>
          )}
        </React.Fragment>
      ))}

      {/* 底部：设置入口 + GitHub 账号快捷入口胶囊 */}
      <div className="sidebar-footer">
        {navItems.filter((item) => item.slot === 'footer').map(renderNavItem)}
        <button
          className="network-pill"
          onClick={onOpenAccount}
          title={
            oauthUser
              ? oauthUser.is_expired
                ? t('sidebar.account_expired_tooltip', { user: oauthUser.login })
                : t('sidebar.account_logged_tooltip', { user: oauthUser.login })
              : t('sidebar.account_login_tooltip')
          }
          aria-label={
            oauthUser
              ? oauthUser.is_expired
                ? t('sidebar.account_expired_label', { user: oauthUser.login })
                : t('sidebar.account_logged_label', { user: oauthUser.login })
              : t('sidebar.account_login_label')
          }
          style={
            oauthUser?.is_expired
              ? {
                  borderColor: 'color-mix(in srgb, var(--status-warning) 40%, transparent)',
                  background: 'var(--status-warning-bg)',
                }
              : undefined
          }
        >
          {oauthUser ? (
            <>
              <span className="nav-icon">
                {oauthUser.avatar_url ? (
                  <CachedAvatar
                    src={oauthUser.avatar_url}
                    login={oauthUser.login}
                    size={18}
                    dimmed={oauthUser.is_expired}
                  />
                ) : (
                  <span className="status-dot" />
                )}
                {oauthUser.is_expired && (
                  <span
                    style={{
                      position: 'absolute',
                      right: '-2px',
                      bottom: '-2px',
                      width: '7px',
                      height: '7px',
                      borderRadius: '50%',
                      backgroundColor: 'var(--status-warning)',
                      border: '1.5px solid var(--bg-acrylic-thin)',
                    }}
                    title={t('sidebar.account_expired_tag')}
                  />
                )}
              </span>
              {!isCollapsed && (
                <span
                  className="network-pill-text"
                  style={{ color: oauthUser.is_expired ? 'var(--status-warning)' : undefined }}
                >
                  {oauthUser.is_expired
                    ? t('sidebar.account_expired_tag')
                    : oauthUser.login.length > 14
                    ? `${oauthUser.login.slice(0, 13)}…`
                    : oauthUser.login}
                </span>
              )}
            </>
          ) : (
            <>
              <span className="nav-icon">
                <GitHubIcon size={16} />
              </span>
              {!isCollapsed && <span className="network-pill-text">{t('sidebar.account_login_btn')}</span>}
            </>
          )}
        </button>
      </div>
    </aside>
  );
});
