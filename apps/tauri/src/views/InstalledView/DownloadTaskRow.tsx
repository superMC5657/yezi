import React from 'react';
import { useTranslation } from 'react-i18next';
import { AlertTriangle, CheckCircle2, FolderOpen, RotateCcw, X } from 'lucide-react';
import type { AppSummary, DownloadTaskItem } from '../../types';
import { cancellationLabel } from '../../utils/downloadFeedback';
import { DownloadProgressBar } from '../../components/DownloadProgressBar';
import { AppIconFrame } from '../../components/AppIconFrame';
import { formatBytes, resolveAppIconInfo } from '../../utils/appHelper';
import { useDownloadTask, type DownloadTasksStore } from '../../services/downloadTasksStore';
import { rowClickHandler } from '../manage/rowClick';

interface DownloadTaskRowProps {
  task: DownloadTaskItem;
  store?: DownloadTasksStore;
  catalogById: ReadonlyMap<string, AppSummary>;
  onOpenDetail?: (id: string) => void;
  onCancel?: (id: string) => void;
  onRetry?: (task: DownloadTaskItem) => void;
  onRecheck?: () => void;
  onDismiss?: (id: string) => void;
  onRevealFile?: (path: string) => void;
}

const MODE_LABEL_KEY = {
  install: 'installed.download_mode_install',
  update: 'installed.download_mode_update',
  download_only: 'installed.download_mode_only',
} as const;

