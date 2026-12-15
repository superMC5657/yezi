import { tauriApi } from './api';
import type { RepositoryStar } from './api/social';

type Receipt = { id: string; authKey: string; snapshot: RepositoryStar };
const subscribers = new Set<(receipt: Receipt) => void>();

export function subscribeRepositoryStar(listener: (receipt: Receipt) => void) {
  subscribers.add(listener);
  return () => { subscribers.delete(listener); };
}

/** Fan out the same Core receipt even if its originating detail has already closed. */
export async function repositoryStar(id: string, authKey: string, desired?: boolean) {
  const snapshot = await tauriApi.repositoryStar(id, desired);
  if (snapshot) {
    subscribers.forEach((notify) => notify({ id, authKey, snapshot }));
  }
  return snapshot;
}
