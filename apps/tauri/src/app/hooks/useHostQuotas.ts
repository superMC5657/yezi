import { useEffect, useState } from 'react';
import { tauriApi } from '../../services/api';
import type { HostQuota, StartupSnapshot } from '../../services/api/settings';
import { newMountCtx, releaseMountCtx, trackSubscription } from './mountCtx';

const EMPTY: readonly HostQuota[] = [];

function makeQuotaStore() {
  let rows = EMPTY;
  const subscribers = new Set<() => void>();
  return {
    getSnapshot: () => rows,
    subscribe: (listener: () => void) => {
      subscribers.add(listener);
      return () => { subscribers.delete(listener); };
    },
    merge: (items: readonly HostQuota[]) => {
      if (items.length === 0) return;
      const merged = new Map(rows.map((row) => [row.host, row]));
      items.forEach((item) => merged.set(item.host, item));
      rows = [...merged.values()].sort((a, b) => a.host.localeCompare(b.host));
      subscribers.forEach((listener) => listener());
    },
  };
}

export type QuotaStore = ReturnType<typeof makeQuotaStore>;

export function useHostQuotas(startup: Promise<StartupSnapshot> | undefined) {
  const [store] = useState(makeQuotaStore);
  useEffect(() => {
    if (!tauriApi.onQuotaUpdated && !startup) return;
    const ctx = newMountCtx();
    const liveHosts = new Set<string>();
    const listening = tauriApi.onQuotaUpdated?.((quota) => {
      if (!ctx.mounted) return;
      liveHosts.add(quota.host);
      store.merge([quota]);
    });
    if (listening) trackSubscription(ctx, listening);
    // Listen before applying the possibly older startup frame; a live host wins per host.
    const hydrate = (rows: HostQuota[] | undefined) => {
      if (ctx.mounted && Array.isArray(rows)) {
        store.merge(rows.filter((row) => !liveHosts.has(row.host)));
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
