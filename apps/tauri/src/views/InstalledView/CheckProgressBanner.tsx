import React from 'react';
import { useTranslation } from 'react-i18next';
import '../../i18n';
import { useUpdateCheckProgress, type UpdateProgressStore } from '../../services/updateProgressStore';
import type { UpdateCheckProgressPayload } from '../../types';

/** 检查更新进行中的进度条：当前比对的应用与百分比。 */
export const CheckProgressBanner: React.FC<{ progress?: UpdateCheckProgressPayload | null; store?: UpdateProgressStore }> = ({
  progress: supplied,
  store,
}) => {
  const live = useUpdateCheckProgress(store);
  const progress = supplied !== undefined ? supplied : live;
  const { t } = useTranslation();
  const hasTotal = Boolean(progress && progress.total > 0);
  const pct =
    progress && progress.total > 0
      ? Math.min(100, Math.round((progress.checked / progress.total) * 100))
      : 0;

  return (
    <div className="manage-progress-banner" role="status" aria-live="polite">
      <div className="manage-progress-left">
        <span className="spinner-icon" aria-hidden="true" />
        <span>{t('installed.progress_title')}</span>
        {hasTotal && progress?.app_name && <span className="manage-progress-name">{progress.app_name}</span>}
      </div>
      {hasTotal && <span className="manage-progress-meta">{pct}%</span>}
      <div className="manage-progress-track">
        <div className="manage-progress-fill" style={{ width: `${pct}%` }} />
      </div>
    </div>
  );
};
