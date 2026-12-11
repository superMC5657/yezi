import React, { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { X } from 'lucide-react';
import { InterestChips, orderedCategories, toggleCategory } from '../../components/InterestChips';

interface InterestPickerProps {
  /** 保存选中的分类；返回 false 表示保存失败（保持卡片，可重试）。 */
  onSave: (categories: string[]) => Promise<boolean>;
  onSkip: () => void;
}

/** 冷启动兴趣选择卡：10 个标准分类多选，至少选 1 个才保存。 */
export const InterestPicker: React.FC<InterestPickerProps> = ({ onSave, onSkip }) => {
  const { t } = useTranslation();
  const [selected, setSelected] = useState<ReadonlySet<string>>(() => new Set());
  const [error, setError] = useState(false);
  const [saving, setSaving] = useState(false);

  const toggle = (cat: string) => {
    setError(false);
    setSelected((prev) => toggleCategory(prev, cat));
  };

  const save = async () => {
    if (selected.size === 0) {
      setError(true);
      return;
    }
    setSaving(true);
    const ok = await onSave(orderedCategories(selected));
    setSaving(false);
    if (!ok) setError(false);
  };

  return (
    <section className="interest-picker" data-testid="interest-picker" aria-labelledby="interest-picker-title">
      <div className="interest-picker-head">
        <div>
          <h3 id="interest-picker-title" className="interest-picker-title">{t('featured.interest.title')}</h3>
          <p className="interest-picker-desc">{t('featured.interest.desc')}</p>
        </div>
        <button
          type="button"
          className="btn-fluent btn-ghost btn-sm"
          data-testid="interest-picker-skip"
          onClick={onSkip}
          aria-label={t('featured.interest.skip')}
          title={t('featured.interest.skip')}
        >
          <X size={14} strokeWidth={1.5} aria-hidden="true" />
        </button>
      </div>
      <InterestChips
        selected={selected}
        onToggle={toggle}
        ariaLabel={t('featured.interest.title')}
        disabled={saving}
      />
      <div className="interest-picker-actions">
        <button
          type="button"
          className="btn-fluent btn-primary"
          data-testid="interest-picker-save"
          onClick={save}
          disabled={saving}
        >
          {t('featured.interest.save')}
        </button>
        {error && (
          <span className="interest-picker-error" role="alert" data-testid="interest-picker-error">
            {t('featured.interest.pick_one')}
          </span>
        )}
      </div>
    </section>
  );
};
