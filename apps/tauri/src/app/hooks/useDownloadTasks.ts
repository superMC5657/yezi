import type { ReleaseTarget } from '../../types';
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import type { StartupSnapshot } from '../../services/api/settings';
import type { TFunction } from 'i18next';
import type {
  AppSummary,
  CancellationStage,
  PackageCommandReport,
  PendingInstallStatus,
  DownloadAssetResult,
  DownloadProgressPayload,
  DownloadTaskItem,
  DownloadTaskMode,
  InstalledApp,
  InstallPlacement,
} from '../../types';
import { tauriApi } from '../../services/api';
import { normalizeId } from '../../services/normalizeId';
import { useLatestRef } from './mountCtx';
import { createDownloadTasksStore } from '../../services/downloadTasksStore';

interface UseDownloadTasksParams {
  startupSnapshot?: Promise<StartupSnapshot>;
  apps: AppSummary[];
  appsById?: ReadonlyMap<string, AppSummary>;
  installedApps: InstalledApp[];
  showToast: (msg: string, type?: 'info' | 'success' | 'warning' | 'error') => void;
  t: TFunction;
}

/** 全局下载任务状态域：单一进度事件订阅源，统一驱动「我的应用 → 下载」与「应用详情」。 */
export function useDownloadTasks({
  startupSnapshot,
  apps,
  appsById,
  installedApps,
  showToast,
  t,
}: UseDownloadTasksParams) {
  const nextCommandGeneration = useRef(0);
  const [downloadTasksStore] = useState(createDownloadTasksStore);
  const { update: updateTasks, getTask: currentDownloadTask } = downloadTasksStore;
  const observedIntegrityFailure = useCallback((key: string) => {
    const task = currentDownloadTask(key);
    return task?.isTampered ? task.message || t('detail.install.tamper_blocked') : undefined;
  }, [currentDownloadTask, t]);
  const appsRef = useLatestRef(apps);
  const appsByIdRef = useLatestRef(appsById);
  const installedAppsRef = useLatestRef(installedApps);

  const resolveTaskMeta = useCallback(
    (rawId: string, key: string) => {
      const summary =
        appsByIdRef.current?.get(key) ??
        appsRef.current.find((a) => normalizeId(a.id) === key);
      const installed = installedAppsRef.current.find((a) => normalizeId(a.app_id) === key);
      const fallbackName = rawId.split('/').pop() || rawId;
      return {
        appName: summary?.name || installed?.app_name || fallbackName,
        icon: summary?.icon || installed?.icon,
      };
    },
    [appsByIdRef, appsRef, installedAppsRef],
  );

  const upsertTask = useCallback(
    (key: string, updater: (prev: DownloadTaskItem | undefined) => DownloadTaskItem | null) => {
      updateTasks((prev) => {
        const idx = prev.findIndex((item) => item.appId === key);
        const current = idx >= 0 ? prev[idx] : undefined;
        const nextItem = updater(current);
        if (!nextItem) {
          return idx >= 0 ? prev.filter((_, i) => i !== idx) : prev;
        }
        if (nextItem === current) return prev;
        if (idx >= 0) {
          const next = [...prev];
          next[idx] = nextItem;
          return next;
        }
        return [nextItem, ...prev];
      });
    },
    [updateTasks],
  );

  const beginDownloadTask = useCallback(
    (
      key: string,
      rawId: string,
      { mode, assetName, customInstallDir, placement, observedPackageChoice, expectedVersion, expectedInstallDir, releaseTarget, fromDetail }: {
        mode: DownloadTaskMode;
        assetName?: string;
        customInstallDir?: string;
        placement?: InstallPlacement;
        observedPackageChoice?: string;
        expectedVersion?: string;
        expectedInstallDir?: string;
        releaseTarget?: ReleaseTarget;
        fromDetail?: boolean;
      },
    ) => {
      const meta = resolveTaskMeta(rawId, key);
      const item: DownloadTaskItem = {
        appId: key,
        rawAppId: rawId,
        appName: meta.appName,
        icon: meta.icon,
        assetName: assetName || '',
        requestedAsset: assetName,
        expectedVersion,
        expectedInstallDir,
        releaseTarget,
        fromDetail,
        mode,
        status: 'downloading',
        downloadedBytes: 0,
        totalBytes: 0,
        speedBytesPerSec: 0,
        isCancelling: false,
        customInstallDir,
        placement,
        startedAt: Date.now(),
        commandGeneration: ++nextCommandGeneration.current,
        ...(observedPackageChoice ? {observedPackageChoice} : {}),
      };
      upsertTask(key, () => item);
    },
    [resolveTaskMeta, upsertTask],
  );

  const removeDownloadTask = useCallback(
    (key: string) => {
      upsertTask(key, () => null);
    },
    [upsertTask],
  );

  const markTaskCompleted = useCallback(
    (key: string, res: DownloadAssetResult) => {
      upsertTask(key, (cur) =>
        cur && !cur.isTampered
          ? {
              ...cur,
              assetName: res.file_name || cur.assetName,
              status: 'completed',
              speedBytesPerSec: 0,
              isCancelling: false,
              isVerifying: false,
              filePath: res.file_path,
              downloadResult: res,
              finishedAt: Date.now(),
            }
          : cur ?? null,
      );
    },
    [upsertTask],
  );

  const markTaskCancelled = useCallback(
    (key: string, stage: CancellationStage) => {
      upsertTask(key, (cur) =>
        cur
          ? {
              ...cur,
              status: cur.isTampered ? 'error' : 'cancelled',
              speedBytesPerSec: 0,
              isCancelling: false,
              isVerifying: false,
              message: cur.isTampered ? cur.message : undefined,
              cancellationStage: cur.isTampered ? undefined : stage,
              finishedAt: Date.now(),
            }
          : null,
      );
    },
    [upsertTask],
  );

  const markTaskPending = useCallback((key: string, status: PendingInstallStatus, pendingAttempt?: number) => {
    upsertTask(key, cur => !cur || cur.isTampered ? cur ?? null : {
      ...cur, status, pendingAttempt, message: undefined, speedBytesPerSec: 0, isCancelling: false,
      isVerifying: false, finishedAt: Date.now(),
    });
  }, [upsertTask]);

  // A file verdict or a previously installed version is not deployment proof.
  // Inventory refresh can commit an earlier pending install after its invoke has settled.
  const pendingKey = useSyncExternalStore(downloadTasksStore.subscribePending, downloadTasksStore.getPending);
  useEffect(() => {
    if (!pendingKey) return;
    let current = true;
    void tauriApi.reconciledInstallAttempts().then(proofs => {
      if (!current || !proofs.size) return;
      updateTasks(items => {
        const kept = items.filter(item => !(item.pendingAttempt !== undefined &&
          (item.status === 'install_needs_verification' || item.status === 'restart_required') &&
          proofs.get(item.appId) === item.pendingAttempt));
        return kept.length === items.length ? items : kept;
      });
    }).catch(() => { /* No receipt means stay pending. */ });
    return () => { current = false; };
  }, [installedApps, pendingKey, updateTasks]);

  const markTaskError = useCallback(
    (key: string, message: string, tampered = false, report?: PackageCommandReport) => {
      upsertTask(key, (cur) =>
        cur
          ? {
              ...cur,
              status: 'error',
              speedBytesPerSec: 0,
              isCancelling: false,
              isVerifying: false,
              isTampered: cur.isTampered || tampered,
              packageFailure: cur.isTampered || tampered ? undefined : report,
              message: cur.isTampered ? cur.message || message : message,
              finishedAt: Date.now(),
            }
          : null,
      );
    },
    [upsertTask],
  );

  // 全局唯一 `yezi://download-progress` 订阅：跨页面同步「我的应用 → 下载」与「应用详情」进度。
  useEffect(() => {
    let active = true;
    let cleanup: (() => void) | undefined;
    const applyPayload = (payload: DownloadProgressPayload) => {
      const key = normalizeId(payload.task_id);
      if (!key) return;
      upsertTask(key, (cur) => {
        // Only beginDownloadTask may open a task. A mirror attempt may fail
        // before fallback, and native events can outlive their invoke result.
        if (!cur || cur.finishedAt !== undefined || cur.isTampered) return cur ?? null;
        const assetName = payload.file_name || cur.assetName;
        if (payload.state === 'tampered') {
          // Retain the security verdict without enabling retry before invoke settles.
          return {
            ...cur,
            assetName,
            isTampered: true,
            isCancelling: false,
            isVerifying: false,
            speedBytesPerSec: 0,
            message: payload.message,
          };
        }
        if (payload.state === 'installing') {
          return {
            ...cur,
            assetName,
            status: 'installing',
            isVerifying: false,
            isCancelling: false,
            speedBytesPerSec: 0,
            downloadedBytes: payload.downloaded_bytes || cur.downloadedBytes,
            totalBytes: payload.total_bytes || cur.totalBytes,
            message: payload.message,
          };
        }
        if (cur.status === 'installing') return cur;
        if (cur.fileVerdict) return cur;
        if (payload.state === 'verified' || payload.state === 'completed_unverified') {
          return {
            ...cur, assetName, fileVerdict: payload.state, isVerifying: false,
            downloadedBytes: payload.downloaded_bytes, totalBytes: payload.total_bytes,
            speedBytesPerSec: 0, message: undefined,
          };
        }
        if (payload.state === 'error') {
          // A failed transport can be replaced by a fresh mirror transfer under this attempt.
          return { ...cur, assetName, awaitingTransferFallback: true, speedBytesPerSec: 0 };
        }
        if (payload.state === 'downloading' || payload.state === 'verifying') {
          if (!cur.awaitingTransferFallback && (payload.downloaded_bytes < cur.downloadedBytes ||
            (cur.isVerifying && cur.totalBytes > 0 && payload.state === 'downloading'))) return cur;
          return {
            ...cur,
            assetName,
            isVerifying: payload.state === 'verifying',
            awaitingTransferFallback: false,
            downloadedBytes: payload.downloaded_bytes,
            totalBytes: payload.total_bytes,
            speedBytesPerSec: payload.speed_bytes_per_sec,
            message: payload.message,
          };
        }
        // File-level results are not command receipts. In particular, a
        // verified file does not imply that the installer has succeeded.
        return { ...cur, assetName, speedBytesPerSec: 0 };
      });
    };

    void tauriApi
      .onDownloadProgress((payload) => {
        if (active) applyPayload(payload);
      }, startupSnapshot?.then(snapshot => snapshot.downloads))
      .then((unlisten) => {
        if (!active) {
          unlisten();
        } else {
          cleanup = unlisten;
        }
      });

    return () => {
      active = false;
      cleanup?.();
    };
  }, [upsertTask, startupSnapshot]);

  const handleCancelDownload = useCallback(
    async (id: string): Promise<void> => {
      const key = normalizeId(id);
      if (!key) return;
      const cur = currentDownloadTask(key);
      if (!cur || cur.status !== 'downloading' || cur.isCancelling || cur.isTampered) return;
      upsertTask(key, (item) => (item ? { ...item, isCancelling: true } : null));
      const resetCancelling = () => {
        upsertTask(key, (item) =>
          item && item.status === 'downloading' && item.commandGeneration === cur.commandGeneration ? { ...item, isCancelling: false } : item ?? null,
        );
      };
      try {
        const cancelled = await tauriApi.cancelDownload(id);
        if (!cancelled) resetCancelling();
      } catch {
        resetCancelling();
      }
    },
    [currentDownloadTask, upsertTask],
  );

  const handleDismissDownloadTask = useCallback((id: string) => {
    const key = normalizeId(id);
    if (!key) return;
    updateTasks((prev) =>
      prev.filter((item) => item.appId !== key || item.status === 'downloading' || item.status === 'installing'),
    );
  }, [updateTasks]);

  const handleClearFinishedDownloads = useCallback(() => {
    updateTasks((prev) =>
      prev.filter((item) => item.status === 'downloading' || item.status === 'installing'),
    );
  }, [updateTasks]);

  const handleRevealDownloadFile = useCallback(
    async (filePath: string) => {
      if (!filePath) return;
      try {
        await tauriApi.showFileInFolder(filePath);
      } catch (err) {
        showToast(t('affinity_privacy.action_failed', { error: String(err) }), 'error');
      }
    },
    [showToast, t],
  );

  return useMemo(() => ({
    downloadTasksStore,
    observedIntegrityFailure,
    currentDownloadTask,
    beginDownloadTask,
    removeDownloadTask,
    markTaskCompleted,
    markTaskCancelled,
    markTaskError,
    markTaskPending,
    handleCancelDownload,
    handleDismissDownloadTask,
    handleClearFinishedDownloads,
    handleRevealDownloadFile,
  }), [downloadTasksStore, observedIntegrityFailure, currentDownloadTask, beginDownloadTask, removeDownloadTask,
    markTaskCompleted, markTaskCancelled, markTaskError, markTaskPending, handleCancelDownload,
    handleDismissDownloadTask, handleClearFinishedDownloads, handleRevealDownloadFile]);
}
