import type React from 'react';
import type { AppSummary } from '../types';
import { getAppDescription, isAppCataloged } from '../utils/appHelper';
import { isPlaceholderDescription } from '../services/trends';

/** 卡片展示用描述：当前语言描述 → 英文描述 → 原始描述，空或占位文案跳过，都无效时返回 `fallback`。 */
export function cardDescription(
  app: Pick<AppSummary, 'description' | 'description_en' | 'is_cataloged'> & { category?: string },
  locale: string,
  fallback: string,
): string {
  const cataloged = isAppCataloged(app);
  const isValidDescription = (v: unknown): v is string =>
    typeof v === 'string' && v.trim() !== '' && !isPlaceholderDescription(v, cataloged);
  const langDesc = getAppDescription(app, locale);
  if (isValidDescription(langDesc)) return langDesc;
  if (isValidDescription(app.description_en)) return app.description_en;
  if (isValidDescription(app.description)) return app.description;
  return fallback;
}

/**
 * 整卡 `role="button"` 的键盘激活：只响应卡片自身的 Enter / Space，
 * 内部按钮的按键冒泡上来时不触发；Space 不滚动页面。
 */
export function cardActivationKeyDown(onActivate: () => void): React.KeyboardEventHandler<HTMLElement> {
  return (e) => {
    if (e.target !== e.currentTarget) return;
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      onActivate();
    }
  };
}
