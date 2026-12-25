/**
 * 收录草稿域 hook：后端草稿列表、本地库摘要与移入抑制集派生、写盘重拉，
 * 以及收录页依赖的协议白名单单飞查询与 Issue 预填获取。
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import i18n from '../../i18n';
import type { AppSummary } from '../../types';
import { tauriApi } from '../../services/api';
import type { StartupSnapshot } from '../../services/api/settings';
import type { LicenseAllowlistResult } from '../../services/api/catalog';
import {
  entryFromWire,
  entryToCollectedSummary,
  itemToWire,
  type DraftEntry,
  type DraftEntryWire,
  type DraftItem,
} from '../../services/custom';
import { isLocalLibraryStatus, rowAliasKeys } from '../selectors';

/** 演示站：无后端持久化与系统浏览器，Issue 预填缺席，收录页据此显示「仅桌面端」提示。 */
const DEMO_MODE = Boolean(import.meta.env.VITE_DEMO);

const CUSTOM_APPS_CHANGED_EVENT = 'yezi:custom-apps-changed';

interface UseCustomAppsOptions {
  /** 缺省取构建期 `VITE_DEMO`。 */
  demoMode?: boolean;
  startupSnapshot?: Promise<StartupSnapshot>;
}

/**
 * 归一许可名单响应：门禁开 + 空名单视为无效快照（等价加载失败，不拿空名单误拦提交）。
 */
function normalizeGate(raw: LicenseAllowlistResult | null | undefined): LicenseAllowlistResult | null {
  const allowed = Array.isArray(raw?.allowed)
    ? raw.allowed.filter((s): s is string => typeof s === 'string')
    : [];
  if (raw?.enabled !== false && allowed.length === 0) return null;
  return { enabled: raw?.enabled !== false, allowed };
}

