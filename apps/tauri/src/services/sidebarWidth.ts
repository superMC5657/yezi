/** 侧栏展开时的宽度：标准像素，默认值与上下限取自 `config/yezi.toml` 的 `[layout]`，两端共用同一份偏好。 */
import { PROJECT_CONFIG } from '../config/projectConfig';
import { createUiPreference } from './uiPreferences';

export const { sidebarWidth: DEFAULT_SIDEBAR_WIDTH, sidebarMinWidth: SIDEBAR_MIN_WIDTH, sidebarMaxWidth: SIDEBAR_MAX_WIDTH } =
  PROJECT_CONFIG.layout;

const preference = createUiPreference('ui.sidebar.width', 'yezi_sidebar_width');

/** 与 Rust 端 `LayoutConfig::clamp_sidebar_width` 同一规则。 */
export function clampSidebarWidth(width: number): number {
  if (!Number.isFinite(width)) return DEFAULT_SIDEBAR_WIDTH;
  return Math.min(SIDEBAR_MAX_WIDTH, Math.max(SIDEBAR_MIN_WIDTH, Math.round(width)));
}

export const hydrateSidebarWidth = preference.hydrate;

export function loadSidebarWidth(): number {
  const raw = preference.read()?.trim();
  return clampSidebarWidth(raw ? Number(raw) : NaN);
}

export function saveSidebarWidth(width: number): void {
  preference.write(JSON.stringify(clampSidebarWidth(width)));
}
