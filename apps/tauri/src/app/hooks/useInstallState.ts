import type { ReleaseTarget } from '../../types';
import { useLatestCallback } from './mountCtx';
import { useMemo, useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import type { StartupSnapshot } from '../../services/api/settings';
import type { TFunction } from 'i18next';
import type {
  AppSummary,
  DownloadAssetResult,
  DownloadTaskItem,
  InstalledApp,
  InstallPlacement,
  ViewType,
} from '../../types';
import { isCancelledDownloadError, tauriApi } from '../../services/api';
import { useReviewQueue, reviewToken, revokeUnused, type UnverifiedInstallPrompt } from './useReviewQueue';
import { cancellationStage, releaseChanged, installErrorMessage, installPendingKind, integrityFailureMessage, isAlreadyCurrent, packageCommandReport, readInstallApproval } from '../../services/api/installer';
import { normalizeId } from '../../services/normalizeId';
import { invalidateDetailMemoryCache } from './useDetailCacheSync';
import { useDownloadTasks } from './useDownloadTasks';
import { cancellationLabel } from '../../utils/downloadFeedback';
import { visibleDetailAppId } from '../../components/useModalA11y';

function hasInlineFeedback(key: string) {
  return normalizeId(visibleDetailAppId() ?? '') === key;
}

export type BatchInstallOutcome = 'pending' | 'installed' | 'cancelled' | 'skipped';

export { isCancelledDownloadError };

interface UseInstallStateParams {
  startupSnapshot?: Promise<StartupSnapshot>;
  currentView: ViewType;
  apps: AppSummary[];
  /** 可选全量目录索引（小写规范 id → 摘要），用于补全下载任务展示名与图标。 */
  appsById?: ReadonlyMap<string, AppSummary>;
  showToast: (msg: string, type?: 'info' | 'success' | 'warning' | 'error') => void;
  t: TFunction;
  /** 卸载或取消管理成功后回调（入参为调用方传入的原始 id），供调用方清理该应用的残留更新项。 */
  onAppRemoved?: (id: string) => void;
  /** 安装或更新成功后回调（入参为调用方传入的原始 id），供调用方清理该应用的残留更新项。 */
  onAppInstalled?: (id: string, app: InstalledApp) => void;
  /** 手动探测版本成功后回调（入参为调用方传入的原始 id），供调用方按新版本重读更新快照。 */
  onVersionDetected?: (id: string) => void;
  onInventoryReady?: () => void;
  /** 由上层状态域持有的已装列表（`useMyAppsState` 与更新域共享同一份）；缺省用内部状态。 */
  installedState?: [InstalledApp[], Dispatch<SetStateAction<InstalledApp[]>>];
}

interface InstallRunOptions {
  fromDetail?: boolean;
  mode: 'install' | 'update';
  expectedVersion?: string;
  releaseTarget?: ReleaseTarget;
  expectedInstallDir?: string;
  assetName?: string;
  customInstallDir?: string;
  placement?: InstallPlacement;
  approval?: string;
  observedPackageChoice?: string;
  repairDetailsChoice?: string;
  batch?: boolean;
  onSuccessToast?: (installed: InstalledApp) => void;
  onError?: (errStr: string) => void;
  rethrowOnFailure?: boolean;
}

type InstallRunResult =
  | { status: 'installed'; app: InstalledApp }
  | { status: 'skipped' }
  | { status: 'unverified'; approval: string; assetFileName: string }
  | { status: 'cancelled' }
  | { status: 'pending' }
  | { status: 'failed' };

export function useInstallState({
  startupSnapshot,
  currentView,
  apps,
  appsById,
  showToast,
  t,
  onAppRemoved,
  onAppInstalled,
  onVersionDetected,
  onInventoryReady,
  installedState,
}: UseInstallStateParams) {
  const ownInstalledState = useState<InstalledApp[]>([]);
  const [installedApps, publishInstalled] = installedState ?? ownInstalledState;
  const inventorySeq = useRef(0);
  const inventoryWrites = useRef(0);
  const inflightLoadRef = useRef<Promise<InstalledApp[] | undefined> | null>(null);
  const latestLoadRef = useRef<Promise<InstalledApp[] | undefined> | null>(null);
  // 单项回执使在途盘点重读，不丢掉同一轮对其他应用的核实。
  const setInstalledApps = useCallback<Dispatch<SetStateAction<InstalledApp[]>>>((action) => {
    inventoryWrites.current += 1;
    publishInstalled(action);
  }, [publishInstalled]);
  const [installingAppIds, setInstallingAppIds] = useState<Set<string>>(new Set());
  const {
    head, queue, claim, replace, dismissReview, enqueueReview,
    unverifiedInstallPrompt, waitForUnverifiedConfirm, settleUnverifiedInstall, active: mounted,
  } = useReviewQueue();
  const pendingPreviews = useRef(new Set<string>());
  const latestApps = useRef(installedApps);
  latestApps.current = installedApps;
  const [uninstallingAppIds, setUninstallingAppIds] = useState<Set<string>>(new Set());
  // 已装列表初始加载错误（null = 无错误/未加载）：与空列表区分呈现，供 InstalledView 出重试
  const [installLoadError, setInstallLoadError] = useState<string | null>(null);
  const {
    downloadTasksStore,
    currentDownloadTask,
    beginDownloadTask,
    removeDownloadTask,
    markTaskCompleted,
    markTaskCancelled,
    markTaskError,
    observedIntegrityFailure,
    markTaskPending,
    handleCancelDownload,
    handleDismissDownloadTask,
    handleClearFinishedDownloads,
    handleRevealDownloadFile,
  } = useDownloadTasks({ apps, appsById, installedApps, showToast, t, startupSnapshot });

  // 安装集合经 ref 同步维护，回调引用稳定且同 tick 连续重试不读到陈旧集合
  const installingRef = useRef<Set<string>>(new Set());

  const addInstallingId = useCallback((id: string) => {
    const key = normalizeId(id);
    if (!key) return;
    if (!installingRef.current.has(key)) {
      const next = new Set(installingRef.current);
      next.add(key);
      installingRef.current = next;
    }
    setInstallingAppIds((prev) => {
      if (prev.has(key)) return prev;
      const next = new Set(prev);
      next.add(key);
      return next;
    });
  }, []);

  const removeInstallingId = useCallback((id: string) => {
    const key = normalizeId(id);
    if (!key) return;
    if (installingRef.current.has(key)) {
      const next = new Set(installingRef.current);
      next.delete(key);
      installingRef.current = next;
    }
    setInstallingAppIds((prev) => {
      if (!prev.has(key)) return prev;
      const next = new Set(prev);
      next.delete(key);
      return next;
    });
  }, []);

  const refreshLocalVersions = useLatestCallback(() => readInstalledApps(true));
  const executeInstallOrUpdate = useCallback(
    async (id: string, opts: InstallRunOptions): Promise<InstallRunResult> => {
      const key = normalizeId(id);
      if (!mounted.current || !key || installingRef.current.has(key)
        || (!opts.approval && queue.current[0] && 'prompt' in queue.current[0])) {
        return { status: 'skipped' };
      }
      if (pendingPreviews.current.has(key) || queue.current.some(item => normalizeId(item.id) === key)) {
        return { status: 'skipped' };
      }
      addInstallingId(key);
      let started = false;
      let bindingToken: string | undefined;
      try {
        if (opts.mode === 'update' && !opts.approval && !opts.observedPackageChoice && !opts.repairDetailsChoice) {
          const plan = await tauriApi.previewFileConsent(id, 'bind_file');
          if (plan) {
            const name = latestApps.current.find(app => normalizeId(app.app_id) === key)?.app_name || id;
            const accepted = await new Promise<boolean>(resolve => enqueueReview({
              id, name, continueWith: 'update', onFinish: resolve,
              outcome: { kind: 'action', action: 'bind_file', ...plan },
            }));
            if (!accepted) return { status: 'cancelled' };
            bindingToken = plan.token;
          }
          if (!mounted.current) {
            if (bindingToken) revokeUnused(bindingToken);
            return { status: 'cancelled' };
          }
        }
        beginDownloadTask(key, id, opts);
        started = true;
        const installed = await tauriApi.installApp(id, {
          ...(opts.mode === 'install' && !opts.fromDetail && !opts.assetName && !opts.releaseTarget ? { quickInstall: true } : {}),
          mode: opts.mode, assetName: opts.assetName, customInstallDir: opts.customInstallDir,
          placement: opts.placement, approval: opts.approval, expectedVersion: opts.expectedVersion,
          expectedInstallDir: opts.expectedInstallDir, releaseTarget: opts.releaseTarget,
          allowUnverified: opts.approval ? true : opts.batch ? false : undefined,
          bindingToken: opts.repairDetailsChoice ?? opts.observedPackageChoice ?? bindingToken,
        });
        if (!mounted.current) return { status: 'installed', app: installed };
        setInstalledApps((prev) => [...prev.filter((a) => normalizeId(a.app_id) !== key), installed]);
        invalidateDetailMemoryCache([id, installed.app_id]);
        onAppInstalled?.(id, installed);
        removeDownloadTask(key);
        if (!hasInlineFeedback(key)) opts.onSuccessToast?.(installed);
        return { status: 'installed', app: installed };
      } catch (err) {
        if (bindingToken) revokeUnused(bindingToken);
        if (!mounted.current) return { status: 'cancelled' };
        if (!started) {
          // The update preflight failed before any transfer. Retain its reason
          // on the same task surface as failures after dispatch, including a batch.
          beginDownloadTask(key, id, opts);
          const message = installErrorMessage(err, t('install_confirm.unverified_source'));
          markTaskError(key, message);
          if (!hasInlineFeedback(key)) opts.onError?.(message);
          if (opts.rethrowOnFailure) {
            if (message !== String(err) && !(err instanceof Error && message === err.message)) throw new Error(message);
            throw err;
          }
          return { status: 'failed' };
        }
        const integrity = observedIntegrityFailure(key) ?? integrityFailureMessage(err);
        if (integrity === undefined && releaseChanged(err)) {
          if (opts.mode === 'update') window.dispatchEvent(new CustomEvent('yezi:update-invalidated', { detail: id }));
          invalidateDetailMemoryCache([id], { reload: Boolean(opts.batch || !opts.rethrowOnFailure) });
          const message = t('detail.install.release_changed');
          markTaskError(key, message, false);
          if (opts.batch || !hasInlineFeedback(key)) showToast(`${id} · ${message}`, 'warning');
          if (opts.rethrowOnFailure && !opts.batch) throw err;
          return { status: 'skipped' };
        }
        if (integrity === undefined && isAlreadyCurrent(err)) {
          removeDownloadTask(key);
          await refreshLocalVersions();
          return { status: 'skipped' };
        }
        const gate = integrity === undefined ? readInstallApproval(err) : undefined;
        if (!opts.approval && gate) {
          removeDownloadTask(key);
          return { status: 'unverified', approval: gate.token, assetFileName: gate.assetFileName };
        }
        const pending = integrity === undefined ? installPendingKind(err) : undefined;
        if (pending) {
          const message = t(`uninstall_review.${pending}`);
          const attempt = err && typeof err === 'object' && 'attemptId' in err ? err.attemptId : undefined;
          markTaskPending(key, pending, typeof attempt === 'number' ? attempt : undefined);
          if (!opts.batch && !hasInlineFeedback(key)) showToast(message, 'warning');
          return { status: 'pending' };
        }
        const cancelled = integrity === undefined && !gate && cancellationStage(err);
        if (cancelled) {
          const message = t(cancellationLabel[cancelled]);
          markTaskCancelled(key, cancelled);
          if (!opts.batch && !hasInlineFeedback(key)) showToast(message, 'info');
          if (opts.rethrowOnFailure) throw err;
          return { status: 'cancelled' };
        }
        const errStr = integrity ?? installErrorMessage(err, t('install_confirm.unverified_source'));
        markTaskError(key, errStr, integrity !== undefined, packageCommandReport(err));
        // 详情已展示当前任务的错误，离开该应用后才需要全局通知。
        if (!hasInlineFeedback(key)) opts.onError?.(errStr);
        if (opts.rethrowOnFailure) {
          if (errStr !== String(err)) throw new Error(errStr);
          throw err;
        }
        return { status: 'failed' };
      } finally {
        removeInstallingId(key);
      }
    },
    [
      addInstallingId,
      enqueueReview,
      queue,
      beginDownloadTask,
      refreshLocalVersions,
      markTaskCancelled,
      markTaskError,
      observedIntegrityFailure,
      markTaskPending,
      onAppInstalled,
      showToast,
      removeDownloadTask,
      removeInstallingId,
      setInstalledApps,
      t,
    ],
  );

  // 单项入口首次拒绝时立即返回；后续决定沿用原请求，不把自动选包改成显式指定。
  const runSingle = useCallback(
    async (id: string, opts: InstallRunOptions) => {
      const res = await executeInstallOrUpdate(id, opts);
      if (res.status !== 'unverified') return;
      const prompt: UnverifiedInstallPrompt = opts.mode === 'update'
        ? { id, mode: 'update', assetFileName: res.assetFileName }
        : { id, assetFileName: res.assetFileName, assetName: opts.assetName, customInstallDir: opts.customInstallDir, placement: opts.placement };
      void waitForUnverifiedConfirm(prompt).then((confirmed) => {
        if (confirmed) {
          void executeInstallOrUpdate(id, { ...opts, approval: res.approval, rethrowOnFailure: false });
        }
      });
    },
    [executeInstallOrUpdate, waitForUnverifiedConfirm],
  );

  const handleInstallApp = useCallback(
    (id: string, assetName?: string, customInstallDir?: string, placement?: InstallPlacement, expectedInstallDir?: string, releaseTarget?: ReleaseTarget, fromDetail = false) =>
      runSingle(id, {
        mode: 'install',
        assetName,
        customInstallDir,
        placement,
        expectedInstallDir, releaseTarget, fromDetail,
        onSuccessToast: (installed) => showToast(t('toast.install_success', { name: installed.app_name }), 'success'),
        onError: (errStr) => showToast(t('toast.install_failed', { error: errStr }), 'error'),
        rethrowOnFailure: true,
      }),
    [runSingle, showToast, t],
  );

  const runUpdate = useCallback(
    (id: string, opts: Pick<InstallRunOptions, 'assetName' | 'expectedVersion' | 'releaseTarget' | 'rethrowOnFailure'>) =>
      runSingle(id, {
        mode: 'update',
        ...opts,
        onSuccessToast: (updated) => showToast(t('toast.update_success', { name: updated.app_name || id }), 'success'),
        onError: (error) => showToast(t('toast.update_failed', { error }), 'error'),
      }),
    [runSingle, showToast, t],
  );

  const handleUpdateApp = useCallback(
    (id: string, assetName?: string, expectedVersion?: string, releaseTarget?: ReleaseTarget) =>
      runUpdate(id, { assetName, expectedVersion, releaseTarget }),
    [runUpdate],
  );

  const handleDetailUpdate = useCallback(
    (id: string, assetName: string, expectedVersion?: string, releaseTarget?: ReleaseTarget) =>
      runUpdate(id, { assetName, expectedVersion, releaseTarget, rethrowOnFailure: true }),
    [runUpdate],
  );

  const handleObservedPackageUpdate = useCallback(
    (id: string, assetName: string, observedPackageChoice: string, releaseTarget?: ReleaseTarget) =>
      runSingle(id, { mode: 'update', assetName, observedPackageChoice, releaseTarget, rethrowOnFailure: true }),
    [runSingle],
  );

  // 应用内仅下载：纳入全局任务列表与并发锁，支持跨页面展示进度与取消。
  const handleDownloadAsset = useCallback(
    async (id: string, assetName?: string, releaseTarget?: ReleaseTarget): Promise<DownloadAssetResult | undefined> => {
      const key = normalizeId(id);
      if (!mounted.current || !key || installingRef.current.has(key) || pendingPreviews.current.has(key)
        || queue.current.some(item => 'prompt' in item || normalizeId(item.id) === key)) return undefined;
      addInstallingId(key);
      beginDownloadTask(key, id, { mode: 'download_only', assetName, releaseTarget });
      try {
        const res = releaseTarget ? await tauriApi.downloadAsset(id, assetName, releaseTarget) : await tauriApi.downloadAsset(id, assetName);
        if (mounted.current) {
          markTaskCompleted(key, res);
          if (!hasInlineFeedback(key)) showToast(t('detail.install.download_complete_saved'), 'success');
        }
        return res;
      } catch (err) {
        const integrity = observedIntegrityFailure(key) ?? integrityFailureMessage(err);
        if (integrity === undefined && isCancelledDownloadError(err)) {
          const message = t('toast.download_cancelled');
          markTaskCancelled(key, 'download');
          if (!hasInlineFeedback(key)) showToast(message, 'info');
        } else {
          const message = integrity ?? (releaseChanged(err) ? t('detail.install.release_changed') : installErrorMessage(err, t('install_confirm.unverified_source')));
          markTaskError(key, message, integrity !== undefined, packageCommandReport(err));
          if (!hasInlineFeedback(key)) showToast(t('toast.asset_download_failed', { error: message }), 'error');
        }
        throw err;
      } finally {
        removeInstallingId(key);
      }
    },
    [
      addInstallingId,
      beginDownloadTask,
      markTaskCancelled,
      markTaskCompleted,
      markTaskError,
      observedIntegrityFailure,
      removeInstallingId,
      showToast,
      t,
    ],
  );

  // 批量入口等待每一项真实安装结果，由外层统一汇总；单项取消不终止队列。
  const runBatchItem = useCallback(
    async (id: string, mode: InstallRunOptions['mode'], signal?: AbortSignal, expectedVersion?: string, releaseTarget?: ReleaseTarget): Promise<BatchInstallOutcome> => {
      if (signal?.aborted || !mounted.current) return 'cancelled';
      const run = (approval?: string) =>
        executeInstallOrUpdate(id, { mode, expectedVersion, releaseTarget, approval, batch: true, rethrowOnFailure: true });
      try {
        let result = await run();
        if (result.status === 'unverified') {
          const prompt: UnverifiedInstallPrompt = {
            id,
            assetFileName: result.assetFileName,
            mode: mode === 'update' ? mode : undefined,
          };
          const confirmed = await waitForUnverifiedConfirm(prompt, signal);
          if (!confirmed || signal?.aborted || !mounted.current) return 'cancelled';
          result = await run(result.approval);
        }
        if (result.status === 'cancelled' || result.status === 'pending') return result.status;
        return result.status === 'installed' ? 'installed' : 'skipped';
      } catch (err) {
        if (isCancelledDownloadError(err)) return 'cancelled';
        throw err;
      }
    },
    [executeInstallOrUpdate, waitForUnverifiedConfirm],
  );

  const handleBatchInstallApp = useCallback(
    (id: string, signal?: AbortSignal) => runBatchItem(id, 'install', signal),
    [runBatchItem],
  );

  const handleBatchUpdateApp = useCallback(
    (id: string, expectedVersion?: string, releaseTarget?: ReleaseTarget) => runBatchItem(id, 'update', undefined, expectedVersion, releaseTarget),
    [runBatchItem],
  );

  const dismissUnverifiedInstall = useCallback(() => settleUnverifiedInstall(false), [settleUnverifiedInstall]);
  const confirmUnverifiedInstall = useCallback(() => settleUnverifiedInstall(true), [settleUnverifiedInstall]);

  // 快捷安装（稳定回调，供 memo 卡片复用）
  const handleQuickInstall = useCallback(
    async (id: string) => {
      await handleInstallApp(id);
    },
    [handleInstallApp],
  );

  const handleLaunchApp = useLatestCallback(async (id: string) => {
    try {
      await tauriApi.launchApp(id);
    } catch (err) {
      showToast(t('toast.launch_failed', { error: String(err) }), 'error');
    }
  });

  // 探测或手动设置版本共享落库状态同步与 Toast 反馈
  const mutateAppVersion = async (
    id: string,
    versionSource: 'probed' | 'manual',
    action: () => Promise<string>,
    successMessage: (name: string, version: string) => string,
    failureMessage: (name: string, error: string) => string,
  ): Promise<boolean> => {
    const key = normalizeId(id);
    const app = installedApps.find((a) => normalizeId(a.app_id) === key);
    const name = app?.app_name || id;
    try {
      const version = await action();
      setInstalledApps((prev) =>
        prev.map((a) => (normalizeId(a.app_id) === key ? { ...a, version, version_source: versionSource } : a)),
      );
      onVersionDetected?.(id);
      showToast(successMessage(name, version), 'success');
      return true;
    } catch (err) {
      showToast(failureMessage(name, String(err)), 'error');
      return false;
    }
  };

  // 手动探测版本：运行主程序 `--version` 并写回记录，成功后按新版本复核更新判定；返回是否探测成功
  const handleProbeVersion = useLatestCallback((id: string): Promise<boolean> =>
    mutateAppVersion(
      id,
      'probed',
      () => tauriApi.probeAppVersion(id),
      (name, version) => t('toast.probe_version_success', { name, version }),
      (name, error) => t('toast.probe_version_failed', { name, error }),
    ));

  // 手动设置或清空本地版本：仅无静态版本源的应用可用，成功后按新版本复核更新判定
  const handleSetVersion = useLatestCallback((id: string, rawVersion: string): Promise<boolean> =>
    mutateAppVersion(
      id,
      'manual',
      () => tauriApi.setAppVersion(id, rawVersion),
      (name, version) =>
        version ? t('toast.set_version_success', { name, version }) : t('toast.clear_version_success', { name }),
      (name, error) => t('toast.set_version_failed', { name, error }),
    ));

  // 取消管理应用（从 YeZi 列表中移除，保留本地文件完好）
  const handleUnmanageApp = useLatestCallback(async (id: string) => {
    const key = normalizeId(id);
    const app = installedApps.find((a) => normalizeId(a.app_id) === key);
    const appName = app?.app_name || id;
    try {
      await tauriApi.unmanageApp(id);
      if (latestApps.current.find(a => normalizeId(a.app_id) === key) !== app) return;
      setInstalledApps(prev => prev.filter(a => a !== app));
      onAppRemoved?.(id);
      showToast(t('toast.unmanage_success', { name: appName }), 'info');
    } catch (err) {
      showToast(t('affinity_privacy.action_failed', { error: String(err) }), 'error');
    }
  });

  // 加载已装列表（进入「我的应用」触发，亦作错误重试与检查更新重读入口）；并发挂载单飞复用。
  const readInstalledApps = useCallback((fresh = false) => {
    if (!fresh && inflightLoadRef.current) return inflightLoadRef.current;
    const seq = ++inventorySeq.current;
    const promise = (async (): Promise<InstalledApp[] | undefined> => {
      while (mounted.current) {
        const revision = inventoryWrites.current;
        try {
          const freshInstalled = await tauriApi.getInstalledApps();
          if (!mounted.current) return;
          // 新请求接手旧手动检查的后续联网步骤，不再发布旧列表。
          if (seq !== inventorySeq.current) return latestLoadRef.current ?? undefined;
          if (revision !== inventoryWrites.current) continue;
          publishInstalled(freshInstalled);
          setInstallLoadError(null);
          onInventoryReady?.();
          return freshInstalled;
        } catch (err) {
          if (!mounted.current) return;
          if (seq !== inventorySeq.current) return latestLoadRef.current ?? undefined;
          if (revision !== inventoryWrites.current) continue;
          setInstallLoadError(String(err));
          return;
        }
      }
    })();
    latestLoadRef.current = promise;
    inflightLoadRef.current = promise;
    void promise.finally(() => {
      if (inflightLoadRef.current === promise) inflightLoadRef.current = null;
    });
    return promise;
  }, [publishInstalled, onInventoryReady]);

  const loadInstalledApps = useCallback(async (fresh = false) =>
    (await readInstalledApps(fresh)) !== undefined, [readInstalledApps]);

  const previousView = useRef(currentView);
  useEffect(() => {
    if (currentView === 'installed') {
      void loadInstalledApps(previousView.current !== currentView);
    }
    previousView.current = currentView;
  }, [currentView, loadInstalledApps]);

  // List and detail entry points may only request a read-only plan.
  const requestUninstallPreview = useLatestCallback((id: string) => prepareUninstall(id, true));

  const prepareUninstall = async (id: string, checkConsent: boolean) => {
    const key = normalizeId(id);
    if (!mounted.current || !key || installingRef.current.has(key) || pendingPreviews.current.has(key)
      || queue.current.some(item => normalizeId(item.id) === key)) return;
    pendingPreviews.current.add(key);
    setUninstallingAppIds(prev => new Set(prev).add(key));
    try {
      if (checkConsent) {
        const plan = await tauriApi.previewFileConsent(id, 'allow_removal');
        if (plan) {
          const name = latestApps.current.find(app => normalizeId(app.app_id) === key)?.app_name || id;
          enqueueReview({
            id, name, continueWith: 'uninstall',
            outcome: { kind: 'action', action: 'allow_removal', ...plan },
            onFinish: applied => { if (applied) void prepareUninstall(id, false); },
          });
          return;
        }
      }
      if (!mounted.current) return;
      const outcome = await tauriApi.previewUninstall(id);
      enqueueReview({ id, name: outcome.name, outcome });
    } catch (error) {
      // Show why YeZi cannot remove it, next to what the user can do instead.
      if (mounted.current) {
        const app = latestApps.current.find(row => normalizeId(row.app_id) === key);
        enqueueReview({ id, name: app?.app_name || id, target: app?.install_path, blocked: true,
          outcome: { kind: 'needs_review', message: String(error) } });
      }
    } finally {
      pendingPreviews.current.delete(key);
      if (mounted.current) setUninstallingAppIds(prev => {
        const next = new Set(prev);
        next.delete(key);
        return next;
      });
    }
  };

  const changePurge = useLatestCallback(async (purge: boolean) => {
    if (!head || head.outcome.kind !== 'confirm' || !head.outcome.package || !claim(head)) return;
    try {
      await tauriApi.revokeReview(head.outcome.token);
      const outcome = await tauriApi.previewUninstall(head.id, purge);
      replace(head, { ...head, name: outcome.name, outcome });
    } catch (error) {
      if (queue.current[0] === head) {
        revokeUnused(head.outcome.token);
        dismissReview();
        showToast(t('toast.uninstall_failed', { error: String(error) }), 'error');
      }
    }
  });

  const confirmUninstall = useLatestCallback(async () => {
    if (!head || head.outcome.kind !== 'confirm' || !claim(head)) return;
    const { id, name, outcome: plan } = head;
    const key = normalizeId(id);
    setUninstallingAppIds(prev => new Set(prev).add(key));
    try {
      const outcome = await tauriApi.uninstallApp(id, plan.token, plan.purge);
      if (queue.current[0] !== head) {
        revokeUnused(reviewToken(outcome));
        return;
      }
      if (outcome.kind === 'confirm') {
        replace(head, { ...head, name: outcome.name, outcome });
        return;
      }
      if (outcome.kind === 'cancelled') {
        dismissReview();
        showToast(t('toast.uninstall_cancelled'), 'info');
        return;
      }
      // Read the post-operation inventory rather than guessing which installation
      // a row represents. A delayed receipt must not erase a genuine reinstallation.
      const inventory = await readInstalledApps(true);
      if (queue.current[0] !== head) {
        revokeUnused(reviewToken(outcome));
        return;
      }
      if (inventory && !inventory.some(row => normalizeId(row.app_id) === key)) onAppRemoved?.(id);
      if (outcome.kind === 'needs_review' || outcome.candidates.length || outcome.warning || !inventory) {
        replace(head, { id, name, outcome, inventoryRefreshFailed: !inventory, target: plan.target });
      } else {
        revokeUnused(outcome.token);
        dismissReview(true);
      }
      if (outcome.kind === 'done' && !outcome.warning && inventory) {
        showToast(t('toast.uninstall_success', { name }), 'success');
      }
    } catch (error) {
      if (queue.current[0] === head) {
        revokeUnused(plan.token);
        replace(head, { id, name, target: plan.target, outcome: { kind: 'needs_review', message: String(error) } });
      }
    } finally {
      setUninstallingAppIds(prev => {
        const next = new Set(prev);
        next.delete(key);
        return next;
      });
    }
  });

  const handleRetryDownloadTask = useCallback(
    (task: DownloadTaskItem) => {
      if (task.isTampered || task.status === 'restart_required' || task.status === 'install_needs_verification') return;
      if (task.observedPackageChoice) {
        const live = currentDownloadTask(normalizeId(task.rawAppId));
        if (task.mode !== 'update' || !task.requestedAsset || task.commandGeneration === undefined
          || !live || live.commandGeneration !== task.commandGeneration
          || live.observedPackageChoice !== task.observedPackageChoice || live.requestedAsset !== task.requestedAsset
          || (live.status !== 'error' && live.status !== 'cancelled') || live.isTampered) return;
        void runSingle(task.rawAppId, { mode: 'update', assetName: task.requestedAsset,
          observedPackageChoice: live.observedPackageChoice, expectedVersion: live.expectedVersion, releaseTarget: live.releaseTarget });
        return;
      }
      if (task.mode !== 'download_only' && task.packageFailure?.reason_code === 'dependency_details' && task.packageFailure.repair_details) {
        const live = currentDownloadTask(normalizeId(task.rawAppId));
        if (live?.packageFailure?.repair_details !== task.packageFailure.repair_details) return;
        void runSingle(task.rawAppId, {mode:task.mode, assetName:task.requestedAsset,
          expectedVersion:task.expectedVersion, releaseTarget:task.releaseTarget, repairDetailsChoice:task.packageFailure.repair_details});
        return;
      }
      if (task.mode === 'download_only') {
        void handleDownloadAsset(task.rawAppId, task.requestedAsset, task.releaseTarget).catch(() => undefined);
      } else if (task.mode === 'update') {
        void handleUpdateApp(task.rawAppId, task.requestedAsset, task.expectedVersion, task.releaseTarget);
      } else {
        void handleInstallApp(
          task.rawAppId,
          task.requestedAsset,
          task.customInstallDir,
          task.placement,
          task.expectedInstallDir, task.releaseTarget, task.fromDetail,
        ).catch(() => undefined);
      }
    },
    [currentDownloadTask, handleDownloadAsset, handleInstallApp, handleUpdateApp, runSingle],
  );

  return useMemo(() => ({
    installedApps,
    setInstalledApps,
    installingAppIds,
    setInstallingAppIds,
    uninstallingAppIds,
    setUninstallingAppIds,
    downloadTasksStore,
    installLoadError,
    loadInstalledApps,
    installingRef,
    handleInstallApp,
    handleObservedPackageUpdate,
    handleUpdateApp,
    handleDetailUpdate,
    handleDownloadAsset,
    handleCancelDownload,
    handleDismissDownloadTask,
    handleClearFinishedDownloads,
    handleRevealDownloadFile,
    handleRetryDownloadTask,
    handleBatchInstallApp,
    handleBatchUpdateApp,
    handleQuickInstall,
    handleLaunchApp,
    handleProbeVersion,
    handleSetVersion,
    handleUnmanageApp,
    requestUninstallPreview,
    uninstallReview: head,
    confirmUninstall,
    changePurge,
    enqueueReview,
    claimReview: claim,
    dismissReview,
    unverifiedInstallPrompt,
    dismissUnverifiedInstall,
    confirmUnverifiedInstall,
  }), [
    installedApps, setInstalledApps, installingAppIds, setInstallingAppIds, uninstallingAppIds,
    setUninstallingAppIds, downloadTasksStore, installLoadError, loadInstalledApps, installingRef,
    handleInstallApp, handleObservedPackageUpdate, handleUpdateApp, handleDetailUpdate, handleDownloadAsset,
    handleCancelDownload, handleDismissDownloadTask, handleClearFinishedDownloads,
    handleRevealDownloadFile, handleRetryDownloadTask, handleBatchInstallApp, handleBatchUpdateApp,
    handleQuickInstall, handleLaunchApp, handleProbeVersion, handleSetVersion, handleUnmanageApp,
    requestUninstallPreview, head, confirmUninstall, changePurge, enqueueReview, claim, dismissReview,
    unverifiedInstallPrompt, dismissUnverifiedInstall, confirmUnverifiedInstall,
  ]);
}
