import { useEffect } from 'react';
import type { TFunction } from 'i18next';
import type { AppSummary, OAuthUser } from '../../types';
import { applyRuntimeConfigOverride } from '../../config/projectConfig';
import { tauriApi } from '../../services/api';
import {
  ensureIconReadySubscription,
  preloadTop30Icons,
  subscribeIconWrites,
} from '../../services/iconStore';
import { patchSearchListCacheIcon } from '../../services/search/searchListCache';
import { forgetPrivateStarredQueries } from '../../services/starred/starredMemory';
import { normalizeIdLowerSet } from '../../services/normalizeId';
import { annotateIsCataloged, buildCatalogIdSet, prepareRecentViews, restampLocalMarks } from '../selectors';
import { adoptEchoInWindow } from './useSearchState';
import type { CatalogListsStore } from './useCatalogLists';
import { listenWindowEvent, newMountCtx, releaseMountCtx, trackSubscription, useLatestRef } from './mountCtx';

interface UseAppSubscriptionsParams {
  catalogLists: Pick<
    CatalogListsStore,
    | 'appsRef'
    | 'fullCatalogAppsRef'
    | 'setApps'
    | 'setFullCatalogApps'
    | 'setRecentlyViewedApps'
    | 'patchIcons'
    | 'findById'
  >;
  searchContext: {
    currentSearchIdRef: React.MutableRefObject<string>;
    activeQuery?: string;
  };
  /** 本地收录合并行（含 source/status，供最近浏览黄标叠加；仅搬标记）。 */
  localApps?: readonly AppSummary[];
  library: {
    setFavoriteIds: React.Dispatch<React.SetStateAction<Set<string>>>;
    setOAuthUser: React.Dispatch<React.SetStateAction<OAuthUser | null>>;
    applyPersistedSettings: (persisted: Record<string, string>, source?: 'startup') => void;
  };
  notify: {
    showToast: (msg: string, type?: 'info' | 'success' | 'warning' | 'error') => void;
    t: TFunction;
  };
}

