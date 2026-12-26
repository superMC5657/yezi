import { useEffect, useRef } from 'react';
import type { TFunction } from 'i18next';
import type { AppSummary, OAuthUser } from '../../types';
import { applyRuntimeConfigOverride } from '../../config/projectConfig';
import { tauriApi } from '../../services/api';
import type { StartupSnapshot } from '../../services/api/settings';
import {
  ensureIconReadySubscription,
  preloadTop30Icons,
  subscribeIconWrites,
} from '../../services/iconStore';
import { patchSearchListCacheIcon } from '../../services/search/searchListCache';
import { forgetPrivateStarredQueries, noteStarredLogin } from '../../services/starred/starredMemory';
import { hydrateRecentViewsMask } from '../../services/recentViewsMask';
import { normalizeIdLowerSet } from '../../services/normalizeId';
import { annotateIsCataloged, buildCatalogIdSet, prepareRecentViews, restampLocalMarks } from '../selectors';
import { buildVerifiedCatalogIdSet, stampRecentVerification } from '../selectorsCatalog';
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
    | 'recentReads'
    | 'findById'
  >;
  searchContext: {
    currentSearchIdRef: React.MutableRefObject<string>;
    activeQuery?: string;
    localResultSeqRef: React.MutableRefObject<number>;
  };
  /** 本地收录合并行（含 source/status，供最近浏览黄标叠加；仅搬标记）。 */
  localApps?: readonly AppSummary[];
  library: {
    setFavoriteIds: React.Dispatch<React.SetStateAction<Set<string>>>;
    setOAuthUser: React.Dispatch<React.SetStateAction<OAuthUser | null>>;
    startupSnapshot?: Promise<StartupSnapshot>;
    favoriteWrites?: React.RefObject<Map<string, number>>;
    captureSettingsSnapshot: (source?: 'startup') => (persisted: Record<string, string>) => void;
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
    recentReads,
    findById,
  } = catalogLists;
  const { currentSearchIdRef, activeQuery, localResultSeqRef } = searchContext;
  const { setFavoriteIds, setOAuthUser, captureSettingsSnapshot, startupSnapshot, favoriteWrites } = library;

  const startupAuthRead = useRef<Promise<OAuthUser | null> | undefined>(undefined);
  const captureSettingsSnapshotRef = useLatestRef(captureSettingsSnapshot);
  const showToastRef = useLatestRef(notify.showToast);
  const tRef = useLatestRef(notify.t);
  const localAppsRef = useLatestRef(localApps);
  const activeQueryRef = useLatestRef(activeQuery);

  // 初始加载 + 目录同步 + 唯一 `yezi://icon-ready` 订阅
  useEffect(() => {
    const startupCtx = newMountCtx();
    let catalogLoadSeq = 0;
    let catalogSnapshot: AppSummary[] | undefined;
    const reloadCatalogApps = (restampRecents: boolean, replayQuery = false) => {
      const seq = ++catalogLoadSeq;
      const localSeq = replayQuery ? ++localResultSeqRef.current : localResultSeqRef.current;
      const setCatalogRows = (nextApps: AppSummary[]) => {
        catalogSnapshot = nextApps;
        setFullCatalogApps(nextApps);
        if (restampRecents) {
          const catalogIds = buildCatalogIdSet(nextApps);
          const verifiedIds = buildVerifiedCatalogIdSet(nextApps);
          const currentLocal = localAppsRef.current;
          setRecentlyViewedApps((prev) => {
            if (prev.length === 0) return prev;
            let changed = false;
            const next = prev.map((r) => {
              const n = annotateIsCataloged(stampRecentVerification(r, verifiedIds), catalogIds, currentLocal);
              if (n !== r) changed = true;
              return n;
            });
            return changed ? next : prev;
          });
        }
      };
      tauriApi.searchApps('').then((nextApps) => {
        if (!startupCtx.mounted || seq !== catalogLoadSeq) return;
        const query = activeQueryRef.current;
        if (localSeq === localResultSeqRef.current) {
          if (!query) {
            setApps(nextApps);
          } else if (replayQuery) {
            // 设置页仍可能保留首页的搜索词。只刷新本地结果，不切换视图或重启在线搜索。
            const current = () => startupCtx.mounted && seq === catalogLoadSeq
              && query === activeQueryRef.current && localSeq === localResultSeqRef.current;
            void tauriApi.searchApps(query).then((rows) => {
              if (current()) setApps(rows);
            }).catch(() => {
              if (!current()) return;
              const ids = new Set(nextApps.map((row) => row.id));
              setApps((prev) => prev.filter((row) => ids.has(row.id)));
            });
          }
        }
        setCatalogRows(nextApps);
        preloadTop30Icons(
          nextApps
            .slice(0, 30)
            .filter((a) => a.icon)
            .map((a) => ({ id: a.id, owner: a.owner, repo: a.repo, icon: a.icon })),
        );
      }).catch(() => {
        if (!startupCtx.mounted || seq !== catalogLoadSeq) return;
        if (localSeq === localResultSeqRef.current) setApps([]);
        setCatalogRows([]);
        showToastRef.current(tRef.current('settings.catalog_refresh_failed'), 'error');
      });
    };

    let liveSyncReceived = false;
    let deliveredStartupToken: number | undefined;
    const dispatchCatalogSynced = () => {
      window.dispatchEvent(new CustomEvent('yezi:catalog-synced'));
      window.dispatchEvent(new CustomEvent('yezi:custom-apps-changed'));
    };

    reloadCatalogApps(true);
    const deliverStartup = (token: number) => {
      if (deliveredStartupToken !== token) {
        deliveredStartupToken = token;
        dispatchCatalogSynced();
      }
      void tauriApi.acknowledgeStartupCatalogSync(token).catch(() => {});
    };

    const catalogSyncedReady = tauriApi.onCatalogSynced((token) => {
      if (!startupCtx.mounted) return;
      liveSyncReceived = true;
      if (startupSnapshot && token !== undefined) deliverStartup(token);
      else dispatchCatalogSynced();
    });
    trackSubscription(startupCtx, catalogSyncedReady);
    if (startupSnapshot) {
      void Promise.all([catalogSyncedReady, startupSnapshot]).then(async ([, snapshot]) => {
        if (!startupCtx.mounted) return;
        // Sync can finish after the early bootstrap read but before the listener is ready.
        const token = snapshot.startup_catalog_sync_token ?? await tauriApi.getStartupCatalogSyncToken();
        if (token == null || !startupCtx.mounted) return;
        if (token > (deliveredStartupToken ?? 0)) deliverStartup(token);
      }).catch(() => {});
    } else {
      // Independently mounted consumers without a bootstrap promise retain the old API.
      catalogSyncedReady
        .then(() => (startupCtx.mounted ? tauriApi.consumeStartupCatalogSynced() : false))
        .then((pending) => {
          if (pending && startupCtx.mounted && !liveSyncReceived) dispatchCatalogSynced();
        })
        .catch(() => {});
    }

    const startupRead = ++recentReads.started;
    const runtimeConfigReady = Promise.resolve(tauriApi.getRuntimeConfig?.())
      .then((config) => {
        if (startupCtx.mounted) applyRuntimeConfigOverride(config);
      })
      .catch(() => {});

    const optionsReady = Promise.all([hydrateRecentViewsMask(), runtimeConfigReady]).then(() => {
      // 限额写入本身不会触发渲染。详情已刷新时，按当前列表重新应用遮罩并刷新展示。
      if (startupCtx.mounted && recentReads.applied > startupRead) {
        setRecentlyViewedApps((prev) => prepareRecentViews(prev, catalogSnapshot, appsRef.current, localAppsRef.current));
      }
    });
    void Promise.all([tauriApi.getRecentlyViewedApps(), optionsReady])
      .then(([recents]) => {
        if (!startupCtx.mounted || recentReads.applied > startupRead) return;
        const withLocal = prepareRecentViews(recents, catalogSnapshot, appsRef.current, localAppsRef.current);
        recentReads.applied = startupRead;
        setRecentlyViewedApps(withLocal);
      })
      .catch(() => {});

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
    let authRead = 0;
    let lastGeneration = 0;
    let pendingAuth: { generation: number; read: number } | undefined;
    const notifyRecoveredSession = () => {
      window.dispatchEvent(new CustomEvent('yezi:oauth-changed', { detail: { recovered: true } }));
    };
    const applyOAuthUser = (user: OAuthUser | null, recovered = false) => {
      const changed = noteStarredLogin(user && !user.is_expired ? user.login : undefined);
      // 快照也能单独带来换号。同步作废搜索、趋势、图标等在途请求，沿用已恢复的身份。
      if (recovered && changed) notifyRecoveredSession();
      setOAuthUser(user);
    };
    const loadOAuthUser = (startup = false) => {
      const read = ++authRead;
      const request = (startup && startupAuthRead.current) || tauriApi.getOAuthUser();
      if (startup) startupAuthRead.current = request;
      request.then((user) => {
        if (ctx.mounted && read === authRead) applyOAuthUser(user);
      }).catch(() => {}).finally(() => {
        if (startupAuthRead.current === request) startupAuthRead.current = undefined;
      });
    };
    if (startupSnapshot) {
      const read = ++authRead;
      void startupSnapshot.then(snapshot => {
        if (!ctx.mounted || authRead !== read
          || snapshot.generation < Math.max(lastGeneration, pendingAuth?.generation ?? 0)) return;
        if (snapshot.oauth_user !== undefined) applyOAuthUser(snapshot.oauth_user);
        if (snapshot.oauth_refresh_needed) loadOAuthUser();
      }).catch(() => {});
    } else {
      loadOAuthUser(true);
    }
    const handleOAuthChanged = (event: Event) => {
      forgetPrivateStarredQueries();
      if (!(event as CustomEvent).detail?.recovered) loadOAuthUser();
    };
    trackSubscription(
      ctx,
      tauriApi.onOAuthExpired((recovered) => {
        if (!ctx.mounted) return;
        if (recovered) {
          // Even when the account has logged in again, forget caches from the old session.
          notifyRecoveredSession();
          return;
        }
        if (ctx.mounted) {
          showToastRef.current(tRef.current('toast.github_auth_expired'), 'warning');
          window.dispatchEvent(new CustomEvent('yezi:oauth-changed'));
        }
      }),
    );

    trackSubscription(ctx, tauriApi.onResyncSnapshot((snap) => {
      if (!ctx.mounted || snap.generation <= lastGeneration || snap.generation < (pendingAuth?.generation ?? 0)) return;
      if (snap.pending) {
        pendingAuth = { generation: snap.generation, read: authRead };
        window.dispatchEvent(new CustomEvent('yezi:recovery-started', { detail: snap.generation }));
        return;
      }
      lastGeneration = snap.generation;
      if ((pendingAuth?.generation !== snap.generation || pendingAuth.read === authRead) && snap.oauth_user !== undefined) {
        ++authRead;
        applyOAuthUser(snap.oauth_user, true);
      }
      if (Array.isArray(snap.cached_updates)) {
        window.dispatchEvent(new CustomEvent('yezi:replace-updates', { detail: { generation: snap.generation, rows: snap.cached_updates } }));
      }
    }));

    let snapshotRead = 0;
    const reloadLibrary = (source?: 'startup') => {
      const read = ++snapshotRead;
      const current = () => ctx.mounted && read === snapshotRead;
      const applySettings = captureSettingsSnapshotRef.current(source);
      const startup = source === 'startup' ? startupSnapshot : undefined;
      const before = new Map(favoriteWrites?.current);
      const settingsRead = startup ? startup.then(snapshot => snapshot.settings) : tauriApi.getSettings();
      void settingsRead.then(persisted => {
        if (current() && persisted !== undefined) applySettings(persisted);
      }).catch(() => {});
      const favoritesRead = startup ? startup.then(snapshot => snapshot.favorites) : tauriApi.getFavorites();
      void favoritesRead.then(favs => {
        if (!current() || !Array.isArray(favs)) return;
        if (!favoriteWrites) {
          setFavoriteIds(normalizeIdLowerSet(favs));
          return;
        }
        setFavoriteIds(prev => {
          const next = normalizeIdLowerSet(favs);
          for (const [key, serial] of favoriteWrites.current) {
            if (before.get(key) === serial) continue;
            if (prev.has(key)) next.add(key);
            else next.delete(key);
          }
          return next;
        });
      }).catch(() => {});
    };
    listenWindowEvent(ctx, 'yezi:oauth-changed', handleOAuthChanged);
    listenWindowEvent(ctx, 'yezi:data-imported', () => { loadOAuthUser(); reloadLibrary(); });
    reloadLibrary('startup');
    return () => {
      releaseMountCtx(ctx);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
}
