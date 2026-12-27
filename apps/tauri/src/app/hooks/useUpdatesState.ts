import type { ReleaseTarget } from '../../types';
import { checkWarning } from '../../services/api/checkReport';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { createUpdateProgressStore } from '../../services/updateProgressStore';
import type { StartupSnapshot } from '../../services/api/settings';
import type { TFunction } from 'i18next';
import type {
  InstalledApp,
  UpdateItem,
  UpdateRule,
  ViewType,
} from '../../types';
import { tauriApi } from '../../services/api';
import { releaseChanged, installErrorMessage, installPendingKind, isAlreadyCurrent } from '../../services/api/installer';
import { normalizeId, normalizeIdLowerSet } from '../../services/normalizeId';
import type { CatalogListsStore } from './useCatalogLists';
import type { BatchInstallOutcome } from './useInstallState';
import { listenWindowEvent, newMountCtx, releaseMountCtx, trackSubscription, useLatestCallback, useLatestRef } from './mountCtx';
import { invalidateDetailMemoryCache } from './useDetailCacheSync';

interface UpdateInstallExecutor {
  applyUpdate: (id: string, assetName?: string, expectedVersion?: string, target?: ReleaseTarget) => Promise<void>;
  batchApplyUpdate: (id: string, expectedVersion: string, target?: ReleaseTarget) => Promise<BatchInstallOutcome>;
}

export interface RuleMutationOptions {
  /** 为 true 时不弹全局 Toast（如在规则管理弹窗内由页脚 InlineNotice 承接反馈）。 */
  silentToast?: boolean;
  /** 为 true 时失败继续向上抛错，供弹窗捕获并在行内展示。 */
  rethrowOnError?: boolean;
}

interface UseUpdatesStateParams {
  startupSnapshot?: Promise<StartupSnapshot>;
  catalogLists: Pick<CatalogListsStore, 'setApps' | 'setFullCatalogApps'>;
  setInstalledApps: React.Dispatch<React.SetStateAction<InstalledApp[]>>;
  searchQuery: string;
  currentView: ViewType;
  showToast: (msg: string, type?: 'info' | 'success' | 'warning' | 'error') => void;
  t: TFunction;
  /** 由 `useInstallState` 提供的受锁更新执行器（复用全局 installingRef 与无校验资产确认流）。 */
  installExecutor?: UpdateInstallExecutor;
  inventory?: InstalledApp[];
}

