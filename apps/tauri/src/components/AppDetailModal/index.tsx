import type { ReleaseTarget } from '../../types';
import { hasTauriBridge } from '../../services/tauriRuntime';
import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import '../../i18n';
import {
  AppDetailViewModel,
  DownloadAssetResult,
  DownloadTaskItem,
  InstallPlacement,
  OAuthUser,
  ReleaseAsset,
} from '../../types';
import { tauriApi } from '../../services/api';
import { cancellationStage, installErrorMessage, releaseChanged } from '../../services/api/installer';
import { normalizeId } from '../../services/normalizeId';
import { detectHostArch, detectHostOs, getAppDescription, getCategoryLabel, canInstallRelease, isPortableAssetKind, isProductAssetName, sortAssetsByRelevance } from '../../utils/appHelper';
import { Header, handleOpenExternal } from './Header';
import { InstallLocation } from './InstallLocation';
import { InstallActions } from './InstallActions';
import { AssetList } from './AssetList';
import { useDownloadTaskDetail, type DownloadTasksStore } from '../../services/downloadTasksStore';
import { ReadmeSection } from './ReadmeSection';
import { SimilarAppsSection } from './SimilarAppsSection';
import { ModalShell } from '../ModalShell';
import { installDetailSelection } from './detailSelection';

const isTauri = hasTauriBridge();

interface AppDetailModalProps {
  app: AppDetailViewModel;
  isInstalled: boolean;
  /** 已纳管。显式 `null` = managed 未加载（未知），透传 InstallActions 渲染中性占位。 */
  isManaged?: boolean | null;
  /** 由它自己更新的程序：不提供更新与卸载。 */
  isSelfManaged?: boolean;
  isExploreMode?: boolean;
  isFavorite?: boolean;
  isWatched?: boolean;
  isInstallingGlobal?: boolean;
  isUninstallingGlobal?: boolean;
  activeDownloadTask?: DownloadTaskItem | null;
  downloadTasksStore?: DownloadTasksStore;
  onDownloadAsset?: (id: string, assetName?: string, target?: ReleaseTarget) => Promise<DownloadAssetResult | undefined>;
  onCancelDownload?: (id: string) => Promise<void> | void;
  /** 加载中态（summary 为空且详情尚未落定）：loading-empty 展示骨架占位，已确认-empty 展示 Other。 */
  platformLoading: boolean;
  oauthUser?: OAuthUser | null;
  onClose: () => void;
  onObservedPackageUpdate?: (id: string, asset: string, choice: string, target?: ReleaseTarget) => Promise<unknown>;
  onUpdateAsset?: (id: string, assetName: string, expectedVersion?: string, target?: ReleaseTarget) => Promise<unknown>;
  onInstall: (id: string, assetName?: string, customInstallDir?: string, placement?: InstallPlacement, expectedInstallDir?: string, target?: ReleaseTarget) => Promise<any>;
  onLaunch: (id: string) => void;
  onPreviewUninstall?: (id: string) => Promise<void> | void;
  onToggleFavorite?: (id: string) => void;
  onToggleWatch?: (id: string) => void;
  onOpenDeveloperProfile?: (developer: string) => void;
  onOpenAccountSettings?: () => void;
  onRetry?: (id: string) => void;
  onRefresh?: (id: string) => void;
  /** Re-reads the installed list after an installer finished without a located app. */
  onRecheckInstall?: () => void;
  onOpenDetail?: (id: string) => void;
  /** 收录草稿已存在（详情顶栏移入收录按钮按下态）。 */
  isCustomExisting?: boolean;
  isMovingIn?: boolean;
  /** 移入收录：缺席时顶栏不渲染移入收录按钮。 */
  onMoveIn?: (app: AppDetailViewModel) => void;
}

