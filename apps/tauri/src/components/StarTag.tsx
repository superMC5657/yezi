import React from 'react';
import { formatStars } from '../services/trends';
import { StarGlyph } from './icons/AccentGlyphs';

/** 卡片底部的星数标签：琥珀星标 + 缩写星数。 */
export const StarTag: React.FC<{ stars: number; testId?: string }> = ({ stars, testId }) => (
  <span className="app-tag app-tag-star" data-testid={testId}>
    <StarGlyph size={11} />
    <span>{formatStars(stars)}</span>
  </span>
);
