import React, { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { Package } from 'lucide-react';
import { DEFAULT_ICON_SENTINEL } from '../styles/tokens';
import {
  getCachedIconDataRevision,
  getIconWriteSnapshot,
  getCachedIconDataUri,
  isIconInPreloadBackoff,
  isRemoteHttpIconUrl,
  requestIconLocalCache,
  subscribeIconDataReady,
  subscribeIconWriteKey,
} from '../services/iconStore';
import { getIconPlateTone, iconToneKey, measureIconTone, type IconPlateTone } from '../services/iconTone';
import { isReservedAssetOrigin, isResolvedLocalAssetUrl } from '../services/localAssetUrl';
import { normalizeId } from '../services/normalizeId';
import { isRealTauriRuntime } from '../services/tauriRuntime';

interface AppIconProps {
  icon: string;
  name: string;
  appId?: string;
  className?: string;
  style?: React.CSSProperties;
  size?: number | string;
  iconOverride?: string;
  /** 图标缩放策略：默认 `'cover'` 保持卡片铺满；管理列表可传 `'contain'` 防异形图切边。 */
  fit?: 'cover' | 'contain';
  /** 光学安全区内边距：设置后图片与回退徽章统一内缩为小圆角内块，容器底色透明。 */
  insetPadding?: number | string;
  /** 首屏以上 eager，其余一律 lazy（默认 lazy，避免全网格同时抢带宽）。 */
  loading?: 'eager' | 'lazy';
}

/** 可直接展示的图片扩展名（裸路径用；`http(s)`/`data:` 另由前缀判定，不在此列）。 */
const IMAGE_EXTENSIONS = ['.png', '.svg', '.jpg', '.webp', '.ico'];

/** 判定图标字符串是否为可展示的远端 URL、data URI 或带图片扩展名的路径。 */
export function isRemoteIcon(icon: string | undefined | null): boolean {
  if (!icon) return false;
  const value = icon.trim().toLowerCase();
  if (isReservedAssetOrigin(icon.trim())) return isResolvedLocalAssetUrl(icon.trim());
  if (
    value.startsWith('http://') ||
    value.startsWith('https://') ||
    isResolvedLocalAssetUrl(icon.trim())
  ) {
    return true;
  }
  // 裸路径按扩展名收尾判定（忽略 `?` 查询与 `#` 描点），避免类似 `foo.png-evil` 误判。
  const path = value.split(/[?#]/, 1)[0];
  return IMAGE_EXTENSIONS.some((ext) => path.endsWith(ext));
}

/** 按优先级解析有效图标：`iconOverride` > `storeIcon` > `bufferedFirstPaint` > `icon`（空串有效）。 */
export function resolveActiveIcon(
  iconOverride: string | undefined,
  storeIcon: string | undefined,
  bufferedFirstPaint: string | undefined,
  icon: string,
): string {
  if (iconOverride !== undefined) return iconOverride;
  if (storeIcon !== undefined) return storeIcon;
  if (bufferedFirstPaint !== undefined) return bufferedFirstPaint;
  return icon;
}

/** 解析最终可渲染地址：`data:` 或覆写值直显，其余优先读取本地落盘缓存后回落原值。 */
export function resolveDisplaySrc(
  activeIcon: string,
  hasIconOverride: boolean,
  appIdNorm: string,
): string {
  if (!activeIcon) return '';
  if (isResolvedLocalAssetUrl(activeIcon)) return activeIcon;
  if (hasIconOverride) return activeIcon;
  const fromUrlCache = getCachedIconDataUri(activeIcon);
  if (fromUrlCache) return fromUrlCache;
  const fromIdCache = appIdNorm ? getCachedIconDataUri(appIdNorm) : undefined;
  return fromIdCache ?? activeIcon;
}

/** 无可读首字母时的线性包裹图标，尺寸随所在徽章字号缩放。 */
const PackageGlyph: React.FC = () => <Package size="1.1em" strokeWidth={1.5} aria-hidden="true" />;

/** 首字母缩写；名称没有可读字符时换成 `PackageGlyph`。 */
function initialsOrGlyph(name: string): React.ReactNode {
  return getInitials(name) ?? <PackageGlyph />;
}

// 首字母缩写徽章（如 RustDesk -> RD，LocalSend -> LS）；名称没有可读字符时返回 `null`。
export function getInitials(name: string): string | null {
  const clean = name.replace(/[^\w\s\u4e00-\u9fa5]/g, '').trim();
  if (!clean) return null;
  const words = clean.split(/\s+/);
  if (words.length >= 2) return (words[0][0] + words[1][0]).toUpperCase();
  const camelParts = clean.match(/[A-Z][a-z0-9]*/g);
  if (camelParts && camelParts.length >= 2) {
    return (camelParts[0][0] + camelParts[1][0]).toUpperCase();
  }
  return clean.slice(0, 2).toUpperCase();
}

/** 无图时的中性底板：首字母与包裹图标铺在同一块控件灰上，不使用数据里的 `icon_bg` 配色。 */
const FALLBACK_TILE_BG = 'var(--bg-fill-control)';

const viewportRequests = new Map<Element, () => void>();
let viewportObserver: IntersectionObserver | undefined;

function requestWhenNear(element: Element, request: () => void): () => void {
  viewportObserver ??= new IntersectionObserver(entries => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      const start = viewportRequests.get(entry.target);
      if (start) {
        viewportRequests.delete(entry.target);
        viewportObserver?.unobserve(entry.target);
        start();
      }
    }
  }, { rootMargin: '240px' });
  viewportRequests.set(element, request);
  viewportObserver.observe(element);
  return () => {
    if (viewportRequests.get(element) !== request) return;
    viewportRequests.delete(element);
    viewportObserver?.unobserve(element);
  };
}

export const AppIcon: React.FC<AppIconProps> = ({
  icon,
  name,
  appId,
  className = '',
  style = {},
  size,
  iconOverride,
  fit = 'cover',
  insetPadding,
  loading = 'lazy',
}) => {
  const appIdNorm = appId ? normalizeId(appId) : '';
  const containerRef = useRef<HTMLDivElement>(null);
  const subscribeWrite = useCallback((listener: () => void) =>
    subscribeIconWriteKey(appIdNorm, listener), [appIdNorm]);
  const readWrite = useCallback(() => getIconWriteSnapshot(appIdNorm), [appIdNorm]);
  const storeIcon = useSyncExternalStore(subscribeWrite, readWrite);
  const activeIcon = resolveActiveIcon(iconOverride, storeIcon, undefined, icon);
  const overridden = iconOverride !== undefined;
  // Payload data: URIs are not subscription keys; the write channel owns those updates.
  const remoteKey = isRemoteHttpIconUrl(activeIcon) ? activeIcon : '';
  const subscribeData = useCallback((listener: () => void) =>
    subscribeIconDataReady([appIdNorm, remoteKey], listener), [appIdNorm, remoteKey]);
  const realTauri = isRealTauriRuntime();
  const readData = useCallback(() => {
    const src = resolveDisplaySrc(activeIcon, overridden, appIdNorm);
    // null distinct from an unchanged remote URL: wake up to show the failure badge.
    return realTauri && !overridden && remoteKey && !isResolvedLocalAssetUrl(src) &&
      isIconInPreloadBackoff(remoteKey) ? null : src;
  }, [activeIcon, overridden, appIdNorm, realTauri, remoteKey]);
  const snapshot = useSyncExternalStore(subscribeData, readData);
  const displaySrc = snapshot ?? activeIcon;

  useEffect(() => {
    if (overridden || !remoteKey || isResolvedLocalAssetUrl(displaySrc)) return;
    const request = () => requestIconLocalCache(appIdNorm || undefined, remoteKey);
    const element = containerRef.current;
    if (loading === 'eager' || typeof IntersectionObserver !== 'function' || !element) {
      request();
      return;
    }
    return requestWhenNear(element, request);
  }, [appIdNorm, remoteKey, displaySrc, overridden, loading]);

  // 判断是否为网络图片 URL（复用模块级唯一谓词，禁止内联重复形状）
  const isUrl = isRemoteIcon(activeIcon);

  // prop 或落盘展示源切换即重置错误态（远端直连失败后一旦本地缓存 data: 就绪立即自愈显示）。
  const [hasError, setHasError] = useState(false);
  // 详情恢复时，同一张图可从缓存切到 iconOverride。缓存键会变，src 不变就不会再次触发 load。
  const [loaded, setLoaded] = useState<{ src: string; tone: IconPlateTone | undefined } | null>(null);
  const handleLoad = (event: React.SyntheticEvent<HTMLImageElement>) => {
    const dataRevision = isResolvedLocalAssetUrl(displaySrc) && !overridden
      ? getCachedIconDataRevision(isResolvedLocalAssetUrl(activeIcon) ? appIdNorm : activeIcon, displaySrc)
        ?? getCachedIconDataRevision(appIdNorm, displaySrc)
      : undefined;
    const toneKey = iconToneKey(displaySrc, remoteKey || appIdNorm, dataRevision);
    measureIconTone(toneKey, event.currentTarget);
    setLoaded({ src: displaySrc, tone: getIconPlateTone(toneKey) });
  };
  useEffect(() => {
    setHasError(false);
  }, [activeIcon, displaySrc]);

  // 真实 Tauri 下远端图标统一由后端落盘后以 data: 渲染：未命中 data: 且未失败时显示占位等待后端；
  // 后端失败进入退避期后直接定格首字母徽章，绝不回退 WebView 直连远端 <img>。
  const inBackoff = snapshot === null;
  // 粘滞记录当前 activeIcon 的后端失败态，避免退避过期后在已挂载状态下退回等待底板
  const [backendFailedIcon, setBackendFailedIcon] = useState('');
  useEffect(() => {
    if (inBackoff && backendFailedIcon !== activeIcon) setBackendFailedIcon(activeIcon);
  }, [inBackoff, activeIcon, backendFailedIcon]);
  const backendFailed = inBackoff || (activeIcon !== '' && backendFailedIcon === activeIcon);
  const blockedRemoteInTauri =
    realTauri &&
    iconOverride === undefined &&
    isRemoteHttpIconUrl(activeIcon) &&
    !isResolvedLocalAssetUrl(displaySrc);
  const awaitingBackend = blockedRemoteInTauri && !backendFailed;

  const handleError = () => {
    setHasError(true);
  };

  const isImageActive = isUrl && !hasError && !(blockedRemoteInTauri && backendFailed);
  // 可渲染判定看 displaySrc 本体：activeIcon 为旧 URL 而 displaySrc 被清空/
  // 解析失败置 '' 时，若仍按 activeIcon 渲染 <img src=""> 即永久裂图（hasError 永不置位）。
  const isDisplaySrcRenderable = displaySrc.trim() !== '' && isRemoteIcon(displaySrc);
  const showImg = isImageActive && isDisplaySrcRenderable && !blockedRemoteInTauri;
  // 非图即徽章：加载失败、真实 Tauri 后端失败、图标为空、地址不可渲染，或轮转覆盖为非图（L5 切空意图）。
  const isFallbackBadge =
    !showImg &&
    !awaitingBackend &&
    ((blockedRemoteInTauri && backendFailed) ||
      (isUrl && hasError) ||
      !activeIcon ||
      (isUrl && !isDisplaySrcRenderable) ||
      (iconOverride !== undefined && !isUrl));

  const isInset = insetPadding !== undefined;
  // 透明底单色图标写出 `data-tone`；底板色 `--app-icon-plate` 由 components-app-card.css
  // 按主题定义，须经内联 background 引用（内联样式优先于样式表）。
  const tone = showImg && loaded?.src === displaySrc ? loaded.tone : undefined;
  const containerStyle: React.CSSProperties = {
    // 内缩模式下底板由外层框提供，回退色改铺在内块上。
    background:
      isImageActive || isInset
        ? (style?.background ?? (tone ? 'var(--app-icon-plate, transparent)' : 'transparent'))
        : FALLBACK_TILE_BG,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    overflow: 'hidden',
    position: 'relative',
    boxSizing: 'border-box',
    ...(isInset ? { padding: insetPadding } : {}),
    ...(size ? { width: size, height: size } : {}),
    ...style,
  };
  // 内缩模式下徽章与 emoji 与图片同为一块小圆角内块，铺回退色。
  const fallbackTileStyle: React.CSSProperties = isInset
    ? {
        width: '100%',
        height: '100%',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        background: FALLBACK_TILE_BG,
        borderRadius: 'var(--radius-xs, 4px)',
      }
    : {};
  const badgeTextStyle: React.CSSProperties = {
    // 容器可经 `--app-icon-badge-font` 指定徽章字号（如 AppIconFrame 各档），缺省随容器字号。
    fontSize: 'var(--app-icon-badge-font, 0.45em)',
    fontWeight: 590,
    letterSpacing: '0.5px',
    whiteSpace: 'nowrap',
    color: 'var(--text-secondary)',
    userSelect: 'none',
  };

  // 加载占位：图片解码前或等待后端读盘时垫在底下的首字母块。CSS 延迟淡入
  // （`.app-icon-placeholder`），本地缓存这类瞬时命中不会闪出徽章。
  const placeholder = (
    <span
      className="app-icon-placeholder"
      aria-hidden="true"
      style={{
        position: 'absolute',
        inset: isInset ? insetPadding : 0,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        background: FALLBACK_TILE_BG,
        borderRadius: isInset ? 'var(--radius-xs, 4px)' : 'inherit',
        ...badgeTextStyle,
      }}
    >
      {initialsOrGlyph(name)}
    </span>
  );

  return (
    <div
      ref={containerRef}
      className={`app-icon-container ${className}`}
      style={containerStyle}
      data-tone={tone}
    >
      {showImg ? (
        <>
          {loaded?.src !== displaySrc && placeholder}
          <img
            src={displaySrc}
            alt={name}
            className="app-icon-image"
            decoding="async"
            loading={loading}
            onLoad={handleLoad}
            onError={handleError}
            style={{
              // 定位后按文档顺序叠在占位之上
              position: 'relative',
              width: '100%',
              height: '100%',
              objectFit: fit,
              borderRadius: isInset ? 'var(--radius-xs, 4px)' : 'inherit',
              display: 'block',
              opacity: 1,
            }}
          />
        </>
      ) : awaitingBackend ? (
        // 等待后端读盘/下载：本地已落盘约 1ms 即切入 data: 实图，慢时才淡入首字母占位。
        <>
          <span
            className="app-icon-pending"
            aria-hidden="true"
            style={{ ...fallbackTileStyle, background: 'transparent' }}
          />
          {placeholder}
        </>
      ) : isFallbackBadge ? (
        <span className="app-icon-fallback-badge" style={{ ...fallbackTileStyle, ...badgeTextStyle }}>
          {initialsOrGlyph(name)}
        </span>
      ) : (
        <span className="app-icon-emoji" style={fallbackTileStyle}>
          {activeIcon && activeIcon !== DEFAULT_ICON_SENTINEL ? activeIcon : <PackageGlyph />}
        </span>
      )}
    </div>
  );
};
