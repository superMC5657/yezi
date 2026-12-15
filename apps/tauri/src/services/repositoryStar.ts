import { tauriApi } from './api';
import type { RepositoryStar } from './api/social';

type Receipt = { id: string; authKey: string; snapshot: RepositoryStar };
const subscribers = new Set<(receipt: Receipt) => void>();
const pending = new Map<string, { write: boolean; request: Promise<RepositoryStar> }>();

export function subscribeRepositoryStar(listener: (receipt: Receipt) => void) {
  subscribers.add(listener);
  return () => { subscribers.delete(listener); };
}

/** Fan out the same Core receipt even if its originating detail has already closed. */
export async function repositoryStar(id: string, authKey: string, desired?: boolean) {
  const key = JSON.stringify([authKey, id.toLowerCase()]);
  const current = pending.get(key);
  // A detail opened during a write must not issue a competing, pre-write read.
  if (current?.write) return current.request;
  const request = tauriApi.repositoryStar(id, desired);
  pending.set(key, { write: desired !== undefined, request });
  try {
    const snapshot = await request;
    if (snapshot && pending.get(key)?.request === request) {
      subscribers.forEach((notify) => notify({ id, authKey, snapshot }));
    }
    return snapshot;
  } finally {
    if (pending.get(key)?.request === request) pending.delete(key);
  }
}
