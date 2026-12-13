import React from 'react';
import { Bookmark, Star } from 'lucide-react';

interface AccentGlyphProps {
  size: number;
  /** 激活态整体铺 `--accent-star`；未激活只描边并跟随当前文字色。 */
  active?: boolean;
}

function accentPaint(active: boolean): { fill: string; stroke: string } {
  return active
    ? { fill: 'var(--accent-star)', stroke: 'var(--accent-star)' }
    : { fill: 'none', stroke: 'currentColor' };
}

/** GitHub Star 图标（星数标签、Star 按钮共用）。 */
export const StarGlyph: React.FC<AccentGlyphProps> = ({ size, active = true }) => (
  <Star size={size} strokeWidth={1.5} {...accentPaint(active)} aria-hidden="true" />
);

/** 本地收藏图标（卡片与详情页收藏按钮共用）。 */
export const BookmarkGlyph: React.FC<AccentGlyphProps> = ({ size, active = true }) => (
  <Bookmark size={size} strokeWidth={1.5} {...accentPaint(active)} aria-hidden="true" />
);
