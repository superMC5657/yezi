import { useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import type { TFunction } from 'i18next';
import type {
  AppSummary,
  DownloadAssetResult,
  DownloadTaskItem,
  InstalledApp,
  ViewType,
} from '../../types';
import { isCancelledDownloadError, tauriApi, UNVERIFIED_ASSET_MARKER } from '../../services/api';
import { normalizeId } from '../../services/normalizeId';
import { invalidateDetailMemoryCache } from './useDetailCacheSync';
import { useDownloadTasks } from './useDownloadTasks';

/** 无校验资产待确认状态：后端拒绝后挂起，待用户在警示弹窗确认后重试。 */
interface UnverifiedInstallPrompt {
  id: string;
  assetName?: string;
  customInstallDir?: string;
  mode?: 'update';
}

export type BatchInstallOutcome = 'installed' | 'cancelled' | 'skipped';

export { isCancelledDownloadError };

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
  /** 由上层状态域持有的已装列表（`useMyAppsState` 与更新域共享同一份）；缺省用内部状态。 */
  installedState?: [InstalledApp[], Dispatch<SetStateAction<InstalledApp[]>>];
}

interface InstallRunOptions {
  mode: 'install' | 'update';
  assetName?: string;
  customInstallDir?: string;
  allowUnverified?: boolean;
  onSuccessToast?: (installed: InstalledApp) => void;
  onCancelled?: (errStr: string) => void;
  onError?: (errStr: string) => void;
  rethrowOnFailure?: boolean;
}

