import React from 'react';
import { useTranslation } from 'react-i18next';
import {
  Sun,
  Moon,
  Laptop,
  Languages,
  Globe,
} from 'lucide-react';
import { SegmentedControl } from '../../../components/SegmentedControl';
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

const UI_SCALE_OPTIONS = ['100', '110', '125', '150'] as const;

const FONT_SIZE_OPTIONS = [
  { value: '12', labelKey: 'settings.font_size_compact' as const },
  { value: '14', labelKey: 'settings.font_size_standard' as const },
  { value: '16', labelKey: 'settings.font_size_comfortable' as const },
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
  const fontSizeOptions = FONT_SIZE_OPTIONS.map((item) => ({
    value: item.value,
    label: t(item.labelKey),
  }));
  const activeFontSize = normalizeFontSizePreset(fontSize);
  const activeUiScale = UI_SCALE_OPTIONS.includes(uiScale as any) ? (uiScale as AppSettings['ui_scale']) : '100';

  return (
    <>
      <div className="settings-row">
        <div className="settings-row-info">
          <span style={{ fontWeight: 510 }}>{t('settings.theme_mode')}</span>
        </div>
        <SegmentedControl
          variant="inset"
          value={currentTheme}
          onChange={(val) => onSelectTheme(val as 'light' | 'dark' | 'system')}
          options={[
            {
              value: 'light',
              label: (
                <span style={{ display: 'inline-flex', alignItems: 'center', gap: '6px' }}>
                  <Sun size={13} strokeWidth={1.5} />
                  <span>{t('settings.theme_light')}</span>
                </span>
              ),
            },
            {
              value: 'dark',
              label: (
                <span style={{ display: 'inline-flex', alignItems: 'center', gap: '6px' }}>
                  <Moon size={13} strokeWidth={1.5} />
                  <span>{t('settings.theme_dark')}</span>
                </span>
              ),
            },
            {
              value: 'system',
              label: (
                <span style={{ display: 'inline-flex', alignItems: 'center', gap: '6px' }}>
                  <Laptop size={13} strokeWidth={1.5} />
                  <span>{t('settings.theme_system')}</span>
                </span>
              ),
            },
          ]}
        />
      </div>

      <div className="settings-row">
        <div className="settings-row-info">
          <span style={{ fontWeight: 510 }}>{t('settings.language_title')}</span>
        </div>
        <SegmentedControl
          variant="inset"
          value={language}
          onChange={(val) => onSelectLanguage(val as 'zh-CN' | 'en-US')}
          options={[
            {
              value: 'zh-CN',
              label: (
                <span style={{ display: 'inline-flex', alignItems: 'center', gap: '6px' }}>
                  <Languages size={13} strokeWidth={1.5} />
                  <span>简体中文</span>
                </span>
              ),
            },
            {
              value: 'en-US',
              label: (
                <span style={{ display: 'inline-flex', alignItems: 'center', gap: '6px' }}>
                  <Globe size={13} strokeWidth={1.5} />
                  <span>English</span>
                </span>
              ),
            },
          ]}
        />
      </div>

      <div className="settings-row">
        <div className="settings-row-info">
          <span style={{ fontWeight: 510 }}>{t('settings.ui_scale')}</span>
        </div>
        <SegmentedControl
          variant="inset"
          value={activeUiScale}
          onChange={(val) => onSelectUiScale(val as AppSettings['ui_scale'])}
          options={UI_SCALE_OPTIONS.map((scale) => ({
            value: scale,
            label: `${scale}%`,
          }))}
        />
      </div>

      <div className="settings-row">
        <div className="settings-row-info">
          <span style={{ fontWeight: 510 }}>{t('settings.font_size')}</span>
        </div>
        <SegmentedControl
          variant="inset"
          value={activeFontSize}
          onChange={(val) => onSelectFontSize(val as AppSettings['font_size'])}
          options={fontSizeOptions}
        />
      </div>
    </>
  );
};