export function useCustomApps(options: UseCustomAppsOptions = {}) {
  const demoMode = options.demoMode ?? DEMO_MODE;
  // 收录草稿后端列表（null = 未加载/非 Tauri 预览）。
  const [customApps, setCustomApps] = useState<DraftEntry[] | null>(null);

  const reloadSeqRef = useRef(0);
  const reloadCustomApps = useCallback(async (startup?: Promise<StartupSnapshot>) => {
    const seq = ++reloadSeqRef.current;
    try {
      const wires = await (startup ? startup.then(snapshot => snapshot.custom_apps) : tauriApi.listCustomApps(true));
      if (seq !== reloadSeqRef.current || !Array.isArray(wires)) return null;
      setCustomApps(wires.map(entryFromWire));
      setMovedInIds((prev) => (prev.size === 0 ? prev : new Set<string>()));
      return null;
    } catch (error) {
      // 读取失败不擦掉已确认或刚提交的记录。
      return { error };
    }
  }, []);

  // 乐观移入 id（归一小写）：移入当刻即隐藏收录入口，不依赖后端往返。
  const [movedInIds, setMovedInIds] = useState<ReadonlySet<string>>(() => new Set<string>());

  // 挂载拉取并监听跨视图草稿变更事件（事件可携带 `detail.id` 作乐观移入）。
  useEffect(() => {
    void reloadCustomApps(options.startupSnapshot);
    const onChanged = (e: Event) => {
      const id = (e as CustomEvent<{ id?: unknown } | undefined>).detail?.id;
      const keys = rowAliasKeys({ id });
      if (keys.length > 0) {
        setMovedInIds((prev) => {
          if (keys.every((k) => prev.has(k))) return prev;
          const next = new Set(prev);
          for (const k of keys) next.add(k);
          return next;
        });
      }
      void reloadCustomApps();
    };
    window.addEventListener(CUSTOM_APPS_CHANGED_EVENT, onChanged);
    return () => {
      ++reloadSeqRef.current;
      window.removeEventListener(CUSTOM_APPS_CHANGED_EVENT, onChanged);
    };
  }, [reloadCustomApps, options.startupSnapshot]);

  // 侧栏「收录」角标按平台过滤口径由 `useAppSelectors().pendingFilteredCount` 派生。
  const customAppEntries = useMemo(() => customApps ?? undefined, [customApps]);

  // 移入收录入口抑制集：后端全量草稿 id（含 owner/repo 别名）+ 乐观移入 id。
  const customIds = useMemo<ReadonlySet<string>>(() => {
    const out = new Set<string>(movedInIds);
    for (const e of customApps ?? []) {
      for (const k of rowAliasKeys({ id: e.id, owner: e.item?.owner, repo: e.item?.repo })) {
        out.add(k);
      }
    }
    return out;
  }, [customApps, movedInIds]);

  // 先应用已落盘的单条回执。列表刷新失败时仍保留此次变更。
  const commitChange = useCallback(async (id: string, entry?: DraftEntry) => {
    setCustomApps((entries) => {
      const rest = (entries ?? []).filter((e) => e.id !== id);
      return entry ? [entry, ...rest] : rest;
    });
    const refreshFailure = await reloadCustomApps();
    window.dispatchEvent(new CustomEvent('yezi:catalog-synced'));
    return { refreshFailure };
  }, [reloadCustomApps]);
  const commitEntry = useCallback(async (wire: DraftEntryWire) => {
    const entry = entryFromWire(wire);
    return { entry, ...await commitChange(entry.id, entry) };
  }, [commitChange]);
  const writeDraftAndReload = useCallback(
    async (write: () => Promise<DraftEntryWire>) => commitEntry(await write()),
    [commitEntry],
  );

  const handleSaveCustomApp = useCallback(
    (draft: DraftItem, sourceId: string | null, versionToken = '') =>
      writeDraftAndReload(() => tauriApi.saveCustomApp(
        itemToWire(draft),
        sourceId === draft.id ? { edit: versionToken } : 'create',
      )),
    [writeDraftAndReload],
  );
  /** 按仓库地址新建草稿：成功时与其他写入一样带回条目与重拉结果，其余情况原样返回。 */
  const handleDraftFromRepo = useCallback(async (repo: string) => {
    const result = await tauriApi.draftFromRepo(repo);
    return result.status === 'created'
      ? { status: result.status, ...(await commitEntry(result.entry)) }
      : result;
  }, [commitEntry]);
  const handleDeleteCustomApp = useCallback(
    async (id: string, versionToken: string) => {
      if (!await tauriApi.deleteCustomApp(id, versionToken)) {
        await reloadCustomApps();
        throw new Error(i18n.t('pending.entry_changed'));
      }
      return commitChange(id);
    },
    [commitChange, reloadCustomApps],
  );
  const handleMarkCustomSubmitted = useCallback(
    (id: string, prUrl: string) => writeDraftAndReload(() => tauriApi.markCustomSubmitted(id, prUrl)),
    [writeDraftAndReload],
  );
  const handleCollectLocalApp = useCallback(
    (id: string) => writeDraftAndReload(() => tauriApi.collectLocalApp(id)),
    [writeDraftAndReload],
  );
  const handleWithdrawSubmitted = useCallback(
    (id: string) => writeDraftAndReload(() => tauriApi.withdrawSubmitted(id)),
    [writeDraftAndReload],
  );
  const handleRevertCollectedApp = useCallback(
    (id: string) => writeDraftAndReload(() => tauriApi.revertCollectedApp(id)),
    [writeDraftAndReload],
  );

  // 协议白名单单飞查询：并发调用共用一次请求；失败或无效快照返回 null（fail-closed）并允许下次重试。
  const licenseGateRequestRef = useRef<Promise<LicenseAllowlistResult | null> | null>(null);
  const loadLicenseGate = useCallback((): Promise<LicenseAllowlistResult | null> => {
    if (licenseGateRequestRef.current) return licenseGateRequestRef.current;
    const request = (async () => {
      try {
        const gate = normalizeGate(await tauriApi.getLicenseAllowlist());
        if (!gate) licenseGateRequestRef.current = null;
        return gate;
      } catch {
        licenseGateRequestRef.current = null;
        return null;
      }
    })();
    licenseGateRequestRef.current = request;
    return request;
  }, []);

  // Issue 预填（单条 URL / JSON 载荷）：演示站缺席。
  const getPrUrl = useMemo(
    () => (demoMode ? undefined : (id: string) => tauriApi.getCustomAppPrUrl(id)),
    [demoMode],
  );
  const getPrPayload = useMemo(
    () => (demoMode ? undefined : (id: string) => tauriApi.getCustomAppPrPayload(id)),
    [demoMode],
  );

  // 本地库合并流：仅库内成员（collected 系 + 已提交 submitted）且未归档进入首页/分类（可搜可装，橘黄 local 徽标）。
  const localLibrarySummaries = useMemo(() => {
    const out: Array<AppSummary & { status: string; archived: boolean }> = [];
    for (const e of customApps ?? []) {
      if (e.archived || !isLocalLibraryStatus(e.status)) continue;
      out.push(entryToCollectedSummary(e));
    }
    return out;
  }, [customApps]);

  return useMemo(() => ({
    customApps,
    customAppEntries,
    customIds,
    localLibrarySummaries,
    handleSaveCustomApp,
    handleDraftFromRepo,
    handleDeleteCustomApp,
    handleMarkCustomSubmitted,
    handleCollectLocalApp,
    handleWithdrawSubmitted,
    handleRevertCollectedApp,
    loadLicenseGate,
    getPrUrl,
    getPrPayload,
  }), [
    customApps, customAppEntries, customIds, localLibrarySummaries, handleSaveCustomApp,
    handleDraftFromRepo, handleDeleteCustomApp, handleMarkCustomSubmitted, handleCollectLocalApp, handleWithdrawSubmitted,
    handleRevertCollectedApp, loadLicenseGate, getPrUrl, getPrPayload,
  ]);
}

export type CustomAppsStore = ReturnType<typeof useCustomApps>;
