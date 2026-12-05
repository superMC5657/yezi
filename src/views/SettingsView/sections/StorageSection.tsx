import React, { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { AlertTriangle, ChevronDown, ChevronUp, FolderOpen, FolderPlus, Trash2 } from 'lucide-react';
import { CountBadge } from '../../../components/CountBadge';
import { tauriApi } from '../../../services/api';
import type { AppSettings } from '../../../types';
import { useCustomScanDirs } from '../../../app/hooks/useCustomScanDirs';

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
            value={portableDir || '%LOCALAPPDATA%\\Programs\\yezi-apps'}
            onChange={(e) => onUpdateSetting('portable_dir', e.target.value)}
            placeholder="%LOCALAPPDATA%\Programs\yezi-apps"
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

      <div
        className="settings-row"
        style={{ flexDirection: 'column', alignItems: 'stretch', gap: '10px' }}
      >
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            flexWrap: 'wrap',
            gap: '10px',
          }}
        >
          <div className="settings-row-info">
            <span style={{ fontWeight: 510 }}>{t('settings.custom_scan_dirs')}</span>
          </div>
          <div style={{ display: 'flex', gap: '8px', alignItems: 'center' }}>
            <button
              type="button"
              className="btn-fluent btn-fill btn-compact"
              aria-expanded={showCustomDirs}
              onClick={() => setShowCustomDirs((prev) => !prev)}
            >
              {showCustomDirs ? <ChevronUp size={13} strokeWidth={1.5} /> : <ChevronDown size={13} strokeWidth={1.5} />}
              <span>{showCustomDirs ? t('common.collapse') : t('common.expand')}</span>
              <CountBadge value={customDirs.length} hideZero />
            </button>
            <button
              type="button"
              className="btn-fluent btn-fill btn-compact"
              onClick={() => void handleAddCustomDir()}
              disabled={isSavingCustomDirs}
              style={{ flexShrink: 0 }}
            >
              <FolderPlus size={13} strokeWidth={1.5} />
              <span>{t('custom_scan_dirs.add')}</span>
            </button>
          </div>
        </div>

        {customDirError && (
          <div
            role="alert"
            style={{
              fontSize: 'var(--font-sm)',
              color: 'var(--status-danger)',
              display: 'flex',
              alignItems: 'center',
              gap: '6px',
            }}
          >
            <AlertTriangle size={13} strokeWidth={1.5} />
            <span>{customDirError}</span>
          </div>
        )}

        {showCustomDirs && (
          customDirs.length === 0 ? (
            <div style={{ fontSize: 'var(--font-sm)', color: 'var(--text-tertiary)' }}>
              {t('custom_scan_dirs.empty')}
            </div>
          ) : (
            <div style={{ display: 'flex', flexDirection: 'column', gap: '6px' }}>
              {customDirs.map((entry) => (
                <div
                  key={entry.path}
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'space-between',
                    gap: '10px',
                    padding: '6px 10px',
                    borderRadius: 'var(--radius-sm)',
                    border: '1px solid var(--border-subtle)',
                    background: 'var(--bg-acrylic)',
                  }}
                >
                  <div style={{ display: 'flex', alignItems: 'center', gap: '8px', minWidth: 0 }}>
                    <span
                      className="text-mono"
                      style={{
                        fontSize: 'var(--font-sm)',
                        color: 'var(--text-primary)',
                        overflow: 'hidden',
                        textOverflow: 'ellipsis',
                        whiteSpace: 'nowrap',
                      }}
                    >
                      {entry.path}
                    </span>
                    {!entry.exists && (
                      <span
                        className="status-tag"
                        style={{
                          fontSize: 'var(--font-xs)',
                          color: 'var(--text-tertiary)',
                          border: '1px solid var(--border-subtle)',
                          padding: '1px 6px',
                          borderRadius: 'var(--radius-xs)',
                          flexShrink: 0,
                        }}
                      >
                        {t('custom_scan_dirs.missing')}
                      </span>
                    )}
                  </div>
                  <button
                    type="button"
                    className="btn-fluent btn-compact"
                    onClick={() => void removeCustomDir(entry.path)}
                    disabled={isSavingCustomDirs}
                    aria-label={`${t('custom_scan_dirs.remove')} ${entry.path}`}
                    title={t('custom_scan_dirs.remove')}
                    style={{ flexShrink: 0 }}
                  >
                    <Trash2 size={12} strokeWidth={1.5} />
                  </button>
                </div>
              ))}
            </div>
          )
        )}
      </div>
    </>
  );
};
