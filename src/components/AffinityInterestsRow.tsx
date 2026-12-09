import React, { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Compass } from 'lucide-react';
import { InterestChips, orderedCategories, toggleCategory } from './InterestChips';

interface AffinityInterestsRowProps {
  interestSeeds: readonly string[];
  busy: boolean;
  onSaveInterests: (categories: string[]) => Promise<boolean>;
}

/** 用户画像设置页中的「感兴趣的方向」子行，支持重新选择、取消与清空。 */
export const AffinityInterestsRow: React.FC<AffinityInterestsRowProps> = ({
  interestSeeds,
  busy,
  onSaveInterests,
}) => {
  const { t } = useTranslation();
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState<ReadonlySet<string>>(() => new Set());

  const currentSet = new Set(interestSeeds.map((seed) => seed.trim().toLowerCase()).filter(Boolean));
  const currentList = orderedCategories(currentSet);
  const draftList = orderedCategories(draft);
  const dirty =
    currentList.length !== draftList.length ||
    currentList.some((cat, index) => cat !== draftList[index]);

  const openEditor = () => {
    setDraft(new Set(currentList));
    setEditing(true);
  };

  const handleSave = async (categories: string[]) => {
    const ok = await onSaveInterests(categories);
    if (ok) setEditing(false);
  };

  return (
    <div
      data-testid="affinity-interests-row"
      style={{
        display: 'flex',
        flexDirection: 'column',
        gap: '10px',
        paddingTop: '12px',
        borderTop: '1px solid var(--border-subtle)',
      }}
    >
      <div
        style={{
          display: 'flex',
          justifyContent: 'space-between',
          alignItems: 'center',
          gap: '16px',
          flexWrap: 'wrap',
        }}
      >
        <div className="settings-row-info" style={{ minWidth: 0 }}>
          <span style={{ display: 'inline-flex', alignItems: 'center', gap: '8px', fontWeight: 510 }}>
            <Compass size={14} strokeWidth={1.5} />
            <span>{t('affinity_privacy.interests_title')}</span>
          </span>
        </div>
        {!editing && (
          <div style={{ display: 'flex', gap: '8px', alignItems: 'center', flexWrap: 'wrap' }}>
            {currentList.length > 0 && (
              <button
                type="button"
                data-testid="affinity-clear-interests-btn"
                className="btn-fluent btn-fill btn-compact"
                onClick={() => void handleSave([])}
                disabled={busy}
              >
                <span>{t('affinity_privacy.clear_interests_btn')}</span>
              </button>
            )}
            <button
              type="button"
              data-testid="affinity-edit-interests-btn"
              className="btn-fluent btn-fill btn-compact"
              onClick={openEditor}
              disabled={busy}
            >
              <span>
                {currentList.length > 0
                  ? t('affinity_privacy.reselect_interests_btn')
                  : t('affinity_privacy.select_interests_btn')}
              </span>
            </button>
          </div>
        )}
      </div>

      {editing && (
        <div data-testid="affinity-interests-editor" style={{ display: 'flex', flexDirection: 'column', gap: '10px' }}>
          <InterestChips
            selected={draft}
            onToggle={(cat) => setDraft((prev) => toggleCategory(prev, cat))}
            ariaLabel={t('affinity_privacy.interests_title')}
            disabled={busy}
            className="interest-chips-inline"
            testIdPrefix="affinity-interest-chip"
          />
          <div style={{ display: 'flex', gap: '8px', alignItems: 'center', flexWrap: 'wrap' }}>
            <button
              type="button"
              data-testid="affinity-save-interests-btn"
              className="btn-fluent btn-primary btn-compact"
              onClick={() => void handleSave(draftList)}
              disabled={busy || !dirty}
            >
              <span>{t('common.save')}</span>
            </button>
            <button
              type="button"
              data-testid="affinity-cancel-interests-btn"
              className="btn-fluent btn-fill btn-compact"
              onClick={() => setEditing(false)}
              disabled={busy}
            >
              <span>{t('common.cancel')}</span>
            </button>
          </div>
        </div>
      )}
    </div>
  );
};
