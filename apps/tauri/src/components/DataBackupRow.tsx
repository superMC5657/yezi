import React, { useRef, useState } from 'react';
import {
  FileJson,
  FileOutput,
  FileInput,
  FileArchive,
  FolderOpen,
  RotateCcw,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { TFunction } from 'i18next';
import { tauriApi } from '../services/api';
import { InlineNotice } from './InlineNotice';
import { type FeedbackEntry, useFeedbackState } from './useFeedbackState';

const pad2 = (n: number) => String(n).padStart(2, '0');

function formatLocalStamp(date: Date = new Date()): string {
  return (
    `${date.getFullYear()}${pad2(date.getMonth() + 1)}${pad2(date.getDate())}` +
    `-${pad2(date.getHours())}${pad2(date.getMinutes())}${pad2(date.getSeconds())}`
  );
}

export async function exportInstalledAppsBackup(t: TFunction): Promise<string | null> {
  const raw = await tauriApi.installedInventoryJson();
  if (!raw) throw new Error(t('backup.apps_empty'));
  const fileName = `yezi-installed-backup-${formatLocalStamp()}.json`;
  const path = await tauriApi.exportBackupFile(fileName, raw);
  if (!path) return null;
  return t('backup.apps_export_success', { path });
}

export async function exportUserDataBackup(t: TFunction): Promise<string | null> {
  const result = await tauriApi.exportBackupTo(`yezi-backup-${formatLocalStamp()}.json`);
  if (!result) return null;
  return t('backup.export_success', { fav: result.favorites, watch: result.watched, path: result.path });
}

async function importUserDataBackup(file: File, t: TFunction): Promise<FeedbackEntry> {
  const counts = await tauriApi.importUserData(await file.text());
  const {
    custom_apps_restored: restored = 0,
    custom_apps_skipped: skipped = 0,
    custom_apps_failed: failed = 0,
    custom_apps_invalid: invalid = false,
  } = counts;
  if (restored > 0) {
    window.dispatchEvent(new CustomEvent('yezi:custom-apps-changed'));
  }
  window.dispatchEvent(new CustomEvent('yezi:data-imported'));

  const partial = invalid || skipped > 0 || failed > 0;
  let text = t(partial ? 'backup.import_partial' : 'backup.import_success', {
    fav: counts.favorites_added,
    watch: counts.watched_added,
    settings: counts.settings_applied ? t('backup.settings_applied') : t('backup.settings_unchanged'),
  });
  if (invalid) {
    text += t('backup.custom_invalid');
  } else if (partial) {
    text += t('backup.custom_partial', { restored, skipped, failed });
  } else if (restored > 0) {
    text += t('backup.custom_suffix', { restored, total: restored });
  }
  return { text, tone: partial ? 'warning' : 'success' };
}

export async function exportDiagnosticLogs(t: TFunction): Promise<string | null> {
  const path = await tauriApi.exportLogBundle();
  if (!path) return null;
  return t('zlog.export_success', { path });
}

async function openDiagnosticLogFolder(): Promise<void> {
  const dir = await tauriApi.getLogDir();
  await tauriApi.openFolder(dir);
}

type BusyAction = 'apps_export' | 'backup_export' | 'backup_import' | 'log_export';
type FailI18nKey = 'backup.export_failed' | 'backup.import_failed' | 'zlog.export_failed';

interface DataBackupRowProps {
  installedCount?: number;
}

/** 导出与备份操作行：承载应用列表导出、用户数据导入导出及诊断日志入口。 */
export const DataBackupRow: React.FC<DataBackupRowProps> = ({ installedCount = 0 }) => {
  const { t } = useTranslation();
  const [busyAction, setBusyAction] = useState<BusyAction | null>(null);
  const { feedback, show, showSuccess, showError } = useFeedbackState({ successDurationMs: 5000 });
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const runAction = async (
    key: BusyAction,
    task: () => Promise<string | FeedbackEntry | null>,
    failKey: FailI18nKey,
    cleanup?: () => void,
  ) => {
    if (busyAction !== null) return;
    setBusyAction(key);
    try {
      const msg = await task();
      if (typeof msg === 'string') {
        showSuccess(msg);
      } else if (msg) {
        show(msg.text, msg.tone);
      } else if (key === 'backup_export') {
        show(t('backup.export_cancelled'), 'info');
      }
    } catch (e) {
      showError(t(failKey, { error: String(e) }));
    } finally {
      setBusyAction(null);
      cleanup?.();
    }
  };

  const handleOpenLogDir = async () => {
    try {
      await openDiagnosticLogFolder();
    } catch (e) {
      showError(t('zlog.open_failed', { error: String(e) }));
    }
  };

  return (
    <div
      className="settings-row"
      data-testid="data-export-unified-row"
      style={{ flexDirection: 'column', alignItems: 'stretch', gap: '8px' }}
    >
      <div
        style={{
          display: 'flex',
          justifyContent: 'space-between',
          alignItems: 'center',
          flexWrap: 'wrap',
          gap: '8px',
        }}
      >
        <span style={{ fontWeight: 510, whiteSpace: 'nowrap' }}>
          {t('settings.export_and_backup_title')}
        </span>

        <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px', alignItems: 'center', justifyContent: 'flex-end' }}>
          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={() => void runAction('apps_export', () => exportInstalledAppsBackup(t), 'backup.export_failed')}
            disabled={installedCount === 0 || busyAction !== null}
          >
            {busyAction === 'apps_export' ? (
              <RotateCcw size={13} strokeWidth={1.5} className="icon-spin" />
            ) : (
              <FileJson size={13} strokeWidth={1.5} />
            )}
            <span>{t('settings.export_apps')}</span>
          </button>

          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={() => void runAction('backup_export', () => exportUserDataBackup(t), 'backup.export_failed')}
            disabled={busyAction !== null}
          >
            {busyAction === 'backup_export' ? (
              <RotateCcw size={13} strokeWidth={1.5} className="icon-spin" />
            ) : (
              <FileOutput size={13} strokeWidth={1.5} />
            )}
            <span>
              {busyAction === 'backup_export' ? t('backup.exporting') : t('settings.export_user_data')}
            </span>
          </button>

          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={() => fileInputRef.current?.click()}
            disabled={busyAction !== null}
          >
            {busyAction === 'backup_import' ? (
              <RotateCcw size={13} strokeWidth={1.5} className="icon-spin" />
            ) : (
              <FileInput size={13} strokeWidth={1.5} />
            )}
            <span>
              {busyAction === 'backup_import' ? t('backup.importing') : t('settings.import_user_data')}
            </span>
          </button>

          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={() => void runAction('log_export', () => exportDiagnosticLogs(t), 'zlog.export_failed')}
            disabled={busyAction !== null}
          >
            {busyAction === 'log_export' ? (
              <RotateCcw size={13} strokeWidth={1.5} className="icon-spin" />
            ) : (
              <FileArchive size={13} strokeWidth={1.5} />
            )}
            <span>{busyAction === 'log_export' ? t('zlog.exporting') : t('zlog.export')}</span>
          </button>

          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={() => void handleOpenLogDir()}
            disabled={busyAction !== null}
          >
            <FolderOpen size={13} strokeWidth={1.5} />
            <span>{t('zlog.open_folder')}</span>
          </button>

          <input
            ref={fileInputRef}
            type="file"
            accept="application/json,.json"
            style={{ display: 'none' }}
            onChange={(e) => {
              const f = e.target.files?.[0];
              if (f) {
                void runAction(
                  'backup_import',
                  () => importUserDataBackup(f, t),
                  'backup.import_failed',
                  () => {
                    if (fileInputRef.current) fileInputRef.current.value = '';
                  },
                );
              }
            }}
          />
        </div>
      </div>

      {feedback && (
        <InlineNotice
          tone={feedback.tone}
          role={feedback.tone === 'error' ? 'alert' : 'status'}
        >
          {feedback.text}
        </InlineNotice>
      )}
    </div>
  );
};
