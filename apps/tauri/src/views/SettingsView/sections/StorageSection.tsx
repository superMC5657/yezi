import { UninstallHistoryRow } from './UninstallHistoryRow';
import React, { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { FolderOpen, FolderPlus, Trash2 } from 'lucide-react';
import { InlineNotice } from '../../../components/InlineNotice';
import { SettingsDisclosure, SettingsIconButton, SettingsRow } from '../../../components/SettingsRow';
import { tauriApi } from '../../../services/api';
import type { AppSettings } from '../../../types';
import { useCustomScanDirs } from '../../../app/hooks/useCustomScanDirs';

interface DirectoryRowProps {
  title: string;
  value: string;
  fallback: string;
  pickerTitle: string;
  onChange: (value: string) => void;
}

const DirectoryRow: React.FC<DirectoryRowProps> = ({ title, value, fallback, pickerTitle, onChange }) => {
  const [draft, setDraft] = useState<string | null>(null);
  const picking = useRef(false);
  // 切走共享目录会给旧目录下的程序登记来源，不能让输入中的路径前缀生效。
  const commit = (text: string | null) => {
    if (text === null) return;
    setDraft(null);
    const next = text.trim();
    if (next !== value) onChange(next);
  };
  return (
    <SettingsRow title={title}>
      <div
        className="settings-field"
        onBlur={(e) => {
          if (!picking.current && !e.currentTarget.contains(e.relatedTarget)) commit(draft);
        }}
      >
        <input
          type="text"
          className="settings-input"
          aria-label={title}
          value={draft ?? (value || fallback)}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing) return;
            if (e.key === 'Enter') commit(draft);
            if (e.key === 'Escape') setDraft(null);
          }}
          placeholder={fallback}
          spellCheck={false}
        />
        <SettingsIconButton
          label={pickerTitle}
          onMouseDown={(e) => e.currentTarget.focus()}
          onClick={async () => {
            // 原生选择器可能同步触发失焦，此时手输草稿还没从界面清除。
            picking.current = true;
            setDraft(null);
            try {
              const picked = await tauriApi.selectFolder(value, pickerTitle);
              if (picked) commit(picked);
            } catch {
              /* 用户取消了文件夹选择器 */
            } finally {
              picking.current = false;
            }
          }}
        >
          <FolderOpen strokeWidth={1.5} />
        </SettingsIconButton>
      </div>
    </SettingsRow>
  );
};

interface StorageSectionProps {
  downloadDir: string;
  portableDir: string;
  sharedDir: string;
  onUpdateSetting: <K extends keyof AppSettings>(key: K, value: AppSettings[K]) => void;
}

export const StorageSection: React.FC<StorageSectionProps> = ({
  downloadDir,
  portableDir,
  sharedDir,
  onUpdateSetting,
}) => {
  const { t } = useTranslation();
  const [showCustomDirs, setShowCustomDirs] = useState(false);
  const {
    entries: customDirs,
    error: customDirError,
    isSaving: isSavingCustomDirs,
    addViaPicker,
    remove: removeCustomDir,
  } = useCustomScanDirs();

  const handleAddCustomDir = async () => {
    const result = await addViaPicker(t('custom_scan_dirs.select'));
    if (result !== null) {
      setShowCustomDirs(true);
    }
  };

  return (
    <>
      <DirectoryRow
        title={t('settings.download_dir')}
        value={downloadDir}
        fallback="~/Downloads"
        pickerTitle={t('settings.select_download_dir')}
        onChange={(value) => onUpdateSetting('download_dir', value)}
      />
      <DirectoryRow
        title={t('settings.portable_dir')}
        value={portableDir}
        fallback={'%LOCALAPPDATA%\\Programs\\yezi-apps'}
        pickerTitle={t('settings.select_portable_dir')}
        onChange={(value) => onUpdateSetting('portable_dir', value)}
      />
      <DirectoryRow
        title={t('settings.shared_dir')}
        value={sharedDir}
        fallback="~/.local/bin"
        pickerTitle={t('settings.select_shared_dir')}
        onChange={(value) => onUpdateSetting('shared_dir', value)}
      />

      <SettingsRow
        title={t('settings.custom_scan_dirs')}
        count={customDirs.length}
        status={customDirError && (
          <InlineNotice tone="error" role="alert">
            {customDirError}
          </InlineNotice>
        )}
        details={showCustomDirs && (
          customDirs.length === 0 ? (
            <span className="settings-row-note">{t('custom_scan_dirs.empty')}</span>
          ) : customDirs.map((entry) => (
            <div key={entry.path} className="settings-list-item">
              <span className="settings-list-path text-mono" title={entry.path}>{entry.path}</span>
              {!entry.exists && <span className="status-tag">{t('custom_scan_dirs.missing')}</span>}
              <SettingsIconButton
                label={`${t('custom_scan_dirs.remove')} ${entry.path}`}
                title={t('custom_scan_dirs.remove')}
                onClick={() => void removeCustomDir(entry.path)}
                disabled={isSavingCustomDirs}
              >
                <Trash2 strokeWidth={1.5} />
              </SettingsIconButton>
            </div>
          ))
        )}
      >
        <SettingsIconButton
          label={t('custom_scan_dirs.add')}
          onClick={() => void handleAddCustomDir()}
          disabled={isSavingCustomDirs}
        >
          <FolderPlus strokeWidth={1.5} />
        </SettingsIconButton>
        <SettingsDisclosure open={showCustomDirs} onToggle={() => setShowCustomDirs((prev) => !prev)} />
      </SettingsRow>

      <UninstallHistoryRow />
    </>
  );
};
