import React from 'react';
import { ChevronRight } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ClientUpdateRow } from '../../../components/ClientUpdateRow';
import { SelectMenu } from '../../../components/SelectMenu';
import { SettingsIconButton, SettingsRow } from '../../../components/SettingsRow';
import { ToggleSwitch } from '../../../components/ToggleSwitch';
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
      <SettingsRow title={t('settings.update_frequency')}>
        <ToggleSwitch
          label={t('settings.update_frequency')}
          checked={updateFrequency === 'startup'}
          onChange={(on) => onSelectUpdateFrequency(on ? 'startup' : 'manual')}
        />
      </SettingsRow>

      <ClientUpdateRow />

      <SettingsRow title={t('settings.watch_notify_frequency')}>
        <SelectMenu
          label={t('settings.watch_notify_frequency')}
          value={watchNotifyFrequency as 'startup' | 'daily'}
          onChange={onSelectWatchFrequency}
          options={[
            { value: 'startup', label: t('settings.watch_startup') },
            { value: 'daily', label: t('settings.watch_daily') },
          ]}
        />
      </SettingsRow>

      <SettingsRow title={t('settings.rules_title')} count={updateRulesCount}>
        <SettingsIconButton label={t('settings.rules_title')} onClick={onOpenRules}>
          <ChevronRight strokeWidth={1.5} />
        </SettingsIconButton>
      </SettingsRow>
    </>
  );
};
