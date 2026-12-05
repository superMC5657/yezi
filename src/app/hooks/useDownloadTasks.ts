import { useCallback, useEffect, useMemo, useState } from 'react';
import type { TFunction } from 'i18next';
import type {
  AppSummary,
  DownloadAssetResult,
  DownloadProgressPayload,
  DownloadTaskItem,
  DownloadTaskMode,
  InstalledApp,
} from '../../types';
import { tauriApi } from '../../services/api';
import { normalizeId } from '../../services/normalizeId';
import { useLatestRef } from './mountCtx';

interface UseDownloadTasksParams {
  apps: AppSummary[];
  appsById?: ReadonlyMap<string, AppSummary>;
  installedApps: InstalledApp[];
  showToast: (msg: string, type?: 'info' | 'success' | 'warning' | 'error') => void;
  t: TFunction;
}

/** 全局下载任务状态域：单一进度事件订阅源，统一驱动「我的应用 → 下载」与「应用详情」。 */
export function useDownloadTasks({
  apps,
  appsById,
  installedApps,
  showToast,
  t,
}: UseDownloadTasksParams) {
  const [downloadTasks, setDownloadTasks] = useState<DownloadTaskItem[]>([]);
  const downloadTasksRef = useLatestRef(downloadTasks);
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
        iconBg: summary?.icon_bg || installed?.icon_bg,
      };
    },
    [appsByIdRef, appsRef, installedAppsRef],
  );

  const upsertTask = useCallback(
    (key: string, updater: (prev: DownloadTaskItem | undefined) => DownloadTaskItem | null) => {
      setDownloadTasks((prev) => {
        const idx = prev.findIndex((item) => item.appId === key);
        const current = idx >= 0 ? prev[idx] : undefined;
        const nextItem = updater(current);
        if (!nextItem) {
          return idx >= 0 ? prev.filter((_, i) => i !== idx) : prev;
        }
        if (idx >= 0) {
          const next = [...prev];
          next[idx] = nextItem;
          return next;
        }
        return [nextItem, ...prev];
      });
    },
    [],
  );

  const beginDownloadTask = useCallback(
    (
      key: string,
      rawId: string,
      mode: DownloadTaskMode,
      assetName?: string,
      customInstallDir?: string,
    ) => {
      const meta = resolveTaskMeta(rawId, key);
      const item: DownloadTaskItem = {
        appId: key,
        rawAppId: rawId,
        appName: meta.appName,
        icon: meta.icon,
        iconBg: meta.iconBg,
        assetName: assetName || '',
        mode,
        status: 'downloading',
        downloadedBytes: 0,
        totalBytes: 0,
        speedBytesPerSec: 0,
        isCancelling: false,
        customInstallDir,
        startedAt: Date.now(),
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
        cur
          ? {
              ...cur,
              assetName: res.file_name || cur.assetName,
              status: 'completed',
              speedBytesPerSec: 0,
              isCancelling: false,
              filePath: res.file_path,
              downloadResult: res,
              finishedAt: Date.now(),
            }
          : null,
      );
    },
    [upsertTask],
  );

  const markTaskCancelled = useCallback(
    (key: string) => {
      upsertTask(key, (cur) =>
        cur
          ? {
              ...cur,
              status: 'cancelled',
              speedBytesPerSec: 0,
              isCancelling: false,
              message: undefined,
              finishedAt: Date.now(),
            }
          : null,
      );
    },
    [upsertTask],
  );

  const markTaskError = useCallback(
    (key: string, message: string) => {
      upsertTask(key, (cur) =>
        cur
          ? {
              ...cur,
              status: 'error',
              speedBytesPerSec: 0,
              isCancelling: false,
              message,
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
        const meta = cur ?? {
          ...resolveTaskMeta(payload.task_id, key),
          appId: key,
          rawAppId: payload.task_id,
          assetName: payload.file_name || '',
          mode: 'install' as const,
          status: 'downloading' as const,
          downloadedBytes: 0,
          totalBytes: 0,
          speedBytesPerSec: 0,
          startedAt: Date.now(),
        };
        const assetName = payload.file_name || meta.assetName;
        if (payload.state === 'downloading') {
          return {
            ...meta,
            assetName,
            status: 'downloading',
            downloadedBytes: payload.downloaded_bytes,
            totalBytes: payload.total_bytes,
            speedBytesPerSec: payload.speed_bytes_per_sec,
            message: payload.message ?? meta.message,
          };
        }
        if (payload.state === 'installing') {
          return {
            ...meta,
            assetName,
            status: 'installing',
            isCancelling: false,
            speedBytesPerSec: 0,
            message: payload.message,
          };
        }
        if (payload.state === 'cancelled') {
          return {
            ...meta,
            assetName,
            status: 'cancelled',
            isCancelling: false,
            speedBytesPerSec: 0,
            message: payload.message,
            finishedAt: Date.now(),
          };
        }
        if (payload.state === 'error' || payload.state === 'tampered') {
          return {
            ...meta,
            assetName,
            status: 'error',
            isCancelling: false,
            speedBytesPerSec: 0,
            message: payload.message,
            finishedAt: Date.now(),
          };
        }
        // verified / completed_unverified：保持在途直到底层 invoke Promise 收尾写入终态或移除。
        return {
          ...meta,
          assetName,
          downloadedBytes: payload.downloaded_bytes || meta.downloadedBytes,
          totalBytes: payload.total_bytes || meta.totalBytes,
          speedBytesPerSec: 0,
          message: payload.message ?? meta.message,
        };
      });
    };

    void tauriApi
      .onDownloadProgress((payload) => {
        if (active) applyPayload(payload);
      })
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
  }, [resolveTaskMeta, upsertTask]);

  const handleCancelDownload = useCallback(
    async (id: string): Promise<void> => {
      const key = normalizeId(id);
      if (!key) return;
      const cur = downloadTasksRef.current.find((item) => item.appId === key);
      if (!cur || cur.status !== 'downloading' || cur.isCancelling) return;
      upsertTask(key, (item) => (item ? { ...item, isCancelling: true } : null));
      const resetCancelling = () => {
        upsertTask(key, (item) =>
          item && item.status === 'downloading' ? { ...item, isCancelling: false } : item ?? null,
        );
      };
      try {
        const cancelled = await tauriApi.cancelDownload(id);
        if (!cancelled) resetCancelling();
      } catch {
        resetCancelling();
      }
    },
    [downloadTasksRef, upsertTask],
  );

  const handleDismissDownloadTask = useCallback((id: string) => {
    const key = normalizeId(id);
    if (!key) return;
    setDownloadTasks((prev) =>
      prev.filter((item) => item.appId !== key || item.status === 'downloading' || item.status === 'installing'),
    );
  }, []);

  const handleClearFinishedDownloads = useCallback(() => {
    setDownloadTasks((prev) =>
      prev.filter((item) => item.status === 'downloading' || item.status === 'installing'),
    );
  }, []);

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

  const downloadTasksById = useMemo(() => {
    const map = new Map<string, DownloadTaskItem>();
    for (const task of downloadTasks) {
      map.set(task.appId, task);
    }
    return map;
  }, [downloadTasks]);

  return {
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
  };
}
