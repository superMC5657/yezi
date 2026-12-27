import { hasTauriBridge } from '../../services/tauriRuntime';
import React, { useEffect, useState } from 'react';
import { CountBadge } from '../CountBadge';
import { RotateCcw, CheckCircle2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AppDetailViewModel, DownloadAssetResult, DownloadProgressPayload, DownloadTaskItem, ReleaseAsset } from '../../types';
import { tauriApi } from '../../services/api';
import { normalizeId } from '../../services/normalizeId';
import { useDownloadTask, type DownloadTasksStore } from '../../services/downloadTasksStore';
import { cancellationLabel } from '../../utils/downloadFeedback';
import { DownloadProgressBar } from '../DownloadProgressBar';
import { formatBytes } from '../../utils/appHelper';
import { InlineNotice } from '../InlineNotice';
import { PLATFORM_META, PlatformId } from '../../lib/platformFilter';

const isTauri = hasTauriBridge();

interface InstallActionsProps {
  app: AppDetailViewModel;
  displayName: string;
  releases: ReleaseAsset[];
  primaryAsset?: ReleaseAsset;
  hasNoReleases: boolean;
  isAuthExpired: boolean;
  canInstallPrimary: boolean;
  currentOs: string;
  currentArch: string;
  selectedAssetName: string | null;
  showSkeleton: boolean;
  downloadProgress?: DownloadProgressPayload | null;
  observeStandaloneProgress?: boolean;
  progressReset?: number;
  suppliedTask?: DownloadTaskItem | null;
  downloadTasksStore?: DownloadTasksStore;
  installError: string | null;
  showAllAssets: boolean;
  onToggleShowAllAssets: () => void;
  isInstalled: boolean;
  isExploreMode: boolean;
  /** 已纳管。显式 `null` = managed 列表尚未加载（未知）：中性占位。 */
  isManaged: boolean | null;
  /** 由它自己更新的程序。 */
  isSelfManaged?: boolean;
  isUninstallingGlobal: boolean;
  downloadedFile: DownloadAssetResult | null;
  isRevealingFolder: boolean;
  isDownloadingOnly: boolean;
  effectiveIsInstalling: boolean;
  effectiveIsBusy: boolean;
  canCancelDownload?: boolean;
  isCancellingDownload?: boolean;
  onCancelDownload?: () => void;
  onSelectedPackageUpdate?: () => void;
  onLaunch: (id: string) => void;
  onPreviewUninstall?: (id: string) => Promise<void> | void;
  onOpenAccountSettings?: () => void;
  onClose: () => void;
  onRevealDownload: () => void;
  onDownloadPrimary: () => void;
  onAction: () => void;
  /** Re-reads the installed list so a finished installer can be found again. */
  onRecheckInstall?: () => void;
}

/** Standalone fallback: byte frames only invalidate this button subtree. */
function useStandaloneProgress(appId: string, enabled: boolean, progressReset: number) {
  const [downloadProgress, setDownloadProgress] = useState<DownloadProgressPayload | null>(null);
  useEffect(() => {
    setDownloadProgress(null);
    if (!enabled) return;
    let cleanup: (() => void) | undefined;
    let isMounted = true;
    let progressClearTimer: ReturnType<typeof setTimeout> | null = null;
    const expectedAppId = normalizeId(appId);
    tauriApi.onDownloadProgress((payload) => {
      if (!isMounted) return;
      // 任务隔离：仅消费归属当前应用的事件
      if (payload.task_id && normalizeId(payload.task_id) !== expectedAppId) {
        return;
      }
      if (progressClearTimer !== null) {
        clearTimeout(progressClearTimer);
        progressClearTimer = null;
      }
      setDownloadProgress(payload);
      if (payload.state === 'verified' || payload.state === 'completed_unverified') {
        progressClearTimer = setTimeout(() => {
          progressClearTimer = null;
          if (isMounted) setDownloadProgress(null);
        }, 3500);
      } else if (payload.state === 'error' || payload.state === 'tampered') {
        progressClearTimer = setTimeout(() => {
          progressClearTimer = null;
          if (isMounted) setDownloadProgress(null);
        }, 6000);
      }
    }).then((fn) => {
      if (!isMounted) {
        fn();
      } else {
        cleanup = fn;
      }
    }).catch(() => {});

    return () => {
      isMounted = false;
      if (progressClearTimer !== null) {
        clearTimeout(progressClearTimer);
      }
      if (cleanup) cleanup();
    };
  }, [appId, enabled]);

  useEffect(() => { setDownloadProgress(null); }, [progressReset]);
  return downloadProgress;
}

