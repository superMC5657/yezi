import React from 'react';
import { useTranslation } from 'react-i18next';
import { Check } from 'lucide-react';
import { OFFICIAL_CATEGORIES, getCategoryLabel } from '../utils/appHelper';

/** 切换分类集合中的某一项，返回新 Set。 */
export function toggleCategory(prev: ReadonlySet<string>, category: string): Set<string> {
  const next = new Set(prev);
  if (next.has(category)) next.delete(category);
  else next.add(category);
  return next;
}

/** 按官方标准分类顺序导出已选分类 key。 */
export function orderedCategories(selected: ReadonlySet<string>): string[] {
  return OFFICIAL_CATEGORIES.filter((cat) => selected.has(cat));
}

interface InterestChipsProps {
  selected: ReadonlySet<string>;
  onToggle: (category: string) => void;
  ariaLabel: string;
  disabled?: boolean;
  className?: string;
  testIdPrefix?: string;
}

/** 10 个标准分类的多选胶囊组，供精选页冷启动与用户画像设置页共用。 */
export const InterestChips: React.FC<InterestChipsProps> = ({
  selected,
  onToggle,
  ariaLabel,
  disabled = false,
  className,
  testIdPrefix = 'interest-chip',
}) => {
  const { t } = useTranslation();

  return (
    <div
      className={className ? `interest-chips ${className}` : 'interest-chips'}
      role="group"
      aria-label={ariaLabel}
    >
      {OFFICIAL_CATEGORIES.map((cat) => {
        const on = selected.has(cat);
        return (
          <button
            key={cat}
            type="button"
            className={`interest-chip${on ? ' active' : ''}`}
            aria-pressed={on}
            data-testid={`${testIdPrefix}-${cat}`}
            disabled={disabled}
            onClick={() => onToggle(cat)}
          >
            {on && <Check size={12} strokeWidth={1.5} aria-hidden="true" />}
            <span>{getCategoryLabel(cat, cat, t)}</span>
          </button>
        );
      })}
    </div>
  );
};
