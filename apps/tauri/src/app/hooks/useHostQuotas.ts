import { useEffect, useState } from 'react';
import { tauriApi } from '../../services/api';
import type { HostQuota, StartupSnapshot } from '../../services/api/settings';
import { newMountCtx, releaseMountCtx, trackSubscription } from './mountCtx';

const EMPTY: readonly HostQuota[] = [];

function makeQuotaStore() {
  let rows = EMPTY;
  const subscribers = new Set<() => void>();
  const apply = (items: readonly HostQuota[], replace: boolean) => {
    if (!replace && items.length === 0) return;
    const merged = new Map((replace ? EMPTY : rows).map((row) => [row.host.toLowerCase(), row]));
    for (const item of items) {
      const host = item.host.toLowerCase();
      if (item.rate_limit_remaining == null && item.rate_limit_limit == null && item.rate_limit_reset == null) {
        merged.delete(host);
      } else {
        merged.set(host, item);
      }
    }
    rows = [...merged.values()].sort((a, b) => a.host.localeCompare(b.host));
    subscribers.forEach((listener) => listener());
  };
  return {
    getSnapshot: () => rows,
    subscribe: (listener: () => void) => {
      subscribers.add(listener);
      return () => { subscribers.delete(listener); };
    },
    merge: (items: readonly HostQuota[]) => apply(items, false),
    replace: (items: readonly HostQuota[]) => apply(items, true),
  };
}

export type QuotaStore = ReturnType<typeof makeQuotaStore>;

export function useHostQuotas(startup: Promise<StartupSnapshot> | undefined) {
  const [store] = useState(makeQuotaStore);
  useEffect(() => {
    if (!tauriApi.onQuotaUpdated && !startup) return;
    const ctx = newMountCtx();
    const liveHosts = new Set<string>();
    let recoveryGeneration = 0;
    let completedRecovery = 0;
    let recovered = false;
    const listening = tauriApi.onQuotaUpdated?.((quota) => {
      if (!ctx.mounted) return;
      liveHosts.add(quota.host.toLowerCase());
      store.merge([quota]);
    });
    if (listening) trackSubscription(ctx, listening);
    const recovery = tauriApi.onResyncSnapshot?.(snapshot => {
      if (!ctx.mounted || snapshot.generation < recoveryGeneration || snapshot.generation <= completedRecovery) return;
      recoveryGeneration = snapshot.generation;
      if (snapshot.pending) return;
      completedRecovery = snapshot.generation;
      if (Array.isArray(snapshot.host_quotas)) {
        recovered = true;
        store.replace(snapshot.host_quotas);
      }
    });
    if (recovery) trackSubscription(ctx, recovery);
    // Listen before applying the possibly older startup frame; a live host wins per host.
    const hydrate = (rows: HostQuota[] | undefined) => {
      if (ctx.mounted && !recovered && Array.isArray(rows)) {
        store.merge(rows.filter((row) => !liveHosts.has(row.host.toLowerCase())));
      }
    };
    if (startup) {
      void Promise.all([listening?.catch(() => {}), startup])
        .then(([, snapshot]) => hydrate(snapshot.host_quotas)).catch(() => {});
    } else {
      void (listening?.catch(() => {}) ?? Promise.resolve())
        .then(() => ctx.mounted ? tauriApi.listHostQuotas?.() : undefined)
        .then(hydrate).catch(() => {});
    }
    return () => releaseMountCtx(ctx);
  }, [startup, store]);
  return store;
}
