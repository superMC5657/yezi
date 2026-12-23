import React from 'react';
import { useTranslation } from 'react-i18next';
import { Sun, Moon, Laptop } from 'lucide-react';
import { SelectMenu } from '../../../components/SelectMenu';
import { SettingsRow } from '../../../components/SettingsRow';
import { normalizeFontSizePreset } from '../../../utils/density';
import type { AppSettings } from '../../../types';

interface AppearanceSectionProps {
  currentTheme: 'light' | 'dark' | 'system';
  language: string;
  uiScale: string;
  fontSize: AppSettings['font_size'];
  onSelectTheme: (theme: 'light' | 'dark' | 'system') => void;
  onSelectLanguage: (lang: 'zh-CN' | 'en-US') => void;
  onSelectUiScale: (scale: '100' | '110' | '125' | '150') => void;
  onSelectFontSize: (val: AppSettings['font_size']) => void;
}

const LANGUAGE_OPTIONS = [
  { value: 'zh-CN', label: '简体中文' },
  { value: 'en-US', label: 'English' },
] as const;

const UI_SCALE_OPTIONS = [
  { value: '100', label: '100%' },
  { value: '110', label: '110%' },
  { value: '125', label: '125%' },
  { value: '150', label: '150%' },
] as const;

export const AppearanceSection: React.FC<AppearanceSectionProps> = ({
  currentTheme,
  language,
  uiScale,
  fontSize,
  onSelectTheme,
  onSelectLanguage,
  onSelectUiScale,
  onSelectFontSize,
}) => {
  const { t } = useTranslation();

  return (
    <>
      <SettingsRow title={t('settings.theme_mode')}>
        <SelectMenu
          label={t('settings.theme_mode')}
          value={currentTheme}
          onChange={onSelectTheme}
          options={[
            { value: 'light', label: t('settings.theme_light'), icon: <Sun strokeWidth={1.5} /> },
            { value: 'dark', label: t('settings.theme_dark'), icon: <Moon strokeWidth={1.5} /> },
            { value: 'system', label: t('settings.theme_system'), icon: <Laptop strokeWidth={1.5} /> },
          ]}
        />
      </SettingsRow>

      <SettingsRow title={t('settings.language_title')}>
        <SelectMenu
          label={t('settings.language_title')}
          value={language as 'zh-CN' | 'en-US'}
          onChange={onSelectLanguage}
          options={LANGUAGE_OPTIONS}
        />
      </SettingsRow>

      <SettingsRow title={t('settings.ui_scale')}>
        <SelectMenu
          label={t('settings.ui_scale')}
          value={uiScale as AppSettings['ui_scale']}
          onChange={onSelectUiScale}
          options={UI_SCALE_OPTIONS}
        />
      </SettingsRow>

      <SettingsRow title={t('settings.font_size')}>
        <SelectMenu
          label={t('settings.font_size')}
          value={normalizeFontSizePreset(fontSize)}
          onChange={onSelectFontSize}
          options={[
            { value: '12', label: t('settings.font_size_compact') },
            { value: '14', label: t('settings.font_size_standard') },
            { value: '16', label: t('settings.font_size_comfortable') },
          ]}
        />
      </SettingsRow>
    </>
  );
};