/** 更新与规则状态管理：收口更新列表、规则、检查进度与相关事件订阅。 */
export function useUpdatesState({
  startupSnapshot,
  catalogLists,
  setInstalledApps,
  searchQuery,
  currentView,
  showToast,
  t,
  installExecutor,
  inventory,
}: UseUpdatesStateParams) {
  const [rows, setUpdates] = useState<UpdateItem[]>([]);
  // IPC 回包和流式事件可能晚于卸载；所有展示、计数和批量执行只用当前列表的版本。
  const updates = useMemo(() => {
    if (!inventory) return rows;
    const versions = new Map(inventory.map((app) => [normalizeId(app.app_id), app.version.trim()]));
    return rows.filter((item) => versions.get(normalizeId(item.app_id)) === item.current_version.trim());
  }, [inventory, rows]);
  const ownsInventory = inventory !== undefined;
  const snapshotSeq = useRef(0);
  const session = useRef(0);
  const streamInvalidated = useRef(false);
  const rulesSeq = useRef(0);
  const [updateRules, setUpdateRules] = useState<UpdateRule[]>([]);
  const [isCheckingUpdates, setIsCheckingUpdates] = useState(false);
  const [isUpdatingAll, setIsUpdatingAll] = useState(false);
  const isUpdatingAllRef = useRef(false);
  const mounted = useRef(true);
  const [updateProgressStore] = useState(createUpdateProgressStore);
  const setUpdateCheckProgress = updateProgressStore.publish;

  const updatesRef = useLatestRef(updates);
  const searchQueryRef = useLatestRef(searchQuery);
  const showToastRef = useLatestRef(showToast);
  const tRef = useLatestRef(t);
  const installExecutorRef = useLatestRef(installExecutor);

  const refreshUpdatesSnapshotFromDb = useCallback(() => {
    const seq = ++snapshotSeq.current;
    void tauriApi.getCachedUpdates()
      .then((cached) => {
        if (mounted.current && seq === snapshotSeq.current && Array.isArray(cached)) setUpdates(cached);
      })
      .catch(() => undefined);
  }, []);

  // 初始加载快照 + 流式更新事件 + OAuth 切换重读 DB 快照
  useEffect(() => {
    mounted.current = true;
    const ctx = newMountCtx();
    const close = () => { mounted.current = false; };
    window.addEventListener('pagehide', close);
    const ruleRead = rulesSeq.current;
    if (startupSnapshot) {
      const updateRead = snapshotSeq.current;
      void startupSnapshot.then(snapshot => {
        if (!ctx.mounted) return;
        if (ruleRead === rulesSeq.current && Array.isArray(snapshot.update_rules)) setUpdateRules(snapshot.update_rules);
        if (updateRead === snapshotSeq.current && Array.isArray(snapshot.cached_updates)) setUpdates(snapshot.cached_updates);
      }).catch(() => {});
    } else {
      void tauriApi.getUpdateRules().then(rules => {
        if (ctx.mounted && ruleRead === rulesSeq.current) setUpdateRules(rules);
      }).catch(() => {});
      if (!ownsInventory) refreshUpdatesSnapshotFromDb();
    }


    trackSubscription(
      ctx,
      tauriApi.onUpdateItemFound((item) => {
        if (!ctx.mounted || streamInvalidated.current) return;
        ++snapshotSeq.current;
        invalidateDetailMemoryCache([item.app_id]);
        setUpdates((prev) => {
          const idx = prev.findIndex((u) => u.app_id.toLowerCase() === item.app_id.toLowerCase());
          if (idx >= 0) {
            const next = [...prev];
            next[idx] = item;
            return next;
          }
          return [...prev, item];
        });
      }),
    );

    trackSubscription(
      ctx,
      tauriApi.onUpdateCheckProgress((payload) => {
        if (!ctx.mounted) return;
        if (payload.checked === 0) streamInvalidated.current = false;
        setUpdateCheckProgress(payload);
      }),
    );

    trackSubscription(
      ctx,
      tauriApi.onUpdateCheckFinished(() => {
        if (!ctx.mounted) return;
        if (streamInvalidated.current) refreshUpdatesSnapshotFromDb();
        setIsCheckingUpdates(false);
        setUpdateCheckProgress(null);
      }),
    );

    let recovery: { generation: number; seq: number } | undefined;
    listenWindowEvent(ctx, 'yezi:recovery-started', (event) => {
      recovery = { generation: (event as CustomEvent<number>).detail, seq: snapshotSeq.current };
    });
    listenWindowEvent(ctx, 'yezi:replace-updates', (event) => {
      const { generation, rows } = (event as CustomEvent<{ generation: number; rows: UpdateItem[] }>).detail;
      if (recovery?.generation === generation && recovery.seq !== snapshotSeq.current) return;
      snapshotSeq.current += 1;
      setUpdates(rows);
    });
    const invalidateSnapshot = (id?: string) => {
      ++session.current;
      ++rulesSeq.current;
      streamInvalidated.current = true;
      setUpdates(prev => id ? prev.filter(item => normalizeId(item.app_id) !== normalizeId(id)) : []);
      refreshUpdatesSnapshotFromDb();
    };
    listenWindowEvent(ctx, 'yezi:catalog-synced', () => invalidateSnapshot());
    listenWindowEvent(ctx, 'yezi:update-invalidated', event => invalidateSnapshot((event as CustomEvent<string>).detail));
    listenWindowEvent(ctx, 'yezi:oauth-changed', (event) => {
      ++session.current;
      ++rulesSeq.current;
      if (!(event as CustomEvent).detail?.recovered) {
        setUpdates([]);
        refreshUpdatesSnapshotFromDb();
      }
    });

    return () => {
      window.removeEventListener('pagehide', close);
      close();
      snapshotSeq.current += 1;
      releaseMountCtx(ctx);
    };
  }, [ownsInventory, startupSnapshot, refreshUpdatesSnapshotFromDb]);

  // 集成域通过 onInventoryReady 在盘点落定后读快照；独立使用时由视图触发。
  useEffect(() => {
    if (currentView === 'installed' && !ownsInventory) refreshUpdatesSnapshotFromDb();
  }, [currentView, ownsInventory, startupSnapshot, refreshUpdatesSnapshotFromDb]);

  const handleInstalledAppRemoved = useCallback((id: string) => {
    const key = normalizeId(id);
    snapshotSeq.current += 1;
    setUpdates((prev) => prev.filter((u) => normalizeId(u.app_id) !== key));
  }, []);

  /**
   * 规则变更共享流水线：写规则 → 可选本地过滤 → 刷新 `updateRules` → 可选重拉 `updates` / 全量与搜索目录 → Toast。
   */
  const runRuleMutation = async (
    rpcCall: () => Promise<unknown>,
    opts: {
      removeUpdateId?: string;
      refreshUpdates?: boolean;
      refreshCatalog?: boolean;
      toastMsg: string;
      toastType?: 'info' | 'success';
      silentToast?: boolean;
      rethrowOnError?: boolean;
    },
  ): Promise<boolean> => {
    try {
      const revision = ++rulesSeq.current;
      ++snapshotSeq.current;
      await rpcCall();
      if (opts.removeUpdateId) {
        const key = normalizeId(opts.removeUpdateId);
        setUpdates((prev) => prev.filter((u) => normalizeId(u.app_id) !== key));
      }
      const rules = await tauriApi.getUpdateRules();
      if (revision === rulesSeq.current) setUpdateRules(rules);
      if (opts.refreshUpdates) {
        const { items: freshUpdates } = await tauriApi.checkForUpdates(false, true);
        if (revision === rulesSeq.current) setUpdates(freshUpdates);
      }
      if (opts.refreshCatalog) {
        const fullCatalog = await tauriApi.searchApps('');
        catalogLists.setFullCatalogApps(fullCatalog);
        const currentQuery = searchQueryRef.current;
        catalogLists.setApps(currentQuery.trim() ? await tauriApi.searchApps(currentQuery) : fullCatalog);
      }
      if (!opts.silentToast) {
        showToastRef.current(opts.toastMsg, opts.toastType ?? 'info');
      }
      return true;
    } catch (err) {
      if (!opts.silentToast) {
        showToastRef.current(tRef.current('rules.notice_save_failed', { error: String(err) }), 'error');
      }
      if (opts.rethrowOnError) throw err;
      return false;
    }
  };

  const handleApplyUpdate = useLatestCallback(async (id: string) => {
    const update = updatesRef.current.find(item => normalizeId(item.app_id) === normalizeId(id));
    if (!update && session.current > 0) return;
    if (installExecutorRef.current) {
      if (update?.release_target) await installExecutorRef.current.applyUpdate(id, undefined, update.latest_version, update.release_target);
      else await installExecutorRef.current.applyUpdate(id);
      return;
    }
    try {
      const updatedApp = await tauriApi.installApp(id, {
        mode: 'update', releaseTarget: update?.release_target, expectedVersion: update?.release_target?.tag,
      });
      const key = normalizeId(id);
      setInstalledApps((prev) => [...prev.filter((a) => normalizeId(a.app_id) !== key), updatedApp]);
      setUpdates((prev) => prev.filter((u) => normalizeId(u.app_id) !== key));
      showToastRef.current(tRef.current('toast.update_success', { name: updatedApp.app_name || id }), 'success');
    } catch (err) {
      if (releaseChanged(err)) window.dispatchEvent(new CustomEvent('yezi:update-invalidated', { detail: id }));
      const error = installErrorMessage(err, tRef.current('install_confirm.unverified_source'));
      showToastRef.current(tRef.current('toast.update_failed', { error }), 'error');
    }
  });

  const handleSkipVersion = useLatestCallback(async (
    id: string,
    version: string,
    opts?: RuleMutationOptions,
  ): Promise<boolean> => {
    return runRuleMutation(() => tauriApi.setAppSkipVersion(id, version), {
      removeUpdateId: id,
      toastMsg: tRef.current('toast.skip_version', { id, version }),
      ...opts,
    });
  });

  const handleClearRuleSkip = useLatestCallback(async (
    appId: string,
    opts?: RuleMutationOptions,
  ): Promise<boolean> => {
    return runRuleMutation(() => tauriApi.setAppSkipVersion(appId, null), {
      refreshUpdates: true,
      toastMsg: tRef.current('toast.restore_rules', { id: appId }),
      toastType: 'success',
      ...opts,
    });
  });

  const handleToggleRuleFrozen = useLatestCallback(async (
    appId: string,
    isFrozen: boolean,
    opts?: RuleMutationOptions,
  ): Promise<boolean> => {
    return runRuleMutation(() => tauriApi.setAppFrozen(appId, isFrozen), {
      refreshUpdates: true,
      toastMsg: isFrozen ? tRef.current('toast.rule_locked', { id: appId }) : tRef.current('toast.rule_unlocked', { id: appId }),
      ...opts,
    });
  });

  const handleToggleRuleHidden = useLatestCallback(async (
    appId: string,
    isHidden: boolean,
    opts?: RuleMutationOptions,
  ): Promise<boolean> => {
    return runRuleMutation(() => tauriApi.setAppHidden(appId, isHidden), {
      refreshUpdates: true,
      refreshCatalog: true,
      toastMsg: isHidden ? tRef.current('toast.rule_hidden', { id: appId }) : tRef.current('toast.rule_unhidden', { id: appId }),
      ...opts,
    });
  });

  const handleBatchUpdateAll = useLatestCallback(async (targets: UpdateItem[] = updatesRef.current) => {
    if (isUpdatingAllRef.current) return;
    isUpdatingAllRef.current = true;
    setIsUpdatingAll(true);
    try {
      let successCount = 0;
      let failCount = 0;
      let skipped = 0;
      let pending = 0;
      const updatedIds = new Set<string>();
      const executor = installExecutorRef.current;

      for (const u of targets) {
        if (!mounted.current) return;
        if (session.current > 0 && !updatesRef.current.some(item =>
          normalizeId(item.app_id) === normalizeId(u.app_id) && item.latest_version === u.latest_version &&
          JSON.stringify(item.release_target) === JSON.stringify(u.release_target))) {
          skipped++;
          continue;
        }
        try {
          if (executor) {
            const outcome = u.release_target
              ? await executor.batchApplyUpdate(u.app_id, u.latest_version, u.release_target)
              : await executor.batchApplyUpdate(u.app_id, u.latest_version);
            if (outcome === 'installed') {
              updatedIds.add(normalizeId(u.app_id));
              successCount++;
            } else if (outcome === 'pending') {
              pending++;
            } else {
              skipped++;
            }
          } else {
            const updatedApp = await tauriApi.installApp(u.app_id, {
              mode: 'update', expectedVersion: u.latest_version, releaseTarget: u.release_target,
            });
            const key = normalizeId(u.app_id);
            setInstalledApps((prev) => [...prev.filter((a) => normalizeId(a.app_id) !== key), updatedApp]);
            updatedIds.add(key);
            successCount++;
          }
        } catch (err) {
          if (isAlreadyCurrent(err)) {
            skipped++;
            updatedIds.add(normalizeId(u.app_id));
          } else if (releaseChanged(err)) {
            window.dispatchEvent(new CustomEvent('yezi:update-invalidated', { detail: u.app_id }));
            skipped++;
            showToastRef.current(`${u.app_id} · ${tRef.current('detail.install.release_changed')}`, 'warning');
          } else if (installPendingKind(err)) pending++; else failCount++;
        }
      }

      if (!mounted.current) return;
      setUpdates((prev) => prev.filter((u) => !updatedIds.has(normalizeId(u.app_id))));
      if (pending > 0) {
        showToastRef.current(tRef.current('toast.batch_with_pending', { success: successCount, failed: failCount, skipped, pending }), 'warning');
      } else if (failCount === 0 && skipped === 0) {
        showToastRef.current(tRef.current('toast.batch_update_success', { count: successCount }), 'success');
      } else {
        showToastRef.current(
          tRef.current('toast.batch_update_partial', { success: successCount, failed: failCount, skipped }),
          'warning',
        );
      }
    } finally {
      isUpdatingAllRef.current = false;
      if (mounted.current) setIsUpdatingAll(false);
    }
  });

  const handleCheckUpdates = useLatestCallback(async (
    countVisibleUpdatable?: (updates: UpdateItem[], rules: UpdateRule[]) => number,
    fromInventory = false,
  ) => {
    ++snapshotSeq.current;
    const ruleRead = ++rulesSeq.current;
    const generation = session.current;
    setIsCheckingUpdates(true);
    setUpdateCheckProgress({ checked: 0, total: 0, app_id: '', app_name: '' });
    try {
      const report = fromInventory
        ? await tauriApi.checkForUpdates(true, true)
        : await tauriApi.checkForUpdates(true);
      if (generation !== session.current) return;
      const freshUpdates = report.items;
      let displayed = freshUpdates;
      // 部分失败时核心已在提交事务内合并保留项。
      if (!report.unconfirmed) {
        try {
          const cached = await tauriApi.getCachedUpdates();
          if (Array.isArray(cached)) displayed = cached;
        } catch {
          // 缓存不可用时保留检查结果
        }
      }
      if (generation !== session.current) return;
      snapshotSeq.current += 1;
      setUpdates(displayed);
      invalidateDetailMemoryCache([
        ...freshUpdates.map((u) => u.app_id),
        ...displayed.map((u) => u.app_id),
      ]);
      let rules: UpdateRule[] = [];
      try {
        rules = await tauriApi.getUpdateRules();
        if (ruleRead === rulesSeq.current) setUpdateRules(rules);
      } catch {
        // 规则读取失败时按无规则计数
      }
      if (generation !== session.current) return;
      let visibleCount: number;
      if (countVisibleUpdatable) {
        visibleCount = countVisibleUpdatable(displayed, rules);
      } else {
        const hiddenIds = normalizeIdLowerSet(rules.filter((r) => r.is_hidden).map((r) => r.app_id));
        visibleCount = displayed.filter((u) => !hiddenIds.has(normalizeId(u.app_id))).length;
      }
      const warning = checkWarning(report, tRef.current);
      if (warning) {
        showToastRef.current(warning, 'warning');
      } else if (visibleCount === 0) {
        showToastRef.current(tRef.current('toast.all_latest'), 'success');
      } else {
        showToastRef.current(tRef.current('toast.updates_found', { count: visibleCount }), 'info');
      }
    } catch (e) {
      if (generation !== session.current) return;
      showToastRef.current(tRef.current('toast.check_failed', { error: String(e) }), 'error');
    } finally {
      setIsCheckingUpdates(false);
      setUpdateCheckProgress(null);
    }
  });

  return useMemo(() => ({
    updates,
    updateRules,
    isCheckingUpdates,
    isUpdatingAll,
    updateProgressStore,
    handleInstalledAppRemoved,
    refreshUpdatesSnapshotFromDb,
    handleApplyUpdate,
    handleSkipVersion,
    handleClearRuleSkip,
    handleToggleRuleFrozen,
    handleToggleRuleHidden,
    handleBatchUpdateAll,
    handleCheckUpdates,
  }), [
    updates, updateRules, isCheckingUpdates, isUpdatingAll, updateProgressStore,
    handleInstalledAppRemoved, refreshUpdatesSnapshotFromDb, handleApplyUpdate, handleSkipVersion,
    handleClearRuleSkip, handleToggleRuleFrozen, handleToggleRuleHidden, handleBatchUpdateAll,
    handleCheckUpdates,
  ]);
}