export const DownloadTaskRow = React.memo(function DownloadTaskRow({
  task: snapshot,
  store,
  catalogById,
  onOpenDetail,
  onCancel,
  onRetry,
  onRecheck,
  onDismiss,
  onRevealFile,
}: DownloadTaskRowProps) {
  const task = useDownloadTask(store, snapshot.appId) ?? snapshot;
  const { t } = useTranslation();
  const iconInfo = resolveAppIconInfo(task.rawAppId, catalogById, task.icon);
  const isDownloading = task.status === 'downloading' && !task.isTampered;
  const isInstalling = task.status === 'installing';
  const isCompleted = task.status === 'completed';
  const isCancelled = task.status === 'cancelled';
  const pendingLabel = task.status === 'restart_required' ? t('uninstall_review.restart_required')
    : task.status === 'install_needs_verification' ? t('uninstall_review.install_needs_verification') : undefined;
  const isError = task.status === 'error' || task.isTampered;

  const progressSummary = isDownloading
    ? task.isCancelling
      ? t('installed.download_status_cancelling')
      : task.fileVerdict === 'verified'
        ? t('detail.install.hash_verified')
        : task.fileVerdict === 'completed_unverified'
        ? t(task.mode === 'download_only' ? 'detail.install.download_complete_saved' : 'detail.install.download_ready_install')
        : task.isVerifying
        ? t('installed.download_status_verifying')
        : task.totalBytes > 0
        ? `${formatBytes(task.downloadedBytes)} / ${formatBytes(task.totalBytes)} · ${(task.speedBytesPerSec / 1024 / 1024).toFixed(1)} MB/s`
        : task.downloadedBytes > 0
          ? `${formatBytes(task.downloadedBytes)} · ${(task.speedBytesPerSec / 1024 / 1024).toFixed(1)} MB/s`
          : task.message || t('installed.download_status_preparing')
    : isInstalling
      ? t('installed.download_status_installing')
      : isCompleted
        ? t('installed.download_status_completed')
        : isCancelled
          ? (task.cancellationStage ? t(cancellationLabel[task.cancellationStage]) : t('installed.download_status_cancelled'))
          : pendingLabel ?? (task.message || t('installed.download_status_failed'));

  return (
    <div className="installed-list-row manage-row">
      <div
        className={`manage-row-main ${onOpenDetail ? 'is-clickable' : ''}`.trim()}
        onClick={rowClickHandler(onOpenDetail ? () => onOpenDetail(task.rawAppId) : undefined)}
      >
        <div className="manage-identity">
          <AppIconFrame
            size="md"
            icon={iconInfo.icon}
            name={task.appName}
            appId={task.rawAppId}
            onClick={onOpenDetail ? () => onOpenDetail(task.rawAppId) : undefined}
            title={onOpenDetail ? t('app.view_details') : undefined}
          />

          <div className="manage-identity-text" style={{ flex: 1, minWidth: 0 }}>
            <div className="manage-title-line">
              <span
                className={`manage-app-name ${onOpenDetail ? 'is-clickable' : ''}`.trim()}
                title={onOpenDetail ? t('app.view_details') : undefined}
                role={onOpenDetail ? 'button' : undefined}
                tabIndex={onOpenDetail ? 0 : undefined}
                onClick={rowClickHandler(onOpenDetail ? () => onOpenDetail(task.rawAppId) : undefined)}
                onKeyDown={onOpenDetail ? (event) => {
                  if (event.key === 'Enter' || event.key === ' ') {
                    event.preventDefault();
                    onOpenDetail(task.rawAppId);
                  }
                } : undefined}
              >
                {task.appName}
              </span>
              <span className="manage-micro-tag is-method">{t(MODE_LABEL_KEY[task.mode])}</span>
              {task.assetName && (
                <span
                  style={{
                    fontSize: 'var(--font-xs)',
                    color: 'var(--text-tertiary)',
                    overflow: 'hidden',
                    textOverflow: 'ellipsis',
                    whiteSpace: 'nowrap',
                  }}
                  title={task.assetName}
                >
                  {task.assetName}
                </span>
              )}
            </div>

            <div className="manage-meta-line" style={{ flexDirection: 'column', alignItems: 'stretch', gap: '4px' }}>
              <div className={`download-task-status${isError ? ' is-error' : ''}`}>
                {isDownloading && <RotateCcw size={11} strokeWidth={1.5} className="icon-spin" aria-hidden="true" />}
                {isInstalling && <RotateCcw size={11} strokeWidth={1.5} className="icon-spin" aria-hidden="true" />}
                {isCompleted && <CheckCircle2 size={11} strokeWidth={1.5} className="download-task-status-icon-success" aria-hidden="true" />}
                {isError && <AlertTriangle size={11} strokeWidth={1.5} aria-hidden="true" />}
                <span title={progressSummary} role={isError ? 'alert' : undefined} style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                  {progressSummary}
                </span>
              </div>
              {(isDownloading || isInstalling) && (
                <DownloadProgressBar
                  downloaded={task.downloadedBytes}
                  total={task.totalBytes}
                  transferComplete={isInstalling || Boolean(task.fileVerdict || (task.isVerifying && task.totalBytes))}
                  label={t('detail.install.download') + ' ' + task.appName}
                  style={{ marginTop: 0, maxWidth: '360px' }}
                />
              )}
            </div>
          </div>
        </div>

        <div className="manage-row-actions" data-row-click-ignore>
          <div className="installed-actions-group">
            {isDownloading && onCancel && (
              <button
                type="button"
                className="btn-fluent btn-compact btn-secondary"
                disabled={task.isCancelling}
                onClick={() => onCancel(task.rawAppId)}
                title={t('installed.cancel_download_tooltip')}
              >
                {task.isCancelling
                  ? t('installed.download_status_cancelling')
                  : t('installed.cancel_download')}
              </button>
            )}

            {isInstalling && (
              <button
                type="button"
                className="btn-fluent btn-compact btn-secondary"
                disabled
              >
                {t('installed.download_status_installing')}
              </button>
            )}

            {isCompleted && task.filePath && onRevealFile && (
              <button
                type="button"
                className="btn-fluent btn-compact btn-secondary"
                onClick={() => onRevealFile(task.filePath!)}
                title={t('detail.install.reveal_folder_title')}
              >
                <FolderOpen size={13} strokeWidth={1.5} />
                <span>{t('detail.install.open_folder')}</span>
              </button>
            )}

            {(task.status === 'install_needs_verification' || task.status === 'restart_required') && onRecheck && (
              <button
                type="button"
                className="btn-fluent btn-compact btn-secondary"
                onClick={() => onRecheck()}
              >
                <RotateCcw size={12} strokeWidth={1.5} />
                <span>{t('detail.install.recheck')}</span>
              </button>
            )}

            {!task.isTampered && (isCancelled || task.status === 'error') && onRetry && (
              <button
                type="button"
                className="btn-fluent btn-compact btn-secondary"
                onClick={() => onRetry(task)}
              >
                <RotateCcw size={12} strokeWidth={1.5} />
                <span>{t(task.packageFailure?.reason_code === 'dependency_details' ? 'installed.view_dependency_details' : 'installed.retry_download')}</span>
              </button>
            )}

            {task.status !== 'downloading' && !isInstalling && onDismiss && (
              <button
                type="button"
                className="btn-fluent btn-compact btn-ghost btn-icon-only"
                onClick={() => onDismiss(task.appId)}
                aria-label={t('installed.remove_download_record')}
                title={t('installed.remove_download_record')}
              >
                <X size={13} strokeWidth={1.5} />
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
});
