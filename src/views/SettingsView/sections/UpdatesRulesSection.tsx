import React from 'react';
import { CountBadge } from '../../../components/CountBadge';
import { useTranslation } from 'react-i18next';
import { Shield } from 'lucide-react';
import { SegmentedControl } from '../../../components/SegmentedControl';
import { ClientUpdateRow } from '../../../components/ClientUpdateRow';
import type { AppSettings } from '../../../types';

interface UpdatesRulesSectionProps {
  updateFrequency: AppSettings['update_frequency'];
  watchNotifyFrequency: string;
  updateRulesCount: number;
  onSelectUpdateFrequency: (freq: AppSettings['update_frequency']) => void;
  onSelectWatchFrequency: (freq: 'startup' | 'daily') => void;
  onOpenRules: () => void;
}

export const UpdatesRulesSection: React.FC<UpdatesRulesSectionProps> = ({
  updateFrequency,
  watchNotifyFrequency,
  updateRulesCount,
  onSelectUpdateFrequency,
  onSelectWatchFrequency,
  onOpenRules,
}) => {
  const { t } = useTranslation();

  return (
    <>
      <div className="settings-row">
        <div className="settings-row-info">
          <span style={{ fontWeight: 510 }}>{t('settings.update_frequency')}</span>
        </div>
        <SegmentedControl
          variant="inset"
          value={updateFrequency}
          onChange={(val) => onSelectUpdateFrequency(val)}
          options={[
            { value: 'startup', label: t('settings.freq_startup') },
            { value: 'manual', label: t('settings.freq_manual') },
          ]}
        />
      </div>

      <ClientUpdateRow />

      <div className="settings-row">
        <div className="settings-row-info">
          <span style={{ fontWeight: 510 }}>{t('settings.watch_notify_frequency')}</span>
        </div>
        <SegmentedControl
          variant="inset"
          value={watchNotifyFrequency}
          onChange={(val) => onSelectWatchFrequency(val as 'startup' | 'daily')}
          options={[
            { value: 'startup', label: t('settings.watch_startup') },
            { value: 'daily', label: t('settings.watch_daily') },
          ]}
        />
      </div>

      <div className="settings-row" style={{ alignItems: 'center' }}>
        <div className="settings-row-info">
          <span style={{ fontWeight: 510 }}>{t('settings.rules_title')}</span>
        </div>
        <button
          type="button"
          className="btn-fluent btn-fill btn-compact"
          onClick={onOpenRules}
        >
          <Shield size={13} strokeWidth={1.5} />
          <span>{t('settings.rules_btn')}</span>
          <CountBadge value={updateRulesCount} hideZero />
        </button>
      </div>
    </>
  );
};
