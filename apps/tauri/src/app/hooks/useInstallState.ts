import { useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import type { TFunction } from 'i18next';
import type {
  AppSummary,
  DownloadAssetResult,
  DownloadTaskItem,
  InstalledApp,
  ViewType,
} from '../../types';
import { isCancelledDownloadError, tauriApi } from '../../services/api';
import { type UninstallOutcome, installErrorMessage, readInstallApproval } from '../../services/api/installer';
import { normalizeId } from '../../services/normalizeId';
import { invalidateDetailMemoryCache } from './useDetailCacheSync';
import { useDownloadTasks } from './useDownloadTasks';

/** 无校验资产待确认状态：后端拒绝后挂起，待用户在警示弹窗确认后重试。 */
interface UnverifiedInstallPrompt {
  id: string;
  assetFileName: string;
  assetName?: string;
  customInstallDir?: string;
  mode?: 'update';
}

export type BatchInstallOutcome = 'installed' | 'cancelled' | 'skipped';

export { isCancelledDownloadError };

export type UninstallReview = {
  id: string;
  name: string;
  outcome: Exclude<UninstallOutcome, { kind: 'cancelled' }>;
};

interface UseInstallStateParams {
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
  mode: 'install' | 'update';
  assetName?: string;
  customInstallDir?: string;
  approval?: string;
  batch?: boolean;
  onSuccessToast?: (installed: InstalledApp) => void;
  onCancelled?: (errStr: string) => void;
  onError?: (errStr: string) => void;
  rethrowOnFailure?: boolean;
}

type InstallRunResult =
  | { status: 'installed'; app: InstalledApp }
  | { status: 'skipped' }
  | { status: 'unverified'; approval: string; assetFileName: string }
  | { status: 'cancelled' }
  | { status: 'failed' };

export function useInstallState({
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
  const inflightLoadRef = useRef<Promise<boolean> | null>(null);
  const latestLoadRef = useRef<Promise<boolean> | null>(null);
  // 单项回执使在途盘点重读，不丢掉同一轮对其他应用的核实。
  const setInstalledApps = useCallback<Dispatch<SetStateAction<InstalledApp[]>>>((action) => {
    inventoryWrites.current += 1;
    publishInstalled(action);
  }, [publishInstalled]);
  const [installingAppIds, setInstallingAppIds] = useState<Set<string>>(new Set());
  const [reviews, setReviews] = useState<UninstallReview[]>([]);
  const dismissReview = () => setReviews(queue => queue.slice(1));
  const [uninstallingAppIds, setUninstallingAppIds] = useState<Set<string>>(new Set());
  // 已装列表初始加载错误（null = 无错误/未加载）：与空列表区分呈现，供 InstalledView 出重试
  const [installLoadError, setInstallLoadError] = useState<string | null>(null);
  // 无校验资产待用户确认状态（null = 无待确认安装）
  const [unverifiedInstallPrompt, setUnverifiedInstallPrompt] = useState<UnverifiedInstallPrompt | null>(null);
  const mounted = useRef(true);
  const unverifiedWaiterRef = useRef<{
    prompt: UnverifiedInstallPrompt;
    resolve: (confirmed: boolean) => void;
  } | null>(null);

  const {
    downloadTasks,
    downloadTasksById,
    beginDownloadTask,
    removeDownloadTask,
    markTaskCompleted,
    markTaskCancelled,
    markTaskError,
    handleCancelDownload,
    handleDismissDownloadTask,
    handleClearFinishedDownloads,
    handleRevealDownloadFile,
  } = useDownloadTasks({ apps, appsById, installedApps, showToast, t });

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      unverifiedWaiterRef.current?.resolve(false);
    };
  }, []);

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

  const executeInstallOrUpdate = useCallback(
    async (id: string, opts: InstallRunOptions): Promise<InstallRunResult> => {
      const key = normalizeId(id);
      if (!mounted.current || !key || installingRef.current.has(key) || unverifiedWaiterRef.current) {
        return { status: 'skipped' };
      }
      addInstallingId(key);
      beginDownloadTask(key, id, opts.mode, opts.assetName, opts.customInstallDir);
      try {
        const installed = opts.approval
          ? await tauriApi.installApp(id, opts.assetName, opts.customInstallDir, true, opts.mode, opts.approval)
          : await tauriApi.installApp(id, opts.assetName, opts.customInstallDir, opts.batch ? false : undefined, opts.mode);
        setInstalledApps((prev) => [...prev.filter((a) => normalizeId(a.app_id) !== key), installed]);
        invalidateDetailMemoryCache([id, installed.app_id]);
        onAppInstalled?.(id, installed);
        removeDownloadTask(key);
        opts.onSuccessToast?.(installed);
        return { status: 'installed', app: installed };
      } catch (err) {
        const gate = readInstallApproval(err);
        if (!opts.approval && gate) {
          removeDownloadTask(key);
          return { status: 'unverified', approval: gate.token, assetFileName: gate.assetFileName };
        }
        const errStr = installErrorMessage(err, t('install_confirm.unverified_source'));
        if (!gate && isCancelledDownloadError(errStr)) {
          markTaskCancelled(key);
          opts.onCancelled?.(errStr);
          if (opts.rethrowOnFailure) throw err;
          return { status: 'cancelled' };
        }
        markTaskError(key, errStr);
        opts.onError?.(errStr);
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
      beginDownloadTask,
      markTaskCancelled,
      markTaskError,
      onAppInstalled,
      removeDownloadTask,
      removeInstallingId,
      setInstalledApps,
      t,
    ],
  );

  // 弹窗回调与其呈现时的单项请求绑定；旧回调、重复确认均不能放行下一项。
  const waitForUnverifiedConfirm = useCallback(
    (prompt: UnverifiedInstallPrompt, signal?: AbortSignal): Promise<boolean> => {
      if (!mounted.current || signal?.aborted || unverifiedWaiterRef.current) return Promise.resolve(false);
      return new Promise<boolean>((resolve) => {
        const cancel = () => finish(false);
        const finish = (confirmed: boolean) => {
          if (unverifiedWaiterRef.current?.prompt !== prompt) return;
          signal?.removeEventListener('abort', cancel);
          unverifiedWaiterRef.current = null;
          if (mounted.current) setUnverifiedInstallPrompt(null);
          resolve(confirmed);
        };
        unverifiedWaiterRef.current = { prompt, resolve: finish };
        signal?.addEventListener('abort', cancel);
        setUnverifiedInstallPrompt(prompt);
      });
    },
    [],
  );

  // 单项入口首次拒绝时立即返回；后续决定沿用原请求，不把自动选包改成显式指定。
  const runSingle = useCallback(
    async (id: string, opts: InstallRunOptions) => {
      const res = await executeInstallOrUpdate(id, opts);
      if (res.status !== 'unverified') return;
      const prompt: UnverifiedInstallPrompt = opts.mode === 'update'
        ? { id, mode: 'update', assetFileName: res.assetFileName }
        : { id, assetFileName: res.assetFileName, assetName: opts.assetName, customInstallDir: opts.customInstallDir };
      void waitForUnverifiedConfirm(prompt).then((confirmed) => {
        if (confirmed) {
          void executeInstallOrUpdate(id, { ...opts, approval: res.approval, rethrowOnFailure: false });
        }
      });
    },
    [executeInstallOrUpdate, waitForUnverifiedConfirm],
  );

  const handleInstallApp = useCallback(
    (id: string, assetName?: string, customInstallDir?: string) =>
      runSingle(id, {
        mode: 'install',
        assetName,
        customInstallDir,
        onSuccessToast: (installed) => showToast(t('toast.install_success', { name: installed.app_name }), 'success'),
        onCancelled: (errStr) => showToast(t('toast.install_cancelled', { error: errStr }), 'info'),
        onError: (errStr) => showToast(t('toast.install_failed', { error: errStr }), 'error'),
        rethrowOnFailure: true,
      }),
    [runSingle, showToast, t],
  );

  const handleUpdateApp = useCallback(
    (id: string) =>
      runSingle(id, {
        mode: 'update',
        onSuccessToast: (updated) => showToast(t('toast.update_success', { name: updated.app_name || id }), 'success'),
        onCancelled: (errStr) => showToast(t('toast.install_cancelled', { error: errStr }), 'info'),
        onError: (errStr) => showToast(t('toast.update_failed', { error: errStr }), 'error'),
      }),
    [runSingle, showToast, t],
  );

  // 应用内仅下载：纳入全局任务列表与并发锁，支持跨页面展示进度与取消。
  const handleDownloadAsset = useCallback(
    async (id: string, assetName?: string): Promise<DownloadAssetResult | undefined> => {
      const key = normalizeId(id);
      if (!key || installingRef.current.has(key) || unverifiedWaiterRef.current) return undefined;
      addInstallingId(key);
      beginDownloadTask(key, id, 'download_only', assetName);
      try {
        const res = await tauriApi.downloadAsset(id, assetName);
        markTaskCompleted(key, res);
        return res;
      } catch (err) {
        if (isCancelledDownloadError(err)) {
          markTaskCancelled(key);
          showToast(t('toast.download_cancelled'), 'info');
        } else {
          markTaskError(key, String(err));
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
      removeInstallingId,
      showToast,
      t,
    ],
  );

  // 批量入口等待每一项真实安装结果，由外层统一汇总；单项取消不终止队列。
  const runBatchItem = useCallback(
    async (id: string, mode: InstallRunOptions['mode'], signal?: AbortSignal): Promise<BatchInstallOutcome> => {
      if (signal?.aborted || !mounted.current) return 'cancelled';
      const run = (approval?: string) =>
        executeInstallOrUpdate(id, { mode, approval, batch: true, rethrowOnFailure: true });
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
    (id: string) => runBatchItem(id, 'update'),
    [runBatchItem],
  );

  const settleUnverifiedInstall = useCallback((confirmed: boolean) => {
    const waiter = unverifiedWaiterRef.current;
    if (waiter?.prompt === unverifiedInstallPrompt) waiter.resolve(confirmed);
  }, [unverifiedInstallPrompt]);

  const dismissUnverifiedInstall = useCallback(() => settleUnverifiedInstall(false), [settleUnverifiedInstall]);
  const confirmUnverifiedInstall = useCallback(() => settleUnverifiedInstall(true), [settleUnverifiedInstall]);

  // 快捷安装（稳定回调，供 memo 卡片复用）
  const handleQuickInstall = useCallback(
    async (id: string) => {
      await handleInstallApp(id);
    },
    [handleInstallApp],
  );

  // 启动应用
  const handleLaunchApp = async (id: string) => {
    try {
      await tauriApi.launchApp(id);
    } catch (err) {
      showToast(t('toast.launch_failed', { error: String(err) }), 'error');
    }
  };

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
  const handleProbeVersion = (id: string): Promise<boolean> =>
    mutateAppVersion(
      id,
      'probed',
      () => tauriApi.probeAppVersion(id),
      (name, version) => t('toast.probe_version_success', { name, version }),
      (name, error) => t('toast.probe_version_failed', { name, error }),
    );

  // 手动设置或清空本地版本：仅无静态版本源的应用可用，成功后按新版本复核更新判定
  const handleSetVersion = (id: string, rawVersion: string): Promise<boolean> =>
    mutateAppVersion(
      id,
      'manual',
      () => tauriApi.setAppVersion(id, rawVersion),
      (name, version) =>
        version ? t('toast.set_version_success', { name, version }) : t('toast.clear_version_success', { name }),
      (name, error) => t('toast.set_version_failed', { name, error }),
    );

  // 取消管理应用（从 YeZi 列表中移除，保留本地文件完好）
  const handleUnmanageApp = async (id: string) => {
    const key = normalizeId(id);
    const app = installedApps.find((a) => normalizeId(a.app_id) === key);
    const appName = app?.app_name || id;
    try {
      await tauriApi.unmanageApp(id);
      setInstalledApps((prev) => prev.filter((a) => normalizeId(a.app_id) !== key));
      onAppRemoved?.(id);
      showToast(t('toast.unmanage_success', { name: appName }), 'info');
    } catch (err) {
      showToast(t('affinity_privacy.action_failed', { error: String(err) }), 'error');
    }
  };

  // 加载已装列表（进入「我的应用」触发，亦作错误重试与检查更新重读入口）；并发挂载单飞复用。
  const loadInstalledApps = useCallback((fresh = false) => {
    if (!fresh && inflightLoadRef.current) return inflightLoadRef.current;
    const seq = ++inventorySeq.current;
    const promise = (async (): Promise<boolean> => {
      while (mounted.current) {
        const revision = inventoryWrites.current;
        try {
          const freshInstalled = await tauriApi.getInstalledApps();
          if (!mounted.current) return false;
          // 新请求接手旧手动检查的后续联网步骤，不再发布旧列表。
          if (seq !== inventorySeq.current) return latestLoadRef.current ?? false;
          if (revision !== inventoryWrites.current) continue;
          publishInstalled(freshInstalled);
          setInstallLoadError(null);
          onInventoryReady?.();
          return true;
        } catch (err) {
          if (!mounted.current) return false;
          if (seq !== inventorySeq.current) return latestLoadRef.current ?? false;
          if (revision !== inventoryWrites.current) continue;
          setInstallLoadError(String(err));
          return false;
        }
      }
      return false;
    })();
    latestLoadRef.current = promise;
    inflightLoadRef.current = promise;
    void promise.finally(() => {
      if (inflightLoadRef.current === promise) inflightLoadRef.current = null;
    });
    return promise;
  }, [publishInstalled, onInventoryReady]);

  const previousView = useRef(currentView);
  useEffect(() => {
    if (currentView === 'installed') {
      void loadInstalledApps(previousView.current !== currentView);
    }
    previousView.current = currentView;
  }, [currentView, loadInstalledApps]);

  // 卸载应用（触发官方卸载器 -> 等待完成 -> 校验移除 -> 从列表删除）
  const handleUninstallApp = async (id: string, packageName?: string, purge = false) => {
    const key = normalizeId(id);
    if (!key || uninstallingAppIds.has(key)) return;
    const app = installedApps.find((a) => normalizeId(a.app_id) === key);
    const appName = app?.app_name || apps.find((a) => normalizeId(a.id) === key)?.name || id;

    setUninstallingAppIds((prev) => new Set(prev).add(key));
    try {
      const outcome = await tauriApi.uninstallApp(id, packageName, purge);
      if (outcome.kind === 'cancelled') {
        showToast(t('toast.uninstall_cancelled'), 'info');
        return;
      }
      if (outcome.kind === 'confirm_deb' || outcome.items.length || outcome.warning) {
        setReviews(queue => [...queue, { id, name: appName, outcome }]);
      }
      if (outcome.kind === 'confirm_deb') return;
      // 精准增量从本地管理列表中移除
      setInstalledApps((prev) => prev.filter((a) => normalizeId(a.app_id) !== key));
      onAppRemoved?.(id);
      showToast(t('toast.uninstall_success', { name: appName }), 'success');
    } catch (err) {
      const errStr = String(err);
      if (errStr.includes('取消') || errStr.includes('中止') || errStr.includes('保留') || errStr.includes('1602')) {
        showToast(t('toast.uninstall_cancelled'), 'info');
      } else {
        showToast(t('toast.uninstall_failed', { error: errStr }), 'error');
      }
    } finally {
      setUninstallingAppIds((prev) => {
        const next = new Set(prev);
        next.delete(key);
        return next;
      });
    }
  };

  const handleRetryDownloadTask = useCallback(
    (task: DownloadTaskItem) => {
      if (task.mode === 'download_only') {
        void handleDownloadAsset(task.rawAppId, task.requestedAsset).catch(() => undefined);
      } else if (task.mode === 'update') {
        void handleUpdateApp(task.rawAppId);
      } else {
        void handleInstallApp(
          task.rawAppId,
          task.requestedAsset,
          task.customInstallDir,
        ).catch(() => undefined);
      }
    },
    [handleDownloadAsset, handleInstallApp, handleUpdateApp],
  );

  return {
    installedApps,
    setInstalledApps,
    installingAppIds,
    setInstallingAppIds,
    uninstallingAppIds,
    setUninstallingAppIds,
    downloadTasks,
    downloadTasksById,
    installLoadError,
    loadInstalledApps,
    installingRef,
    handleInstallApp,
    handleUpdateApp,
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
    handleUninstallApp,
    uninstallReview: reviews[0],
    dismissReview,
    unverifiedInstallPrompt,
    dismissUnverifiedInstall,
    confirmUnverifiedInstall,
  };
}