type InstallRunResult =
  | { status: 'installed'; app: InstalledApp }
  | { status: 'skipped' }
  | { status: 'unverified' }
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
  installedState,
}: UseInstallStateParams) {
  const ownInstalledState = useState<InstalledApp[]>([]);
  const [installedApps, setInstalledApps] = installedState ?? ownInstalledState;
  const [installingAppIds, setInstallingAppIds] = useState<Set<string>>(new Set());
  const [uninstallingAppIds, setUninstallingAppIds] = useState<Set<string>>(new Set());
  // 已装列表初始加载错误（null = 无错误/未加载）：与空列表区分呈现，供 InstalledView 出重试
  const [installLoadError, setInstallLoadError] = useState<string | null>(null);
  // 无校验资产待用户确认状态（null = 无待确认安装）
  const [unverifiedInstallPrompt, setUnverifiedInstallPrompt] = useState<UnverifiedInstallPrompt | null>(null);
  const unverifiedPromptRef = useRef<UnverifiedInstallPrompt | null>(null);
  const unverifiedWaiterRef = useRef<{ resolve: (confirmed: boolean) => void } | null>(null);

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

  const setUnverifiedPrompt = useCallback((next: UnverifiedInstallPrompt | null) => {
    unverifiedPromptRef.current = next;
    setUnverifiedInstallPrompt(next);
  }, []);

  useEffect(() => {
    return () => {
      const waiter = unverifiedWaiterRef.current;
      if (waiter) {
        unverifiedWaiterRef.current = null;
        waiter.resolve(false);
      }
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
      if (!key || installingRef.current.has(key)) return { status: 'skipped' };
      addInstallingId(key);
      beginDownloadTask(key, id, opts.mode, opts.assetName, opts.customInstallDir);
      try {
        const installed = await tauriApi.installApp(
          id,
          opts.assetName,
          opts.customInstallDir,
          opts.allowUnverified,
          opts.mode,
        );
        setInstalledApps((prev) => [...prev.filter((a) => normalizeId(a.app_id) !== key), installed]);
        invalidateDetailMemoryCache([id, installed.app_id]);
        onAppInstalled?.(id, installed);
        removeDownloadTask(key);
        opts.onSuccessToast?.(installed);
        return { status: 'installed', app: installed };
      } catch (err) {
        const errStr = String(err);
        if (!opts.allowUnverified && errStr.startsWith(UNVERIFIED_ASSET_MARKER)) {
          removeDownloadTask(key);
          return { status: 'unverified' };
        }
        if (isCancelledDownloadError(err)) {
          markTaskCancelled(key);
          opts.onCancelled?.(errStr);
          if (opts.rethrowOnFailure) throw err;
          return { status: 'cancelled' };
        }
        markTaskError(key, errStr);
        opts.onError?.(errStr);
        if (opts.rethrowOnFailure) throw err;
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
    ],
  );

  const waitForUnverifiedConfirm = useCallback(
    (prompt: UnverifiedInstallPrompt): Promise<boolean> => {
      const prevWaiter = unverifiedWaiterRef.current;
      if (prevWaiter) {
        unverifiedWaiterRef.current = null;
        prevWaiter.resolve(false);
      }
      return new Promise<boolean>((resolve) => {
        unverifiedWaiterRef.current = { resolve };
        setUnverifiedPrompt(prompt);
      });
    },
    [setUnverifiedPrompt],
  );

  // 安装应用（稳定回调：经 ref 读 installing，搜索键入/图标升级时引用不变）
  const handleInstallApp = useCallback(
    async (id: string, assetName?: string, customInstallDir?: string, allowUnverified?: boolean): Promise<void> => {
      const res = await executeInstallOrUpdate(id, {
        mode: 'install',
        assetName,
        customInstallDir,
        allowUnverified,
        onSuccessToast: (installed) => showToast(t('toast.install_success', { name: installed.app_name }), 'success'),
        onCancelled: (errStr) => showToast(t('toast.install_cancelled', { error: errStr }), 'info'),
        onError: (errStr) => showToast(t('toast.install_failed', { error: errStr }), 'error'),
        rethrowOnFailure: true,
      });
      if (res.status === 'unverified') {
        setUnverifiedPrompt({ id, assetName, customInstallDir });
      }
    },
    [executeInstallOrUpdate, setUnverifiedPrompt, showToast, t],
  );

  // 单项升级（复用全局 installingRef 锁与无校验资产确认门禁，错误由 toast 承接不向外抛未捕获异常）
  const handleUpdateApp = useCallback(
    async (id: string, allowUnverified?: boolean): Promise<void> => {
      const res = await executeInstallOrUpdate(id, {
        mode: 'update',
        allowUnverified,
        onSuccessToast: (updated) => showToast(t('toast.update_success', { name: updated.app_name || id }), 'success'),
        onCancelled: (errStr) => showToast(t('toast.install_cancelled', { error: errStr }), 'info'),
        onError: (errStr) => showToast(t('toast.update_failed', { error: errStr }), 'error'),
      });
      if (res.status === 'unverified') {
        setUnverifiedPrompt({ id, mode: 'update' });
      }
    },
    [executeInstallOrUpdate, setUnverifiedPrompt, showToast, t],
  );

  // 应用内仅下载：纳入全局任务列表与并发锁，支持跨页面展示进度与取消。
  const handleDownloadAsset = useCallback(
    async (id: string, assetName?: string): Promise<DownloadAssetResult | undefined> => {
      const key = normalizeId(id);
      if (!key || installingRef.current.has(key)) return undefined;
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

  // 批量安装专用的单条执行器：命中无校验清单时挂起等待 InstallConfirmDialog 决策后再继续下一款
  const handleBatchInstallApp = useCallback(
    async (id: string): Promise<BatchInstallOutcome> => {
      const res = await executeInstallOrUpdate(id, {
        mode: 'install',
        onSuccessToast: (installed) => showToast(t('toast.install_success', { name: installed.app_name }), 'success'),
        onCancelled: (errStr) => showToast(t('toast.install_cancelled', { error: errStr }), 'info'),
        onError: (errStr) => showToast(t('toast.install_failed', { error: errStr }), 'error'),
        rethrowOnFailure: true,
      });
      if (res.status === 'installed') return 'installed';
      if (res.status !== 'unverified') return 'skipped';

      const confirmed = await waitForUnverifiedConfirm({ id });
      if (!confirmed) return 'cancelled';
      await handleInstallApp(id, undefined, undefined, true);
      return 'installed';
    },
    [executeInstallOrUpdate, handleInstallApp, showToast, t, waitForUnverifiedConfirm],
  );

  // 批量更新专用的单条执行器：复用全局 installingRef 锁与无校验资产确认门禁，成功/失败汇总由上层批量流程统一 toast
  const handleBatchUpdateApp = useCallback(
    async (id: string): Promise<BatchInstallOutcome> => {
      const runBatchUpdate = (allowUnverified?: boolean) =>
        executeInstallOrUpdate(id, {
          mode: 'update',
          allowUnverified,
          rethrowOnFailure: true,
        }).catch((err) => {
          if (isCancelledDownloadError(err)) return { status: 'cancelled' as const };
          throw err;
        });

      const first = await runBatchUpdate(false);
      if (first.status === 'installed') return 'installed';
      if (first.status === 'cancelled') return 'cancelled';
      if (first.status !== 'unverified') return 'skipped';

      const confirmed = await waitForUnverifiedConfirm({ id, mode: 'update' });
      if (!confirmed) return 'cancelled';

      const retry = await runBatchUpdate(true);
      if (retry.status === 'installed') return 'installed';
      if (retry.status === 'cancelled') return 'cancelled';
      return 'skipped';
    },
    [executeInstallOrUpdate, waitForUnverifiedConfirm],
  );

  // 无校验资产警示弹窗取消（同时唤醒阻塞中的批量安装流程）
  const dismissUnverifiedInstall = useCallback(() => {
    setUnverifiedPrompt(null);
    const waiter = unverifiedWaiterRef.current;
    if (waiter) {
      unverifiedWaiterRef.current = null;
      waiter.resolve(false);
    }
  }, [setUnverifiedPrompt]);

  // 无校验资产警示弹窗确认：批量场景交由等待方同步继续，单次场景立即携带 allowUnverified 重试
  const confirmUnverifiedInstall = useCallback(() => {
    const pending = unverifiedPromptRef.current;
    setUnverifiedPrompt(null);
    const waiter = unverifiedWaiterRef.current;
    if (waiter) {
      unverifiedWaiterRef.current = null;
      waiter.resolve(true);
      return;
    }
    if (pending) {
      if (pending.mode === 'update') {
        void handleUpdateApp(pending.id, true);
      } else {
        void handleInstallApp(pending.id, pending.assetName, pending.customInstallDir, true);
      }
    }
  }, [handleInstallApp, handleUpdateApp, setUnverifiedPrompt]);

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
  const inflightLoadRef = useRef<Promise<void> | null>(null);
  const loadInstalledApps = useCallback(() => {
    if (inflightLoadRef.current) return inflightLoadRef.current;
    const promise = (async () => {
      try {
        const freshInstalled = await tauriApi.getInstalledApps();
        setInstalledApps(freshInstalled);
        setInstallLoadError(null);
      } catch (err) {
        setInstallLoadError(String(err));
      }
    })();
    inflightLoadRef.current = promise;
    void promise.finally(() => {
      if (inflightLoadRef.current === promise) {
        inflightLoadRef.current = null;
      }
    });
    return promise;
  }, [setInstalledApps]);

  useEffect(() => {
    if (currentView === 'installed') {
      void loadInstalledApps();
    }
  }, [currentView, loadInstalledApps]);

  // 卸载应用（触发官方卸载器 -> 等待完成 -> 校验移除 -> 从列表删除）
  const handleUninstallApp = async (id: string) => {
    const key = normalizeId(id);
    if (!key || uninstallingAppIds.has(key)) return;
    const app = installedApps.find((a) => normalizeId(a.app_id) === key);
    const appName = app?.app_name || apps.find((a) => normalizeId(a.id) === key)?.name || id;

    setUninstallingAppIds((prev) => new Set(prev).add(key));
    try {
      await tauriApi.uninstallApp(id);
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
        void handleDownloadAsset(task.rawAppId, task.assetName || undefined).catch(() => undefined);
      } else if (task.mode === 'update') {
        void handleUpdateApp(task.rawAppId);
      } else {
        void handleInstallApp(
          task.rawAppId,
          task.assetName || undefined,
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
    unverifiedInstallPrompt,
    dismissUnverifiedInstall,
    confirmUnverifiedInstall,
  };
}
