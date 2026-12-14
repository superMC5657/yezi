import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { TFunction } from 'i18next';
import type { WatchDismissedEntry, WatchUpdatedPayload } from '../../types';
import { tauriApi } from '../../services/api';
import { normalizeId, normalizeIdLowerSet } from '../../services/normalizeId';
import { listenWindowEvent, newMountCtx, releaseMountCtx, trackSubscription, useLatestRef } from './mountCtx';

interface UseWatchStateParams {
  isRulesModalOpen: boolean;
  showToast: (msg: string, type?: 'info' | 'success' | 'warning' | 'error') => void;
  t: TFunction;
}

/** 关注订阅状态管理：维护关注集合、待处理/已读提醒列表及事件订阅。 */
export function useWatchState({ isRulesModalOpen, showToast, t }: UseWatchStateParams) {
  const [watchedIds, setWatchedIds] = useState<Set<string>>(new Set());
  const [watchNotifications, setWatchNotifications] = useState<WatchUpdatedPayload[]>([]);
  const [dismissedWatches, setDismissedWatches] = useState<WatchDismissedEntry[]>([]);

  const watchedRef = useLatestRef(watchedIds);
  const showToastRef = useLatestRef(showToast);
  const tRef = useLatestRef(t);
  const checkingWatchedRef = useRef(false);
  const watchAutoCheckedRef = useRef(false);

  // 每次读取独立记录期间发生的变更，避免初始加载、页签检查和恢复回读互相清空记录。
  const pendingReads = useRef(new Set<Set<string>>());
  const snapshotRevision = useRef(0);
  const dismissedRead = useRef(0);

  const noteChange = useCallback((id: string) => {
    const key = normalizeId(id);
    for (const changed of pendingReads.current) changed.add(key);
  }, []);

  const readPending = useCallback(async (
    read: () => Promise<WatchUpdatedPayload[]>,
    source: 'initial' | 'check' | { restore: string },
  ) => {
    const changed = new Set<string>();
    pendingReads.current.add(changed);
    const revision = snapshotRevision.current;
    try {
      const pending = await read();
      if (!pendingReads.current.has(changed) || !Array.isArray(pending)) return;
      // 完整快照已更新时，跳过迟到的初始列表；恢复回读也只应用目标项。
      const superseded = revision !== snapshotRevision.current;
      if (superseded && source === 'initial') return;
      const only = superseded && typeof source === 'object' ? normalizeId(source.restore) : null;
      snapshotRevision.current++;
      const keepLocal = (row: WatchUpdatedPayload) => {
        const key = normalizeId(row.app_id);
        return changed.has(key) || (only !== null && key !== only);
      };
      setWatchNotifications((prev) => [
        ...prev.filter(keepLocal),
        ...pending.filter((row) => !keepLocal(row)),
      ]);
    } finally {
      pendingReads.current.delete(changed);
    }
  }, []);

  const refreshDismissedWatches = useCallback(async () => {
    const request = ++dismissedRead.current;
    try {
      const rows = await tauriApi.getDismissedWatchNotifications();
      if (request !== dismissedRead.current) return;
      setDismissedWatches(Array.isArray(rows) ? rows : []);
    } catch {
      // 读失败保留现有列表
    }
  }, []);

  useEffect(() => {
    const ctx = newMountCtx();
    tauriApi
      .getWatchedApps()
      .then((entries) => {
        if (!ctx.mounted) return;
        const ids = (Array.isArray(entries) ? entries : []).map((e) => e.app_id);
        setWatchedIds(normalizeIdLowerSet(ids));
      })
      .catch(() => {});
    void readPending(() => tauriApi.getWatchNotifications(), 'initial').catch(() => {});
    trackSubscription(
      ctx,
      tauriApi.onWatchUpdated((payload) => {
        if (!ctx.mounted) return;
        const label = payload.app_name || payload.app_id;
        showToastRef.current(
          tRef.current('toast.watch_update_released', { name: label, version: payload.version }),
          'info',
        );
        const key = normalizeId(payload.app_id);
        noteChange(key);
        setWatchNotifications((prev) => [payload, ...prev.filter((n) => normalizeId(n.app_id) !== key)]);
      }),
    );

    const handleDataImported = async () => {
      try {
        const entries = await tauriApi.getWatchedApps().catch(() => [] as { app_id: string }[]);
        if (!ctx.mounted) return;
        const ids = (Array.isArray(entries) ? entries : []).map((w) => w.app_id);
        setWatchedIds(normalizeIdLowerSet(ids));
      } catch {
        // 忽略：后端未就绪时保持现状
      }
    };
    listenWindowEvent(ctx, 'yezi:data-imported', handleDataImported);
    void refreshDismissedWatches();

    return () => {
      pendingReads.current.clear();
      dismissedRead.current++;
      releaseMountCtx(ctx);
    };
  }, [noteChange, readPending, refreshDismissedWatches]);

  useEffect(() => {
    if (isRulesModalOpen) void refreshDismissedWatches();
  }, [isRulesModalOpen, refreshDismissedWatches]);

  const handleToggleWatch = useCallback(
    async (id: string) => {
      const key = normalizeId(id);
      if (!key) return;
      const isWatched = watchedRef.current.has(key);
      try {
        if (isWatched) {
          await tauriApi.unwatchApp(key);
        } else {
          await tauriApi.watchApp(key);
        }
      } catch (e) {
        showToastRef.current(tRef.current('toast.watch_failed', { error: String(e) }), 'error');
        return;
      }
      noteChange(key);
      setWatchedIds((prev) => {
        const next = new Set(prev);
        if (next.has(key)) next.delete(key);
        else next.add(key);
        return next;
      });
      if (isWatched) {
        setWatchNotifications((prev) => prev.filter((n) => normalizeId(n.app_id) !== key));
        void refreshDismissedWatches();
      } else {
        watchAutoCheckedRef.current = false;
      }
    },
    [noteChange, refreshDismissedWatches],
  );

  const handleEnterWatchedTab = useCallback(async () => {
    if (checkingWatchedRef.current || watchAutoCheckedRef.current || watchedRef.current.size === 0) return;
    watchAutoCheckedRef.current = true;
    checkingWatchedRef.current = true;
    try {
      await readPending(() => tauriApi.checkWatchedUpdates(true), 'check');
      void refreshDismissedWatches();
    } catch {
      watchAutoCheckedRef.current = false;
    } finally {
      checkingWatchedRef.current = false;
    }
  }, [readPending, refreshDismissedWatches]);

  const handleDismissWatchNotification = useCallback(
    async (appId: string) => {
      try {
        await tauriApi.dismissWatchNotification(appId);
      } catch (e) {
        showToastRef.current(tRef.current('toast.watch_failed', { error: String(e) }), 'error');
        return;
      }
      const key = normalizeId(appId);
      noteChange(key);
      setWatchNotifications((prev) => prev.filter((n) => normalizeId(n.app_id) !== key));
      void refreshDismissedWatches();
    },
    [noteChange, refreshDismissedWatches],
  );

  const handleRestoreWatchNotification = useCallback(
    async (appId: string) => {
      await tauriApi.restoreWatchNotification(appId);
      noteChange(appId);
      await Promise.all([
        readPending(() => tauriApi.getWatchNotifications(), { restore: appId }).catch(() => {}),
        refreshDismissedWatches(),
      ]);
    },
    [noteChange, readPending, refreshDismissedWatches],
  );

  // 同一应用的待处理提醒与已读记录互斥：新版本到来即令其已读记录失效
  const activeDismissedWatches = useMemo(() => {
    if (watchNotifications.length === 0) return dismissedWatches;
    const pendingIds = new Set(watchNotifications.map((n) => normalizeId(n.app_id)));
    return dismissedWatches.filter((d) => !pendingIds.has(normalizeId(d.app_id)));
  }, [dismissedWatches, watchNotifications]);

  return {
    watchedIds,
    watchNotifications,
    activeDismissedWatches,
    handleToggleWatch,
    handleEnterWatchedTab,
    handleDismissWatchNotification,
    handleRestoreWatchNotification,
  };
}
