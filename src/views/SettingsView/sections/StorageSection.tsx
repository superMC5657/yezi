import React, { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { AlertTriangle, FolderOpen, FolderPlus, Trash2 } from 'lucide-react';
import { tauriApi } from '../../../services/api';
import type { AppSettings, CustomScanDirEntry } from '../../../types';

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
  const [customDirs, setCustomDirs] = useState<CustomScanDirEntry[]>([]);
  const [customDirError, setCustomDirError] = useState<string | null>(null);
  const [isSavingCustomDirs, setIsSavingCustomDirs] = useState(false);

  useEffect(() => {
    let alive = true;
    void tauriApi
      .listCustomScanDirs()
      .then((entries) => {
        if (alive && Array.isArray(entries)) {
          setCustomDirs(entries);
        }
      })
      .catch(() => {
        /* 保持空列表 */
      });
    return () => {
      alive = false;
    };
  }, []);

  const handleAddCustomScanDir = async () => {
    setCustomDirError(null);
    let picked: string | null = null;
    try {
      picked = await tauriApi.selectFolder(undefined, t('settings.custom_scan_dirs_select'));
    } catch {
      return;
    }
    if (!picked) return;
    try {
      setIsSavingCustomDirs(true);
      const saved = await tauriApi.saveCustomScanDirs([...customDirs.map((d) => d.path), picked]);
      setCustomDirs(Array.isArray(saved) ? saved : []);
    } catch (err) {
      setCustomDirError(String(err));
    } finally {
      setIsSavingCustomDirs(false);
    }
  };

  const handleRemoveCustomScanDir = async (targetPath: string) => {
    setCustomDirError(null);
    try {
      setIsSavingCustomDirs(true);
      const saved = await tauriApi.saveCustomScanDirs(
        customDirs.filter((d) => d.path !== targetPath).map((d) => d.path),
      );
      setCustomDirs(Array.isArray(saved) ? saved : []);
    } catch (err) {
      setCustomDirError(String(err));
    } finally {
      setIsSavingCustomDirs(false);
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

      <div
        className="settings-row"
        style={{ flexDirection: 'column', alignItems: 'stretch', gap: '10px' }}
      >
        <div
          style={{
            display: 'flex',
            alignItems: 'flex-start',
            justifyContent: 'space-between',
            gap: '12px',
          }}
        >
          <div className="settings-row-info">
            <span style={{ fontWeight: 510 }}>{t('settings.custom_scan_dirs')}</span>
            <div className="settings-row-desc" style={{ marginTop: '2px' }}>
              {t('settings.custom_scan_dirs_desc')}
            </div>
          </div>
          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={() => void handleAddCustomScanDir()}
            disabled={isSavingCustomDirs}
            style={{ flexShrink: 0 }}
          >
            <FolderPlus size={13} strokeWidth={1.5} />
            <span>{t('settings.custom_scan_dirs_add')}</span>
          </button>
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

        {customDirs.length === 0 ? (
          <div style={{ fontSize: 'var(--font-sm)', color: 'var(--text-tertiary)' }}>
            {t('settings.custom_scan_dirs_empty')}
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
                      {t('settings.custom_scan_dirs_missing')}
                    </span>
                  )}
                </div>
                <button
                  type="button"
                  className="btn-fluent btn-compact"
                  onClick={() => void handleRemoveCustomScanDir(entry.path)}
                  disabled={isSavingCustomDirs}
                  aria-label={`${t('settings.custom_scan_dirs_remove')} ${entry.path}`}
                  title={t('settings.custom_scan_dirs_remove')}
                  style={{ flexShrink: 0 }}
                >
                  <Trash2 size={12} strokeWidth={1.5} />
                </button>
              </div>
            ))}
          </div>
        )}
      </div>
    </>
  );
};