export const InstallActions: React.FC<InstallActionsProps> = ({
  app,
  displayName,
  releases,
  primaryAsset,
  hasNoReleases,
  isAuthExpired,
  canInstallPrimary,
  currentOs,
  currentArch,
  selectedAssetName,
  showSkeleton,
  downloadProgress: fallbackProgress = null,
  observeStandaloneProgress = false,
  progressReset = 0,
  suppliedTask,
  downloadTasksStore,
  installError,
  showAllAssets,
  onToggleShowAllAssets,
  isInstalled,
  isExploreMode,
  isManaged,
  isSelfManaged = false,
  isUninstallingGlobal,
  downloadedFile,
  isRevealingFolder,
  isDownloadingOnly,
  effectiveIsInstalling,
  effectiveIsBusy,
  canCancelDownload = false,
  isCancellingDownload = false,
  onCancelDownload,
  onLaunch,
  onSelectedPackageUpdate,
  onPreviewUninstall,
  onOpenAccountSettings,
  onClose,
  onRevealDownload,
  onDownloadPrimary,
  onAction,
  onRecheckInstall,
}) => {
  const { t } = useTranslation();
  const standaloneProgress = useStandaloneProgress(app.id, observeStandaloneProgress && !downloadTasksStore && !suppliedTask, progressReset);
  const task = useDownloadTask(downloadTasksStore, app.id) ?? suppliedTask;
  const downloadProgress: DownloadProgressPayload | null = task && task.status !== 'completed' ? {
    task_id: task.rawAppId,
    downloaded_bytes: task.downloadedBytes,
    total_bytes: task.totalBytes,
    speed_bytes_per_sec: task.speedBytesPerSec,
    state: task.isTampered ? 'tampered'
      : task.status === 'downloading' && task.fileVerdict
      ? task.fileVerdict : task.isVerifying ? 'verifying' : task.status,
    message: task.status === 'cancelled' && task.cancellationStage ? t(cancellationLabel[task.cancellationStage]) : task.message,
    file_name: task.assetName,
  } : standaloneProgress ?? fallbackProgress;
  // 已纳管绿已安装；未纳管走获取安装。
  // 三态：isManaged===null（未知）+ 已安装 = 未知，中性占位。
  const isUnknown = isInstalled && isManaged === null;
  // 资产 os 取值见 crates/yezi-assets/src/vocab.rs（DetectedOs）：windows / macos / linux / android / other / all。
  const osLabel = (os: string) =>
    os === 'all' ? t('detail.install.platform_all') : PLATFORM_META[os.toLowerCase() as PlatformId]?.label || os;
  // 标签描述的是这个包本身面向的平台；宿主无匹配包时回退到的是别的平台的包。
  const assetTarget = { os: osLabel(primaryAsset?.os || ''), arch: primaryAsset?.arch || '' };

  const statusLabel =
    app.isLoading && hasNoReleases
      ? t('detail.install.fetching_releases')
      : app.release && app.release.status !== 'available'
      ? t(`detail.install.${app.release.status}`)
      : hasNoReleases && isAuthExpired
      ? t('detail.install.credentials_expired')
      : !hasNoReleases && !primaryAsset && !isInstalled
      ? t('detail.install.choose_asset')
      : hasNoReleases
      ? t('detail.install.no_matching_asset')
      : isInstalled && isSelfManaged
      ? t('installed.self_managed_tooltip')
      : isInstalled
      ? isExploreMode
        ? t('detail.install.status_installed')
        : isUnknown
        ? t('detail.install.confirming_status')
        : t('detail.install.ready')
      : selectedAssetName
      ? canInstallPrimary
        ? t('detail.install.selected_package', assetTarget)
        : t('detail.install.selected_file_download_only', assetTarget)
      : canInstallPrimary
      ? t('detail.install.recommended_version', { os: osLabel(currentOs), arch: currentArch })
      : t('detail.install.download_version', assetTarget);
  const statusTitle = statusLabel;
  const statusText = statusLabel;
  const statusBadge = isUnknown ? 'unknown' : isInstalled && isManaged ? 'managed' : 'none';
  const renderBusyLabel = (label: string) => (
    <>
      <span className="spinner-icon" style={{ width: '12px', height: '12px', borderWidth: '2px' }} />
      <span>{label}</span>
    </>
  );

  const errorMessage = !downloadProgress
    ? installError
    : downloadProgress.state === 'error'
      ? downloadProgress.message?.trim() || installError || t('detail.install.download_aborted')
      : downloadProgress.state === 'tampered'
        ? downloadProgress.message?.trim() || t('detail.install.tamper_blocked')
        : null;
  const transferDetails = downloadProgress?.state === 'downloading' && !isCancellingDownload
    ? [
        !downloadProgress.total_bytes && downloadProgress.downloaded_bytes > 0 && formatBytes(downloadProgress.downloaded_bytes),
        downloadProgress.speed_bytes_per_sec > 0 && `${(downloadProgress.speed_bytes_per_sec / 1024 / 1024).toFixed(1)} MB/s`,
      ].filter(Boolean).join(' · ')
    : '';

  const cancelDownloadBtn = canCancelDownload && onCancelDownload ? (
    <button
      type="button"
      className="btn-fluent btn-compact btn-secondary"
      onClick={onCancelDownload}
      disabled={isCancellingDownload}
      title={t('detail.install.cancel_download_title')}
    >
      {isCancellingDownload
        ? t('detail.install.cancelling_download_btn')
        : t('detail.install.cancel_download')}
    </button>
  ) : null;

  const uninstallBtn = onPreviewUninstall ? (
    <button
      type="button"
      className="btn-fluent btn-compact btn-danger btn-tinted"
      aria-haspopup="dialog"
      onClick={() => onPreviewUninstall(app.id)}
      disabled={isUninstallingGlobal || effectiveIsBusy}
      title={t('detail.install.uninstall_title')}
    >
      {isUninstallingGlobal ? (
        t('detail.install.uninstalling')
      ) : (
        t('detail.install.uninstall_btn')
      )}
    </button>
  ) : null;

  return (
    <div className="install-action-bar">
      <div className="install-action-left">
        <div
          className="install-asset-label"
          data-badge={statusBadge}
          title={statusTitle}
        >
          {statusText}
        </div>
        <div
          className="install-asset-name"
          title={primaryAsset ? primaryAsset.name : t('detail.install.latest_package', { name: displayName })}
        >
          {app.isLoading && (!releases || releases.length === 0) && showSkeleton ? (
            <div className="skeleton-box" style={{ width: '240px', height: '18px', margin: '4px 0' }} />
          ) : primaryAsset ? (
            primaryAsset.name
          ) : (
            t('detail.install.latest_package', { name: displayName })
          )}
        </div>

        {errorMessage && (
          <div style={{ marginTop: '8px' }}>
            <InlineNotice tone="error" role="alert" selectableText>
              {!downloadProgress && t(canInstallPrimary ? 'detail.install.install_error_prefix' : 'detail.install.download_error_prefix')}
              {errorMessage}
            </InlineNotice>
          </div>
        )}

        {downloadProgress && !errorMessage && (
          <div style={{ marginTop: '8px' }}>
            <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: 'var(--font-sm)', color: 'var(--text-secondary)' }}>
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: '6px' }}>
                {downloadProgress.state === 'downloading' && (
                  <>
                    <RotateCcw size={12} className="icon-spin" style={{ color: 'var(--brand-primary)' }} />
                    <span>
                      {isCancellingDownload
                        ? t('detail.install.cancelling_download')
                        : downloadProgress.message || (downloadProgress.total_bytes || downloadProgress.downloaded_bytes
                          ? t('detail.install.downloading')
                          : t('installed.download_status_preparing'))}
                    </span>
                  </>
                )}
                {downloadProgress.state === 'verifying' && (
                  <>
                    <RotateCcw size={12} className="icon-spin" />
                    <span>{t(isCancellingDownload ? 'detail.install.cancelling_download' : 'installed.download_status_verifying')}</span>
                  </>
                )}
                {downloadProgress.state === 'installing' && (
                  <>
                    <RotateCcw size={12} className="icon-spin" style={{ color: 'var(--brand-primary)' }} />
                    <span>{downloadProgress.message || t('detail.install.installing')}</span>
                  </>
                )}
                {(downloadProgress.state === 'install_needs_verification' || downloadProgress.state === 'restart_required') && (
                  <span role="status">{t(`uninstall_review.${downloadProgress.state}`)}</span>
                )}
                {downloadProgress.state === 'install_needs_verification' && onRecheckInstall && (
                  <button type="button" className="btn-fluent btn-compact btn-secondary" onClick={onRecheckInstall}>
                    {t('detail.install.recheck')}
                  </button>
                )}
                {downloadProgress.state === 'cancelled' && (
                  <span>{downloadProgress.message || t('detail.install.download_cancelled')}</span>
                )}
                {downloadProgress.state === 'verified' && (
                  <>
                    <CheckCircle2 size={12} style={{ color: 'var(--status-success)' }} />
                    <span>{t('detail.install.hash_verified')}</span>
                  </>
                )}
                {downloadProgress.state === 'completed_unverified' && (
                  <>
                    <CheckCircle2 size={12} style={{ color: 'var(--status-success)' }} />
                    <span>{canInstallPrimary ? t('detail.install.download_ready_install') : t('detail.install.download_complete_saved')}</span>
                  </>
                )}
              </span>
              {transferDetails && <span>{transferDetails}</span>}
            </div>
            {downloadProgress.state !== 'cancelled' && downloadProgress.state !== 'install_needs_verification' && downloadProgress.state !== 'restart_required' && (
              <DownloadProgressBar
                downloaded={downloadProgress.downloaded_bytes}
                total={downloadProgress.total_bytes}
                transferComplete={downloadProgress.state !== 'downloading' && (downloadProgress.state !== 'verifying' || downloadProgress.total_bytes > 0)}
                label={t('detail.install.download') + ' ' + displayName}
              />
            )}
          </div>
        )}
      </div>

      <div className="install-action-buttons">
        {releases && (releases.length > 1 || (releases.length === 1 && (!primaryAsset || releases[0].actions?.observed_package_choice))) && (
          <button
            type="button"
            className="btn-fluent btn-compact btn-secondary"
            onClick={onToggleShowAllAssets}
            title={showAllAssets ? undefined : t('detail.install.all_assets_title')}
          >
            {showAllAssets ? (
              t('detail.install.collapse_assets')
            ) : (
              <>
                <span>{t('detail.install.all_assets')}</span>
                <CountBadge value={releases.length} />
              </>
            )}
          </button>
        )}

        {isInstalled ? (
          <>
            {!isExploreMode && isUnknown ? (
              // 未知态中性占位（单色骨架，不可交互）
              <button
                type="button"
                className="btn-fluent btn-compact btn-secondary"
                disabled
                data-badge="unknown"
                title={t('detail.install.confirming_status')}
                aria-label={t('detail.install.confirming_status')}
                style={{ opacity: 0.65, cursor: 'default' }}
              >
                <span
                  aria-hidden="true"
                  className="skeleton-box"
                  style={{ width: '32px', height: '10px', borderRadius: '3px', display: 'inline-block' }}
                />
              </button>
            ) : (
              uninstallBtn
            )}

            {/* 卸载与主操作「启动」之间留分隔，避免误点相邻的危险按钮 */}
            {!isUnknown && onPreviewUninstall && (
              <span className="install-action-divider" aria-hidden="true" />
            )}

            {cancelDownloadBtn}

            <button
              type="button"
              className="btn-fluent btn-compact btn-primary"
              disabled={isUninstallingGlobal || isUnknown || (Boolean(onSelectedPackageUpdate) && effectiveIsBusy)}
              onClick={() => onSelectedPackageUpdate ? onSelectedPackageUpdate() : onLaunch(app.id)}
              style={isUnknown ? { display: 'none' } : undefined}
            >
              {t(onSelectedPackageUpdate ? 'detail.install.update_selected_package' : 'app.launch')}
            </button>
          </>
        ) : !primaryAsset && !app.isLoading ? (
          isAuthExpired && onOpenAccountSettings ? (
            <button
              type="button"
              className="btn-fluent btn-compact btn-warning"
              onClick={() => {
                onClose();
                onOpenAccountSettings();
              }}
              title={t('detail.install.reauth_title')}
            >
              {t('detail.install.reauth_btn')}
            </button>
          ) : (
            <button
              type="button"
              className="btn-fluent btn-compact btn-secondary"
              disabled
              title={statusTitle}
              style={{ opacity: 0.6 }}
            >
              {app.release?.status === 'unavailable' || app.release?.status === 'empty'
                ? t('detail.install.install')
                : t(hasNoReleases ? 'detail.install.no_assets_available' : 'detail.install.choose_asset')}
            </button>
          )
        ) : !canInstallPrimary && primaryAsset ? (
          <>
            {cancelDownloadBtn}
            {downloadedFile && isTauri && (
              <button
                type="button"
                className="btn-fluent btn-compact btn-secondary"
                onClick={onRevealDownload}
                disabled={isRevealingFolder || isDownloadingOnly}
                title={t('detail.install.reveal_folder_title')}
              >
                {isRevealingFolder ? t('detail.install.opening_folder_btn') : t('detail.install.open_folder_btn')}
              </button>
            )}
            <button
              type="button"
              className="btn-fluent btn-compact btn-primary"
              onClick={onDownloadPrimary}
              disabled={effectiveIsBusy}
              title={downloadedFile ? t('detail.install.redownload_title') : t('detail.install.download_only_title')}
            >
              {isDownloadingOnly
                ? renderBusyLabel(t('detail.install.downloading_btn'))
                : downloadedFile
                  ? t('detail.install.redownload')
                  : t('detail.install.download')}
            </button>
          </>
        ) : (
          <>
            {cancelDownloadBtn}
            <button
              type="button"
              className="btn-fluent btn-compact btn-primary"
              onClick={onAction}
              disabled={effectiveIsBusy || Boolean(app.isLoading && hasNoReleases)}
              style={app.isLoading && hasNoReleases ? { opacity: 0.75 } : undefined}
            >
              {app.isLoading && hasNoReleases
                ? renderBusyLabel(t('detail.install.inspecting_version'))
                : effectiveIsInstalling
                  ? renderBusyLabel(t('detail.install.installing_btn'))
                  : t('detail.install.install')}
            </button>
          </>
        )}
      </div>
    </div>
  );
};
