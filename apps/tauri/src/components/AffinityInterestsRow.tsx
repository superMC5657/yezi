import React, { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Pencil } from 'lucide-react';
import { getCategoryLabel } from '../utils/appHelper';
import { InterestChips, orderedCategories, toggleCategory } from './InterestChips';
import { SettingsIconButton, SettingsRow } from './SettingsRow';

interface AffinityInterestsRowProps {
  interestSeeds: readonly string[];
  busy: boolean;
  onSaveInterests: (categories: string[]) => Promise<boolean>;
}

/** 「感兴趣的方向」设置行：平时只列出已选方向，编辑时展开选择器。 */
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
  const summary = currentList.map((c) => getCategoryLabel(c, c, t)).join(' · ');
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
    <SettingsRow
      title={t('affinity_privacy.interests_title')}
      testId="affinity-interests-row"
      details={editing && (
        <div data-testid="affinity-interests-editor" className="settings-row-stack">
          <InterestChips
            selected={draft}
            onToggle={(cat) => setDraft((prev) => toggleCategory(prev, cat))}
            ariaLabel={t('affinity_privacy.interests_title')}
            disabled={busy}
            className="interest-chips-inline"
            testIdPrefix="affinity-interest-chip"
          />
          <div className="settings-row-actions">
            {currentList.length > 0 && (
              <button
                type="button"
                data-testid="affinity-clear-interests-btn"
                className="btn-fluent btn-ghost btn-compact"
                onClick={() => void handleSave([])}
                disabled={busy}
              >
                {t('affinity_privacy.clear_interests_btn')}
              </button>
            )}
            <button
              type="button"
              data-testid="affinity-cancel-interests-btn"
              className="btn-fluent btn-fill btn-compact"
              onClick={() => setEditing(false)}
              disabled={busy}
            >
              {t('common.cancel')}
            </button>
            <button
              type="button"
              data-testid="affinity-save-interests-btn"
              className="btn-fluent btn-primary btn-compact"
              onClick={() => void handleSave(draftList)}
              disabled={busy || !dirty}
            >
              {t('common.save')}
            </button>
          </div>
        </div>
      )}
    >
      {!editing && (
        <>
          {currentList.length > 0 && (
            <span className="settings-row-value" data-testid="affinity-interest-seeds" title={summary}>
              {summary}
            </span>
          )}
          <SettingsIconButton
            data-testid="affinity-edit-interests-btn"
            label={t('affinity_privacy.select_interests_btn')}
            onClick={openEditor}
            disabled={busy}
          >
            <Pencil strokeWidth={1.5} />
          </SettingsIconButton>
        </>
      )}
    </SettingsRow>
  );
};
