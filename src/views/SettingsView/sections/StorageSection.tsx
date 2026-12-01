import React from 'react';
import { useTranslation } from 'react-i18next';
import { FolderOpen } from 'lucide-react';
import { tauriApi } from '../../../services/api';
import type { AppSettings } from '../../../types';

interface StorageSectionProps {
  downloadDir: string;
  portableDir: string;
  onUpdateSetting: <K extends keyof AppSettings>(key: K, value: AppSettings[K]) => void;
}

export const StorageSection: React.FC<StorageSectionProps> = ({
  downloadDir,
  portableDir,
  onUpdateSetting,
}) => {
  const { t } = useTranslation();

  return (
    <>
      <div className="settings-row">
        <div className="settings-row-info">
          <span style={{ fontWeight: 510 }}>{t('settings.download_dir')}</span>
        </div>
        <div className="settings-input-group">
          <input
            type="text"
            className="settings-input"
            value={downloadDir || '~/Downloads'}
            onChange={(e) => onUpdateSetting('download_dir', e.target.value)}
            placeholder="~/Downloads"
          />
          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={async () => {
              try {
                const picked = await tauriApi.selectFolder(downloadDir, t('settings.select_download_dir'));
                if (picked) {
                  onUpdateSetting('download_dir', picked);
                }
              } catch {
                /* 用户取消了文件夹选择器 */
              }
            }}
          >
            <FolderOpen size={13} strokeWidth={1.5} />
            <span>{t('settings.browse')}</span>
          </button>
        </div>
      </div>

      <div className="settings-row">
        <div className="settings-row-info">
          <span style={{ fontWeight: 510 }}>{t('settings.portable_dir')}</span>
        </div>
        <div className="settings-input-group">
          <input
            type="text"
            className="settings-input"
            value={portableDir || '%LOCALAPPDATA%\\Programs\\z-store-apps'}
            onChange={(e) => onUpdateSetting('portable_dir', e.target.value)}
            placeholder="%LOCALAPPDATA%\Programs\z-store-apps"
          />
          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={async () => {
              try {
                const picked = await tauriApi.selectFolder(portableDir, t('settings.select_portable_dir'));
                if (picked) {
                  onUpdateSetting('portable_dir', picked);
                }
              } catch {
                /* 用户取消了文件夹选择器 */
              }
            }}
          >
            <FolderOpen size={13} strokeWidth={1.5} />
            <span>{t('settings.browse')}</span>
          </button>
        </div>
      </div>
    </>
  );
};
