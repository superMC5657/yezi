import React from 'react';
import { ToolOptions } from '../ToolOptions';
import { CountBadge } from '../CountBadge';
import {
  Terminal,
  RotateCcw,
  CheckCircle2,
  AlertTriangle,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AppDetailViewModel, DownloadAssetResult, DownloadProgressPayload, ReleaseAsset } from '../../types';
import { InlineNotice } from '../InlineNotice';
import { PLATFORM_META, PlatformId } from '../../lib/platformFilter';

const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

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
  downloadProgress: DownloadProgressPayload | null;
  installError: string | null;
  showAllAssets: boolean;
  onToggleShowAllAssets: () => void;
  isInstalled: boolean;
  isExploreMode: boolean;
  /** 已纳管。显式 `null` = managed 列表尚未加载（未知）：中性占位。 */
  isManaged: boolean | null;
  isUninstallingGlobal: boolean;
  downloadedFile: DownloadAssetResult | null;
  isRevealingFolder: boolean;
  isDownloadingOnly: boolean;
  effectiveIsInstalling: boolean;
  effectiveIsBusy: boolean;
  canCancelDownload?: boolean;
  isCancellingDownload?: boolean;
  onCancelDownload?: () => void;
  onLaunch: (id: string) => void;
  onPreviewUninstall?: (id: string) => Promise<void> | void;
  onOpenAccountSettings?: () => void;
  onClose: () => void;
  onRevealDownload: () => void;
  onDownloadPrimary: () => void;
  onLocation?: () => void;
  onAction: () => void;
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
  downloadProgress,
  installError,
  showAllAssets,
  onToggleShowAllAssets,
  isInstalled,
  isExploreMode,
  isManaged,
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
  onPreviewUninstall,
  onOpenAccountSettings,
  onClose,
  onRevealDownload,
  onDownloadPrimary,
  onLocation,
  onAction,
}) => {
  const { t } = useTranslation();
  const [toolsFor, setToolsFor] = React.useState<string>();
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
      : hasNoReleases && isAuthExpired
      ? t('detail.install.credentials_expired')
      : hasNoReleases
      ? t('detail.install.no_matching_asset')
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

        {downloadProgress && (
          <div style={{ marginTop: '8px' }}>
            <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: 'var(--font-sm)', color: 'var(--text-secondary)' }}>
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: '6px' }}>
                {downloadProgress.state === 'downloading' && (
                  <>
                    <RotateCcw size={12} className="icon-spin" style={{ color: 'var(--brand-primary)' }} />
                    <span>
                      {isCancellingDownload
                        ? t('detail.install.cancelling_download')
                        : downloadProgress.message || t('detail.install.downloading')}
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
                {downloadProgress.state === 'cancelled' && (
                  <span>{t('detail.install.download_cancelled')}</span>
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
                {downloadProgress.state === 'tampered' && (
                  <>
                    <AlertTriangle size={12} style={{ color: 'var(--status-danger)' }} />
                    <span>{t('detail.install.tamper_blocked')}</span>
                  </>
                )}
                {downloadProgress.state === 'error' && (
                  <>
                    <AlertTriangle size={12} style={{ color: 'var(--status-danger)' }} />
                    <span>{downloadProgress.message || t('detail.install.download_aborted')}</span>
                  </>
                )}
              </span>
              <span>
                {downloadProgress.state === 'error'
                  ? t('detail.install.aborted')
                  : downloadProgress.state === 'installing' || downloadProgress.state === 'verifying' || downloadProgress.state === 'cancelled'
                    ? ''
                    : `${(downloadProgress.speed_bytes_per_sec / 1024 / 1024).toFixed(1)} MB/s`}
              </span>
            </div>
            <div className="install-progress-bar-container">
              <div
                className={`install-progress-bar ${downloadProgress.state === 'error' ? 'install-progress-bar-error' : ''}`}
                style={{
                    width: downloadProgress.total_bytes
                      ? `${Math.min(100, (downloadProgress.downloaded_bytes / downloadProgress.total_bytes) * 100)}%`
                      : '75%',
                    backgroundColor: downloadProgress.state === 'error' ? 'var(--status-danger)' : undefined,
                  }}
                />
              </div>
              {downloadProgress.state === 'error' && downloadProgress.message && (
                <div style={{ fontSize: 'var(--font-xs)', color: 'var(--status-danger)', marginTop: '4px' }}>
                  {downloadProgress.message}
                </div>
              )}
            </div>
          )}

        {installError && !downloadProgress && (
          <div style={{ marginTop: '8px' }}>
            <InlineNotice tone="error" role="alert">
              {canInstallPrimary ? t('detail.install.install_error_prefix') : t('detail.install.download_error_prefix')}
              {installError}
            </InlineNotice>
          </div>
        )}
      </div>

      <div className="install-action-buttons">
        {releases && releases.length > 1 && (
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

            {!isUnknown && <button type="button"
              className="btn-fluent btn-compact btn-icon-only btn-ghost"
              disabled={isUninstallingGlobal || effectiveIsBusy} aria-haspopup="dialog"
              title={t('uninstall_review.tools')} aria-label={t('uninstall_review.tools')}
              onClick={() => setToolsFor(app.id)}>
              <Terminal size={14} aria-hidden="true" />
            </button>}
            {toolsFor === app.id && <ToolOptions id={app.id} name={app.name} close={() => setToolsFor(undefined)} />}

            {/* 卸载与主操作「启动」之间留分隔，避免误点相邻的危险按钮 */}
            {!isUnknown && onPreviewUninstall && (
              <span className="install-action-divider" aria-hidden="true" />
            )}

            {cancelDownloadBtn}

            <button
              type="button"
              className="btn-fluent btn-compact btn-primary"
              disabled={isUninstallingGlobal || isUnknown}
              onClick={() => onLaunch(app.id)}
              style={isUnknown ? { display: 'none' } : undefined}
            >
              {t('app.launch')}
            </button>
          </>
        ) : hasNoReleases && !app.isLoading ? (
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
              title={t('detail.install.no_matching_asset')}
              style={{ opacity: 0.6 }}
            >
              {t('detail.install.no_assets_available')}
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
            {onLocation && <button type="button" className="btn-fluent btn-secondary btn-compact"
              disabled={effectiveIsBusy} onClick={onLocation}>{t('uninstall_review.options')}</button>}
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
