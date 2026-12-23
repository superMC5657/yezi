import { checkWarning } from '../../services/api/checkReport';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { TFunction } from 'i18next';
import type { WatchDismissedEntry, WatchUpdatedPayload } from '../../types';
import { tauriApi } from '../../services/api';
import type { StartupSnapshot } from '../../services/api/settings';
import { normalizeId, normalizeIdLowerSet } from '../../services/normalizeId';
import { listenWindowEvent, newMountCtx, releaseMountCtx, trackSubscription, useLatestRef } from './mountCtx';

interface UseWatchStateParams {
  isRulesModalOpen: boolean;
  startupSnapshot?: Promise<StartupSnapshot>;
  showToast: (msg: string, type?: 'info' | 'success' | 'warning' | 'error') => void;
  t: TFunction;
}

/** 关注订阅状态管理：维护关注集合、待处理/已读提醒列表及事件订阅。 */
export function useWatchState({ isRulesModalOpen, showToast, t, startupSnapshot }: UseWatchStateParams) {
  const [watchedIds, setWatchedIds] = useState<Set<string>>(new Set());
  const [watchNotifications, setWatchNotifications] = useState<WatchUpdatedPayload[]>([]);
  const [dismissedWatches, setDismissedWatches] = useState<WatchDismissedEntry[]>([]);

  const watchedRef = useLatestRef(watchedIds);
  const showToastRef = useLatestRef(showToast);
  const tRef = useLatestRef(t);
  const pendingRef = useRef<WatchUpdatedPayload[]>([]);
  const removedWatches = useRef(new Set<string>());
  const dismissedVersions = useRef(new Map<string, Set<string>>());
  const session = useRef(0);
  const watchedReload = useRef(0);
  const watchedWrites = useRef(new Map<string, number>());
  const commitPending = useCallback((rows: WatchUpdatedPayload[]) => {
    pendingRef.current = rows;
    setWatchNotifications(rows);
  }, []);

  // 与核心持久化的已读标记一样，按原始标签判等，不在前端比较版本大小。
  const rememberDismissed = useCallback((id: string, version: string) => {
    const key = normalizeId(id);
    const tags = dismissedVersions.current.get(key) ?? new Set<string>();
    tags.add(version);
    dismissedVersions.current.set(key, tags);
  }, []);
  const isSuppressed = useCallback((row: WatchUpdatedPayload) => {
    const key = normalizeId(row.app_id);
    return removedWatches.current.has(key) || dismissedVersions.current.get(key)?.has(row.version);
  }, []);

  const [checkingWatched, setCheckingWatched] = useState(false);
  const checkingWatchedRef = useRef(false);
  const watchAutoCheckedRef = useRef(false);

  // 每次读取独立记录期间发生的变更，避免初始加载、页签检查和恢复回读互相清空记录。
  const pendingReads = useRef(new Map<Set<string>, number>());
  const nextRead = useRef(0);
  const snapshotRevision = useRef(0);
  const dismissedRead = useRef(0);

  const noteChange = useCallback((id: string) => {
    const key = normalizeId(id);
    for (const changed of pendingReads.current.keys()) changed.add(key);
  }, []);

  const readPending = useCallback(async (
    read: () => Promise<WatchUpdatedPayload[] | undefined>,
    source: 'initial' | 'check' | { restore: string } | { refresh: string },
  ) => {
    const changed = new Set<string>();
    const issued = ++nextRead.current;
    pendingReads.current.set(changed, issued);
    const revision = snapshotRevision.current;
    try {
      const pending = await read();
      if (!pendingReads.current.has(changed) || !Array.isArray(pending)) return;
      // 完整快照已更新时，跳过迟到的初始列表；恢复回读也只应用目标项。
      const superseded = revision !== snapshotRevision.current;
      if (superseded && source === 'initial') return;
      const only = typeof source !== 'object' ? null
        : 'refresh' in source ? source.refresh
        : superseded ? normalizeId(source.restore) : null;
      if (only === null) snapshotRevision.current++;
      const keepLocal = (row: WatchUpdatedPayload) => {
        const key = normalizeId(row.app_id);
        return changed.has(key) || (only !== null && key !== only);
      };
      const applied = pending.filter((row) => !keepLocal(row) && !isSuppressed(row));
      // 较新请求已确认的条目不能被更早请求覆盖；没读到的项目仍可由检查补齐。
      for (const [other, order] of pendingReads.current) {
        if (order < issued) {
          for (const row of applied) other.add(normalizeId(row.app_id));
        }
      }
      commitPending([...pendingRef.current.filter(keepLocal), ...applied]);
    } finally {
      pendingReads.current.delete(changed);
    }
  }, [commitPending, isSuppressed]);

  const refreshDismissedWatches = useCallback(async () => {
    const request = ++dismissedRead.current;
    try {
      const rows = await tauriApi.getDismissedWatchNotifications();
      if (request !== dismissedRead.current) return;
      const dismissed = Array.isArray(rows) ? rows : [];
      for (const row of dismissed) rememberDismissed(row.app_id, row.version);
      setDismissedWatches(dismissed);
    } catch {
      // 读失败保留现有列表
    }
  }, [rememberDismissed]);

  const invalidateReads = useCallback(() => {
    session.current++;
    pendingReads.current.clear();
    dismissedRead.current++;
    checkingWatchedRef.current = false;
    setCheckingWatched(false);
    watchAutoCheckedRef.current = false;
  }, []);

  const mergeWatched = useCallback((ids: string[], before: Map<string, number>) => {
    setWatchedIds(previous => {
      const next = normalizeIdLowerSet(ids);
      for (const [key, serial] of watchedWrites.current) {
        if (before.get(key) === serial) continue;
        if (previous.has(key)) next.add(key);
        else next.delete(key);
      }
      return next;
    });
  }, []);

  useEffect(() => {
    const ctx = newMountCtx();
    const reload = watchedReload.current;
    const before = new Map(watchedWrites.current);
    const watched = startupSnapshot ? startupSnapshot.then(snapshot => snapshot.watched) : tauriApi.getWatchedApps();
    void watched.then(entries => {
      if (!ctx.mounted || reload !== watchedReload.current || !Array.isArray(entries)) return;
      mergeWatched(entries.map(entry => entry.app_id), before);
    }).catch(() => {});
    void readPending(
      () => startupSnapshot ? startupSnapshot.then(snapshot => snapshot.watch_notifications) : tauriApi.getWatchNotifications(),
      'initial',
    ).catch(() => {});
    trackSubscription(
      ctx,
      tauriApi.onWatchUpdated((payload) => {
        if (!ctx.mounted || isSuppressed(payload)) return;
        const label = payload.app_name || payload.app_id;
        showToastRef.current(
          tRef.current('toast.watch_update_released', { name: label, version: payload.version }),
          'info',
        );
        const key = normalizeId(payload.app_id);
        noteChange(key);
        commitPending([payload, ...pendingRef.current.filter((n) => normalizeId(n.app_id) !== key)]);
      }),
    );

    const handleDataImported = async () => {
      const read = ++watchedReload.current;
      const before = new Map(watchedWrites.current);
      try {
        const entries = await tauriApi.getWatchedApps().catch(() => [] as { app_id: string }[]);
        if (!ctx.mounted || watchedReload.current !== read) return;
        const ids = (Array.isArray(entries) ? entries : []).map((w) => w.app_id);
        mergeWatched(ids, before);
      } catch {
        // 忽略：后端未就绪时保持现状
      }
    };
    listenWindowEvent(ctx, 'yezi:data-imported', handleDataImported);
    listenWindowEvent(ctx, 'yezi:oauth-changed', () => {
      invalidateReads();
      dismissedVersions.current.clear();
      commitPending([]);
      setDismissedWatches([]);
      void readPending(() => tauriApi.getWatchNotifications(), 'initial').catch(() => {});
      void refreshDismissedWatches();
    });
    void refreshDismissedWatches();

    return () => {
      invalidateReads();
      releaseMountCtx(ctx);
    };
  }, [commitPending, invalidateReads, isSuppressed, mergeWatched, noteChange, readPending, refreshDismissedWatches, startupSnapshot]);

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
      watchedWrites.current.set(key, (watchedWrites.current.get(key) ?? 0) + 1);
      noteChange(key);
      setWatchedIds((prev) => {
        const next = new Set(prev);
        if (isWatched) next.delete(key);
        else next.add(key);
        return next;
      });
      if (isWatched) {
        removedWatches.current.add(key);
        commitPending(pendingRef.current.filter((n) => normalizeId(n.app_id) !== key));
        void refreshDismissedWatches();
      } else {
        removedWatches.current.delete(key);
        dismissedVersions.current.delete(key);
        watchAutoCheckedRef.current = false;
      }
    },
    [commitPending, noteChange, refreshDismissedWatches],
  );

  const checkWatched = useCallback(async (manual: boolean) => {
    if (checkingWatchedRef.current || (!manual && watchAutoCheckedRef.current) || watchedRef.current.size === 0) return;
    watchAutoCheckedRef.current = true;
    checkingWatchedRef.current = true;
    setCheckingWatched(true);
    const generation = session.current;
    try {
      await readPending(async () => {
        const report = await tauriApi.checkWatchedUpdates(manual);
        if (manual && generation === session.current) {
          const warning = checkWarning(report, tRef.current);
          if (warning) showToastRef.current(warning, 'warning');
        }
        return report.items;
      }, 'check');
      if (generation === session.current) void refreshDismissedWatches();
    } catch (error) {
      if (generation !== session.current) return;
      watchAutoCheckedRef.current = false;
      if (manual) showToastRef.current(tRef.current('toast.check_failed', { error: String(error) }), 'error');
    } finally {
      if (generation === session.current) {
        checkingWatchedRef.current = false;
        setCheckingWatched(false);
      }
    }
  }, [readPending, refreshDismissedWatches]);
  const handleEnterWatchedTab = useCallback(() => checkWatched(false), [checkWatched]);
  const handleCheckWatched = useCallback(() => checkWatched(true), [checkWatched]);

  const handleDismissWatchNotification = useCallback(
    async (appId: string, version: string) => {
      const key = normalizeId(appId);
      const generation = session.current;
      let confirmed: boolean;
      try {
        confirmed = await tauriApi.dismissWatchNotification(appId, version);
      } catch (e) {
        showToastRef.current(tRef.current('toast.watch_failed', { error: String(e) }), 'error');
        return;
      }
      if (generation !== session.current) return;
      noteChange(key);
      if (confirmed) {
        rememberDismissed(key, version);
        // 已读回包可能晚于新版本推送，只移除发起操作时的提醒。
        commitPending(pendingRef.current.filter(
          (n) => normalizeId(n.app_id) !== key || n.version !== version,
        ));
      } else {
        // 核心可能已写入新版本，但推送仍未到达；只回读目标项，不确认新版本。
        void readPending(() => tauriApi.getWatchNotifications(), { refresh: key }).catch(() => {});
      }
      void refreshDismissedWatches();
    },
    [commitPending, noteChange, readPending, refreshDismissedWatches, rememberDismissed],
  );

  const handleRestoreWatchNotification = useCallback(
    async (appId: string) => {
      const generation = session.current;
      await tauriApi.restoreWatchNotification(appId);
      if (generation !== session.current) return;
      dismissedRead.current++;
      dismissedVersions.current.delete(normalizeId(appId));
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
    handleCheckWatched,
    checkingWatched,
    handleDismissWatchNotification,
    handleRestoreWatchNotification,
  };
}