/** 应用级订阅总线：负责目录同步、图标写入分发、库初始快照加载及 OAuth/导入刷新。 */
export function useAppSubscriptions({
  catalogLists,
  searchContext,
  localApps,
  library,
  notify,
}: UseAppSubscriptionsParams) {
  const {
    appsRef,
    fullCatalogAppsRef,
    setApps,
    setFullCatalogApps,
    setRecentlyViewedApps,
    patchIcons,
    findById,
  } = catalogLists;
  const { currentSearchIdRef, activeQuery } = searchContext;
  const { setFavoriteIds, setOAuthUser, applyPersistedSettings } = library;

  const applyPersistedSettingsRef = useLatestRef(applyPersistedSettings);
  const showToastRef = useLatestRef(notify.showToast);
  const tRef = useLatestRef(notify.t);
  const localAppsRef = useLatestRef(localApps);
  const activeQueryRef = useLatestRef(activeQuery);

  // 初始加载 + 目录同步 + 唯一 `yezi://icon-ready` 订阅
  useEffect(() => {
    const startupCtx = newMountCtx();
    let catalogLoadSeq = 0;
    const reloadCatalogApps = (restampRecents: boolean, replayQuery = false) => {
      const seq = ++catalogLoadSeq;
      tauriApi.searchApps('').then((nextApps) => {
        if (!startupCtx.mounted || seq !== catalogLoadSeq) return;
        const query = activeQueryRef.current;
        if (!query) {
          setApps(nextApps);
        } else if (replayQuery) {
          // 设置页仍可能保留首页的搜索词。只刷新本地结果，不切换视图或重启在线搜索。
          const searchId = currentSearchIdRef.current;
          const current = () => startupCtx.mounted && seq === catalogLoadSeq
            && query === activeQueryRef.current && searchId === currentSearchIdRef.current;
          void tauriApi.searchApps(query).then((rows) => {
            if (current()) setApps(rows);
          }).catch(() => {
            if (!current()) return;
            const ids = new Set(nextApps.map((row) => row.id));
            setApps((prev) => prev.filter((row) => ids.has(row.id)));
          });
        }
        setFullCatalogApps(nextApps);
        if (restampRecents) {
          const catalogIds = buildCatalogIdSet(nextApps);
          const currentLocal = localAppsRef.current;
          setRecentlyViewedApps((prev) => {
            if (prev.length === 0) return prev;
            let changed = false;
            const next = prev.map((r) => {
              const n = annotateIsCataloged(r, catalogIds, currentLocal);
              if (n !== r) changed = true;
              return n;
            });
            return changed ? next : prev;
          });
        }
        preloadTop30Icons(
          nextApps
            .slice(0, 30)
            .filter((a) => a.icon)
            .map((a) => ({ id: a.id, owner: a.owner, repo: a.repo, icon: a.icon })),
        );
      });
    };

    let liveSyncReceived = false;
    const dispatchCatalogSynced = () => {
      window.dispatchEvent(new CustomEvent('yezi:catalog-synced'));
      window.dispatchEvent(new CustomEvent('yezi:custom-apps-changed'));
    };

    reloadCatalogApps(true);
    const catalogSyncedReady = tauriApi.onCatalogSynced(() => {
      if (!startupCtx.mounted) return;
      liveSyncReceived = true;
      dispatchCatalogSynced();
    });
    trackSubscription(startupCtx, catalogSyncedReady);
    catalogSyncedReady
      .then(() => (startupCtx.mounted ? tauriApi.consumeStartupCatalogSynced() : false))
      .then((pending) => {
        if (pending && startupCtx.mounted && !liveSyncReceived) {
          dispatchCatalogSynced();
        }
      })
      .catch(() => {});

    tauriApi.getFavorites().then((favs) => {
      if (startupCtx.mounted) setFavoriteIds(normalizeIdLowerSet(favs));
    });
    tauriApi
      .getRecentlyViewedApps()
      .then((recents) => {
        if (!startupCtx.mounted) return;
        const withLocal = prepareRecentViews(recents, fullCatalogAppsRef.current, appsRef.current, localAppsRef.current);
        setRecentlyViewedApps(withLocal);
      })
      .catch(() => {});

    tauriApi.getRuntimeConfig?.().then((cfg) => applyRuntimeConfigOverride(cfg)).catch(() => {});

    tauriApi.getSettings().then((persisted) => {
      if (startupCtx.mounted) applyPersistedSettingsRef.current(persisted, 'startup');
    }).catch(() => {
      // 读取失败时不以空的默认列表覆盖数据库中的额外源。
    });

    const handleCatalogSynced = () => {
      reloadCatalogApps(true, true);
    };
    listenWindowEvent(startupCtx, 'yezi:catalog-synced', handleCatalogSynced);

    const unsubIconWrites = subscribeIconWrites(({ targets, icon }) => {
      for (const t of targets) {
        try {
          patchSearchListCacheIcon(t, icon);
        } catch {
          // 缓存写透失败不阻塞列表
        }
        patchIcons(t, icon);
      }
    });
    startupCtx.cleanups.push(unsubIconWrites);

    startupCtx.cleanups.push(
      ensureIconReadySubscription(tauriApi.onIconReady, {
        onBeforeAdmit: (payload) => {
          const raw = (payload ?? {}) as unknown as Record<string, unknown>;
          const asStr = (v: unknown): string | undefined => (typeof v === 'string' ? v : undefined);
          const ctx = (raw['context'] ?? null) as {
            kind?: string;
            search_id?: string;
          } | null;
          const incomingKind = (ctx && typeof ctx.kind === 'string' ? ctx.kind : '').trim().toLowerCase();
          const incomingSid =
            (ctx && typeof ctx.search_id === 'string' && ctx.search_id
              ? ctx.search_id
              : asStr(raw['search_id'])) ?? '';
          adoptEchoInWindow(currentSearchIdRef, incomingKind, incomingSid);
        },
        getCurrentSearchId: () => currentSearchIdRef.current,
        getCurrentIcon: (tid) => findById(tid)?.icon,
      }),
    );

    return () => {
      releaseMountCtx(startupCtx);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // 本地收录就绪/清空后重标已渲染的最近浏览行
  useEffect(() => {
    if (!localApps) return;
    const baseCatalog =
      fullCatalogAppsRef.current.length > 0 ? fullCatalogAppsRef.current : appsRef.current;
    const catalogIds = buildCatalogIdSet(baseCatalog);
    setRecentlyViewedApps((prev) => restampLocalMarks(prev, catalogIds, localApps));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [localApps]);

  // OAuth 登录态 + 备份导入刷新
  useEffect(() => {
    const ctx = newMountCtx();
    const loadOAuthUser = () => {
      tauriApi
        .getOAuthUser()
        .then((u) => {
          if (ctx.mounted) setOAuthUser(u);
        })
        .catch(() => {
          if (ctx.mounted) setOAuthUser(null);
        });
    };
    loadOAuthUser();
    const handleOAuthChanged = () => {
      loadOAuthUser();
    };
    trackSubscription(
      ctx,
      tauriApi.onOAuthExpired(() => {
        forgetPrivateStarredQueries();
        if (ctx.mounted) {
          showToastRef.current(tRef.current('toast.github_auth_expired'), 'warning');
          loadOAuthUser();
          window.dispatchEvent(new CustomEvent('yezi:oauth-changed'));
        }
      }),
    );

    const handleDataImported = async () => {
      try {
        const [persisted, favs] = await Promise.all([
          tauriApi.getSettings(),
          tauriApi.getFavorites(),
        ]);
        if (!ctx.mounted) return;
        applyPersistedSettingsRef.current(persisted);
        setFavoriteIds(normalizeIdLowerSet(favs));
      } catch {
        // 忽略：后端未就绪时保持现状
      }
    };
    listenWindowEvent(ctx, 'yezi:oauth-changed', handleOAuthChanged);
    listenWindowEvent(ctx, 'yezi:data-imported', handleDataImported);
    return () => {
      releaseMountCtx(ctx);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
}
