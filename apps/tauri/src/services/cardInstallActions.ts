// A visible card may consult fresh local release metadata, but never starts a
// detail download. Execution performs its own capability check.
import { useCallback, useSyncExternalStore } from 'react';
import { tauriApi } from './api';
import { isTauri } from './api/client';
import { normalizeId } from './normalizeId';

type Entry = { at: number; allowed?: boolean };
const TTL_MS = 30_000;
const entries = new Map<string, Entry>();
const listeners = new Map<string, Set<() => void>>();
const requests = new Map<string, number>();
const queue = new Map<string, number>();
let generation = 0;
let scheduled = false;

async function readBatch(batch: [string, number][]) {
  let rows: Record<string, string> = {};
  try {
    rows = await tauriApi.cachedCardActions(batch.map(([id]) => id));
  } catch {
    // A failed or missing local lookup is unknown, not a denial.
  }
  for (const [id, stamp] of batch) {
    if (requests.get(id) !== stamp) continue;
    requests.delete(id);
    const action = rows?.[id];
    const allowed = action === undefined ? undefined : action === 'available' || action === 'requires_inspection';
    const previous = entries.get(id)?.allowed;
    // Keep insertion order by most recent read, for bounded eviction below.
    entries.delete(id);
    entries.set(id, { at: Date.now(), allowed });
    if (previous !== allowed) listeners.get(id)?.forEach(notify => notify());
  }
  for (const id of entries.keys()) {
    if (entries.size <= 1024) break;
    if (!listeners.has(id)) entries.delete(id);
  }
}

function schedule(id: string, force = false) {
  if (!isTauri || !id) return;
  const entry = entries.get(id);
  if (!force && (requests.has(id) || (entry && Date.now() - entry.at < TTL_MS))) return;
  const stamp = ++generation;
  requests.set(id, stamp);
  queue.set(id, stamp);
  if (scheduled) return;
  scheduled = true;
  queueMicrotask(() => {
    scheduled = false;
    const batch = [...queue.entries()];
    queue.clear();
    for (let i = 0; i < batch.length; i += 128) void readBatch(batch.slice(i, i + 128));
  });
}

function refreshVisible() {
  for (const id of listeners.keys()) schedule(id, true);
}

const unknown = () => undefined;

export function useCardInstallAction(rawId: string): boolean | undefined {
  const id = normalizeId(rawId);
  const subscribe = useCallback((notify: () => void) => {
    if (!isTauri || !id) return () => {};
    if (!listeners.size) window.addEventListener('focus', refreshVisible);
    const set = listeners.get(id) ?? new Set<() => void>();
    listeners.set(id, set);
    set.add(notify);
    schedule(id);
    return () => {
      set.delete(notify);
      if (!set.size) listeners.delete(id);
      if (!listeners.size) window.removeEventListener('focus', refreshVisible);
    };
  }, [id]);
  return useSyncExternalStore(subscribe, () => entries.get(id)?.allowed, unknown);
}