export const AppDetailModal: React.FC<AppDetailModalProps> = ({
  app,
  isInstalled,
  isManaged = true,
  isSelfManaged = false,
  isExploreMode = false,
  isFavorite = false,
  isWatched = false,
  isInstallingGlobal = false,
  isUninstallingGlobal = false,
  activeDownloadTask: suppliedTask = null,
  downloadTasksStore,
  onDownloadAsset,
  onCancelDownload,
  platformLoading,
  oauthUser = null,
  onClose,
  onInstall,
  onUpdateAsset,
  onObservedPackageUpdate,
  onLaunch,
  onPreviewUninstall,
  onToggleFavorite,
  onToggleWatch,
  onOpenDeveloperProfile,
  onOpenAccountSettings,
  onRetry,
  onRefresh,
  onRecheckInstall,
  onOpenDetail,
  isCustomExisting = false,
  isMovingIn = false,
  onMoveIn,
}) => {
  const { t, i18n } = useTranslation();
  const displayName = app.name;
  const displayDesc = getAppDescription(app, i18n.language);
  const displayCategory = getCategoryLabel(app.category, app.category_name, t);

  const [showAllAssets, setShowAllAssets] = useState(false);
  const [selectedAssetName, setSelectedAssetName] = useState<string | null>(null);
  const [selectedPackage, setSelectedPackage] = useState<{ app: string; name: string; choice: string } | null>(null);
  const packageChoice = (asset: ReleaseAsset | undefined) => {
    const v = asset?.actions?.observed_package_choice;
    return v?.length === 32 ? 'appx-choice:' + v.map(b => b.toString(16).padStart(2, '0')).join('') : undefined;
  };
  const [progressReset, setProgressReset] = useState(0);
  const [installError, setInstallError] = useState<string | null>(null);
  const [locationAsset, setLocationAsset] = useState<{ name: string; revision: number }>();
  const [isInstalling, setIsInstalling] = useState(false);
  const [isDownloadingOnly, setIsDownloadingOnly] = useState(false);
  const [downloadedFile, setDownloadedFile] = useState<{ choice: number; result: DownloadAssetResult } | null>(null);
  const [isRevealingFolder, setIsRevealingFolder] = useState(false);
  const [resolvedTargetAlts, setResolvedTargetAlts] = useState<{ appId: string; items: string[] } | null>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (panelRef.current) return installDetailSelection(panelRef.current);
  }, [app.id]);
  const modalBodyRef = useRef<HTMLDivElement | null>(null);
  const currentAppIdRef = useRef(normalizeId(app.id));
  currentAppIdRef.current = normalizeId(app.id);
  const isMountedRef = useRef(true);
  const activeDownloadTask = useDownloadTaskDetail(downloadTasksStore, app.id) ?? suppliedTask;
  const isTaskDownloading = activeDownloadTask?.status === 'downloading';
  const isTaskInstalling = activeDownloadTask?.status === 'installing';
  const effectiveIsDownloadingOnly =
    isDownloadingOnly || Boolean(activeDownloadTask?.mode === 'download_only' && isTaskDownloading);
  const effectiveIsInstalling =
    isInstalling ||
    isInstallingGlobal ||
    Boolean(activeDownloadTask && activeDownloadTask.mode !== 'download_only' && (isTaskDownloading || isTaskInstalling));
  const effectiveIsBusy = effectiveIsInstalling || effectiveIsDownloadingOnly || Boolean(app.isRefreshing && app.release);
  const canCancelDownload = Boolean(onCancelDownload && isTaskDownloading && !activeDownloadTask?.isTampered);
  const isCancellingDownload = Boolean(activeDownloadTask?.isCancelling);
  const showInstallErrorForApp = useCallback(
    (reqAppId: string, message: string) => {
      if (!isMountedRef.current || currentAppIdRef.current !== reqAppId) return;
      setInstallError(message);
      if (message === t('detail.install.release_changed')) {
        setSelectedAssetName(null);
        setSelectedPackage(null);
        setLocationAsset(undefined);
        onRefresh?.(app.id);
      }
    },
    [app.id, onRefresh, t],
  );

  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    setLocationAsset(undefined);
    setShowAllAssets(false);
    setSelectedAssetName(null);
    setSelectedPackage(null);
    setInstallError(null);
    setIsInstalling(false);
    setDownloadedFile(null);
    setIsDownloadingOnly(false);
    setIsRevealingFolder(false);
    setResolvedTargetAlts(null);
    if (modalBodyRef.current) {
      modalBodyRef.current.scrollTop = 0;
    }
  }, [app.id]);

  const releaseKey = JSON.stringify(app.release_target);
  useEffect(() => {
    setSelectedAssetName(null);
    setSelectedPackage(null);
    setLocationAsset(undefined);
  }, [releaseKey]);
  const handleSelectSimilarApp = useCallback(
    (id: string) => {
      if (modalBodyRef.current) {
        modalBodyRef.current.scrollTop = 0;
      }
      onOpenDetail?.(id);
    },
    [onOpenDetail],
  );

  const handleTargetAlternatives = useCallback((appId: string, alts: string[]) => {
    setResolvedTargetAlts({ appId, items: alts });
  }, []);

  // 切换选用包时清空上一包的下载结果，避免“打开文件夹”指向旧文件
  useEffect(() => {
    setDownloadedFile(null);
  }, [selectedAssetName]);

  // 智能防抖防闪烁：若数据在 120ms 内极速返回（如命中 SQLite 缓存），不突兀显示大面积骨架屏跳变
  const [showSkeleton, setShowSkeleton] = useState(false);

  useEffect(() => {
    if (app.isLoading) {
      const timer = setTimeout(() => {
        setShowSkeleton(true);
      }, 120);
      return () => clearTimeout(timer);
    } else {
      setShowSkeleton(false);
    }
  }, [app.isLoading]);

  const currentOs = useMemo(() => detectHostOs(), []);
  const currentArch = useMemo(() => detectHostArch(), []);

  // 资产抽屉仅展示真实产物：过滤签名（.sig/.asc）、校验和与汇总文件、元数据（latest.json 等），
  // 并按宿主相关度（系统/架构/类型档位）降序，宿主最相关的排最前
  const releases = useMemo(() => {
    const assets = Array.isArray(app.releases) ? app.releases : [];
    const products = assets.filter((r) => isProductAssetName(r?.name));
    // The native facade publishes host order together with the local actions.
    // Demo and legacy snapshots do not carry that projection.
    return assets.every(asset => asset?.actions != null)
      ? products
      : sortAssetsByRelevance(products, currentOs, currentArch, app.repo);
  }, [app.releases, currentOs, currentArch, app.repo]);

  const hasNoReleases = !releases || releases.length === 0;
  const isAuthExpired = Boolean(oauthUser?.is_expired || app.isAuthExpired);

  const primaryAsset: ReleaseAsset | undefined = useMemo(() => {
    if (selectedAssetName) {
      return releases.find((r) => r.name === selectedAssetName);
    }
    // Prefer Core's projected default decision when present (native shell).
    if (releases.some((r) => typeof r.actions?.default_selected === 'boolean')) {
      return releases.find((r) => r.actions?.default_selected === true);
    }
    // Fallback for demo mode and unprojected test fixtures.
    const backendRecommended = releases.find(
      (r) => r.recommended === true && (r.os === currentOs || r.os === 'all')
    );
    if (backendRecommended) return backendRecommended;
    if (releases.some((r) => r.actions)) {
      const autoEligible = (r: ReleaseAsset) => !r.actions?.observed_package_choice;
      const direct = releases.find(
        (r) => autoEligible(r) && (r.actions?.install === 'available' || r.actions?.update === 'available')
      );
      if (direct) return direct;
      const inspectable = releases.find(
        (r) =>
          autoEligible(r) &&
          (r.os === currentOs || r.os === 'all') &&
          (r.actions?.install === 'requires_inspection' || r.actions?.update === 'requires_inspection')
      );
      if (inspectable) return inspectable;
      const hostDownload = releases.find(
        (r) => autoEligible(r) && (r.os === currentOs || r.os === 'all') && r.actions?.download === 'available'
      );
      if (hostDownload) return hostDownload;
      return releases.length === 1 && autoEligible(releases[0]) && releases[0].actions?.download === 'available'
        ? releases[0]
        : undefined;
    }


    // 1. 优先：宿主系统与 CPU 架构精准完全一致 (例如 x86_64 宿主必须精准匹配 x86_64，绝不混入 32 位包)
    const exactArchMatch = releases.find(
      (r) => (r.os === currentOs || r.os === 'all') && r.arch === currentArch
    );
    if (exactArchMatch) return exactArchMatch;

    // 2. 次优：通用架构 (universal)
    const universalMatch = releases.find(
      (r) => (r.os === currentOs || r.os === 'all') && r.arch === 'universal'
    );
    if (universalMatch) return universalMatch;

    // 3. 兜底：x86_64 宿主可运行 32 位 x86 程序
    if (currentArch === 'x86_64') {
      const x86Match = releases.find(
        (r) => (r.os === currentOs || r.os === 'all') && r.arch === 'x86'
      );
      if (x86Match) return x86Match;
    }

    // 4. 兜底匹配同系统任意架构（仅在前三档均未命中时回退）
    const osMatch = releases.find((r) => r.os === currentOs || r.os === 'all');
    if (osMatch) return osMatch;

    return releases[0];
  }, [releases, selectedAssetName, currentOs, currentArch]);

  // A refresh can change the default, URL, digest, or capability without changing
  // the app ID. A previous command may finish, but must not populate this choice.
  const choiceKey = useMemo(() => JSON.stringify([
    app.id, app.release_target, app.latest_version, primaryAsset?.upstream_id, selectedAssetName, primaryAsset?.name, primaryAsset?.download_url,
    primaryAsset?.size_bytes, primaryAsset?.sha256, primaryAsset?.actions,
  ]), [app.id, app.release_target, app.latest_version, primaryAsset, selectedAssetName]);
  const currentChoiceRef = useRef({ key: choiceKey, revision: 0 });
  if (currentChoiceRef.current.key !== choiceKey) {
    currentChoiceRef.current = { key: choiceKey, revision: currentChoiceRef.current.revision + 1 };
  }
  const choiceRevision = currentChoiceRef.current.revision;
  const originInput = useMemo(() =>
    app.latest_version && primaryAsset?.upstream_id && /^[1-9][0-9]*$/.test(primaryAsset.upstream_id) && primaryAsset.download_url
      ? JSON.stringify([app.latest_version, primaryAsset.upstream_id, primaryAsset.name, primaryAsset.download_url, String(primaryAsset.size_bytes), primaryAsset.sha256?.trim().toLowerCase() ?? ''])
      : null,
    [app.latest_version, primaryAsset],
  );
  const [origin, setOrigin] = useState<{ input:string; token:string } | null>(null);
  useEffect(() => {
    if (!originInput || !globalThis.crypto?.subtle) return;
    let active = true;
    void globalThis.crypto.subtle.digest('SHA-256', new TextEncoder().encode(originInput)).then(hash => {
      if (active) setOrigin({ input:originInput, token:[...new Uint8Array(hash)].map(b=> b.toString(16).padStart(2,'0')).join('') });
    }).catch(() => {});
    return () => { active=false; };
  }, [originInput]);
  const currentOrigin = origin?.input === originInput ? origin?.token : undefined;
  const receipt = downloadedFile?.choice === choiceRevision ? downloadedFile.result
    : primaryAsset && activeDownloadTask?.mode === 'download_only' && activeDownloadTask.status === 'completed'
      && primaryAsset.name === (activeDownloadTask.requestedAsset ?? activeDownloadTask.assetName)
        ? activeDownloadTask.downloadResult : null;
  // Strong content evidence works for older signed receipts. A bare filename,
  // a local file path, or two absent digests are not an unsigned source match.
  const declared = primaryAsset?.sha256?.trim();
  const sameSource = Boolean(receipt?.source_token && receipt.source_token === currentOrigin);
  const sameContent = Boolean(declared && /^[0-9a-f]{64}$/i.test(declared) && receipt?.verified && receipt.sha256.toLowerCase() === declared.toLowerCase());
  const effectiveDownloadedFile = receipt && (declared ? sameContent : sameSource)
    ? receipt : null;
  useEffect(() => { setInstallError(null); }, [choiceKey]);

  // 主按钮分流：宿主原生可装（Windows 下 msi/exe/便携 zip，本平台 tar.gz）走安装，其余走应用内仅下载（进度条 + 落盘，不调用安装）
  // tar 类便携包额外传入资产 os 做本平台门控：跨平台 tar 返回 false => 只显示下载按钮
  const canInstallPrimary = Boolean(primaryAsset && canInstallRelease(primaryAsset, currentOs));

  // 应用内仅下载：复用全局下载状态与进度事件，完成后保留文件路径供“打开所在文件夹”
  const handleDownloadPrimary = async () => {
    if (!primaryAsset || effectiveIsDownloadingOnly) return;
    // 浏览器预览无 Tauri 下载通道，回退到系统浏览器直链
    if (!isTauri) {
      tauriApi.openUrl(primaryAsset.download_url);
      return;
    }
    const reqAppId = normalizeId(app.id);
    const rawAppId = app.id;
    const assetName = primaryAsset.name;
    setInstallError(null);
    setDownloadedFile(null);
    setIsDownloadingOnly(true);
    try {
      const download = onDownloadAsset ?? tauriApi.downloadAsset;
      const res = app.release_target
        ? await download(rawAppId, assetName, app.release_target)
        : await download(rawAppId, assetName);
      if (!isMountedRef.current || currentAppIdRef.current !== reqAppId) return;
      if (res && currentChoiceRef.current.revision === choiceRevision) setDownloadedFile({ choice: choiceRevision, result: res });
    } catch (e) {
      if (currentChoiceRef.current.revision === choiceRevision && !cancellationStage(e)) {
        showInstallErrorForApp(reqAppId, releaseChanged(e) ? t('detail.install.release_changed') : installErrorMessage(e, t('install_confirm.unverified_source')));
      }
    } finally {
      if (isMountedRef.current && currentAppIdRef.current === reqAppId) {
        setIsDownloadingOnly(false);
      }
    }
  };

  const handleRevealDownload = async () => {
    if (!effectiveDownloadedFile || isRevealingFolder || !isTauri) return;
    const reqAppId = normalizeId(app.id);
    const filePath = effectiveDownloadedFile.file_path;
    setIsRevealingFolder(true);
    try {
      await tauriApi.showFileInFolder(filePath);
    } catch (e) {
      showInstallErrorForApp(reqAppId, e instanceof Error ? e.message : String(e));
    } finally {
      if (isMountedRef.current && currentAppIdRef.current === reqAppId) {
        setIsRevealingFolder(false);
      }
    }
  };

  const canUpdateHere = isInstalled && isManaged && !isSelfManaged;
  const selectedPackageChoice = canUpdateHere && primaryAsset &&
    selectedPackage?.app === app.id && selectedPackage.name === primaryAsset.name &&
    selectedPackage.choice === packageChoice(primaryAsset) && !app.isLoading
    ? selectedPackage.choice : undefined;
  const explicitUpdateAsset = canUpdateHere && !app.isLoading &&
    selectedAssetName && primaryAsset && primaryAsset.name === selectedAssetName &&
    !primaryAsset.actions?.observed_package_choice &&
    (primaryAsset.actions
      ? (primaryAsset.actions.update === 'available'
          || primaryAsset.actions.update === 'requires_inspection'
          || primaryAsset.actions.install === 'available'
          || primaryAsset.actions.install === 'requires_inspection')
      : canInstallPrimary)
    ? primaryAsset
    : undefined;
  const requestSelectedPackageUpdate = selectedPackageChoice && onObservedPackageUpdate && primaryAsset
    ? async () => {
        if (currentChoiceRef.current.revision !== choiceRevision || effectiveIsBusy) return;
        setInstallError(null);
        try {
          setIsInstalling(true);
          if (app.release_target) await onObservedPackageUpdate(app.id, primaryAsset.name, selectedPackageChoice, app.release_target);
          else await onObservedPackageUpdate(app.id, primaryAsset.name, selectedPackageChoice);
        } catch (e) {
          if (currentChoiceRef.current.revision === choiceRevision && !cancellationStage(e)) {
            showInstallErrorForApp(normalizeId(app.id), releaseChanged(e) ? t('detail.install.release_changed') : installErrorMessage(e, t('install_confirm.unverified_source')));
          }
        } finally {
          if (isMountedRef.current && currentAppIdRef.current === normalizeId(app.id)) setIsInstalling(false);
        }
      }
    : explicitUpdateAsset && onUpdateAsset
      ? async () => {
          if (currentChoiceRef.current.revision !== choiceRevision || effectiveIsBusy) return;
          setInstallError(null);
          try {
            setIsInstalling(true);
            if (app.release_target) await onUpdateAsset(app.id, explicitUpdateAsset.name, app.latest_version, app.release_target);
            else await onUpdateAsset(app.id, explicitUpdateAsset.name);
          } catch (e) {
            if (currentChoiceRef.current.revision === choiceRevision && !cancellationStage(e)) {
              showInstallErrorForApp(normalizeId(app.id), releaseChanged(e) ? t('detail.install.release_changed') : installErrorMessage(e, t('install_confirm.unverified_source')));
            }
          } finally {
            if (isMountedRef.current && currentAppIdRef.current === normalizeId(app.id)) setIsInstalling(false);
          }
        }
      : undefined;

  const portable = isPortableAssetKind(primaryAsset?.kind || '');
  const handleLaunchOrInstall = async (dir?: string, placement?: InstallPlacement, expectedInstallDir?: string) => {
    // 已纳管走启动；未纳管走安装通道。
    if (isInstalled && isManaged) {
      onLaunch(app.id);
      return;
    }

    const reqAppId = normalizeId(app.id);
    const rawAppId = app.id;
    if (!primaryAsset) return;
    // A recommendation is not a user selection. Default install/retry must
    // re-resolve the live release, as the homepage and installed list do.
    // Reviewed destination/entry choices stay bound to the displayed artifact.
    const assetName = selectedAssetName ?? (dir || placement ? primaryAsset.name : undefined);
    setInstallError(null);
    try {
      setIsInstalling(true);
      if (app.release_target) await onInstall(rawAppId, assetName, dir, placement, expectedInstallDir, app.release_target);
      else if (expectedInstallDir !== undefined) await onInstall(rawAppId, assetName, dir, placement, expectedInstallDir);
      else await onInstall(rawAppId, assetName, dir);
    } catch (e) {
      if (currentChoiceRef.current.revision === choiceRevision && !cancellationStage(e)) {
        showInstallErrorForApp(reqAppId, releaseChanged(e) ? t('detail.install.release_changed') : installErrorMessage(e, t('install_confirm.unverified_source')));
      }
    } finally {
      if (isMountedRef.current && currentAppIdRef.current === reqAppId) {
        setIsInstalling(false);
        setProgressReset((n) => n + 1);
      }
    }
  };

  return (
    <ModalShell detailAppId={app.id} panelRef={panelRef} panelClassName="app-detail-modal" onClose={onClose} ariaLabel={displayName}>
      <Header
        app={app}
        displayName={displayName}
        displayDesc={displayDesc}
        displayCategory={displayCategory}
        primaryAsset={primaryAsset}
        platformLoading={platformLoading}
        oauthUser={oauthUser}
        targetAlternatives={
          resolvedTargetAlts && normalizeId(resolvedTargetAlts.appId) === normalizeId(app.id)
            ? resolvedTargetAlts.items
            : undefined
        }
        isFavorite={isFavorite}
        isWatched={isWatched}
        onClose={onClose}
        onRefresh={onRefresh}
        onToggleFavorite={onToggleFavorite}
        onToggleWatch={onToggleWatch}
        isCustomExisting={isCustomExisting}
        isMovingIn={isMovingIn}
        onMoveIn={onMoveIn ? () => onMoveIn(app) : undefined}
        onOpenDeveloperProfile={onOpenDeveloperProfile}
      />

      <div className="modal-body" ref={modalBodyRef}>
        <InstallActions
          app={app}
          displayName={displayName}
          releases={releases}
          primaryAsset={primaryAsset}
          hasNoReleases={hasNoReleases}
          isAuthExpired={isAuthExpired}
          canInstallPrimary={canInstallPrimary}
          currentOs={currentOs}
          currentArch={currentArch}
          selectedAssetName={selectedAssetName}
          showSkeleton={showSkeleton}
          observeStandaloneProgress={!onDownloadAsset}
          progressReset={progressReset}
          suppliedTask={suppliedTask}
          downloadTasksStore={downloadTasksStore}
          installError={installError}
          showAllAssets={showAllAssets}
          onToggleShowAllAssets={() => setShowAllAssets((prev) => !prev)}
          isInstalled={isInstalled}
          isManaged={isManaged}
          isSelfManaged={isSelfManaged}
          isExploreMode={isExploreMode}
          isUninstallingGlobal={isUninstallingGlobal}
          downloadedFile={effectiveDownloadedFile}
          isRevealingFolder={isRevealingFolder}
          isDownloadingOnly={effectiveIsDownloadingOnly}
          effectiveIsInstalling={effectiveIsInstalling}
          effectiveIsBusy={effectiveIsBusy}
          canCancelDownload={canCancelDownload}
          isCancellingDownload={isCancellingDownload}
          onCancelDownload={onCancelDownload ? () => void onCancelDownload(app.id) : undefined}
          onLaunch={onLaunch}
          onSelectedPackageUpdate={requestSelectedPackageUpdate}
          onPreviewUninstall={isSelfManaged ? undefined : onPreviewUninstall}
          onOpenAccountSettings={onOpenAccountSettings}
          onClose={onClose}
          onRevealDownload={handleRevealDownload}
          onDownloadPrimary={handleDownloadPrimary}
          onRecheckInstall={onRecheckInstall}
          onAction={() => portable && primaryAsset ? setLocationAsset({ name: primaryAsset.name, revision: choiceRevision }) : void handleLaunchOrInstall()}
        />

        {/* 完整发布产物抽屉列表（按宿主相关度排序；列表区独立滚动最多展示 3 行，标题常驻） */}
        <AssetList
          showAllAssets={showAllAssets}
          releases={releases}
          primaryAsset={primaryAsset}
          observedSelection={selectedPackageChoice ? primaryAsset?.name : undefined}
          currentOs={currentOs}
          currentArch={currentArch}
          effectiveIsBusy={effectiveIsBusy}
          onSelectAsset={(name) => {
            setSelectedAssetName(name);
            const choice = packageChoice(releases.find(a => a.name === name));
            setSelectedPackage(choice ? { app: app.id, name, choice } : null);
          }}
          onOpenExternal={handleOpenExternal}
        />

        <ReadmeSection
          app={app}
          displayDesc={displayDesc}
          showSkeleton={showSkeleton}
          onRetry={onRetry}
        />

        <SimilarAppsSection
          app={app}
          onSelectApp={handleSelectSimilarApp}
          onTargetAlternatives={handleTargetAlternatives}
        />
      </div>
      {portable && locationAsset && locationAsset.revision === choiceRevision && primaryAsset && locationAsset.name === primaryAsset.name && !isInstalled && canInstallPrimary && (
        <InstallLocation key={locationAsset.revision} appId={app.id} asset={primaryAsset}
          close={() => setLocationAsset(undefined)}
          install={(dir, placement, expectedInstallDir) => {
            setLocationAsset(undefined);
            void handleLaunchOrInstall(dir, placement, expectedInstallDir);
          }} />
      )}
    </ModalShell>
  );
};
