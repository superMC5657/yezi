import { tauriApi } from './api';
import type { RepositoryStar } from './api/social';
import { normalizeId } from './normalizeId';

type Status = { snapshot?: RepositoryStar; pending: boolean; write: boolean; unavailable: boolean };
type Change = Status & { id: string; authKey: string };
const subscribers = new Set<(change: Change) => void>();
const requests = new Map<string, { write: boolean; request: Promise<RepositoryStar> }>();
const states = new Map<string, Status>();
let viewer: string | undefined;

export function repositoryStarStatus(id: string, authKey: string) {
  return viewer === authKey ? states.get(normalizeId(id)) : undefined;
}

export function subscribeRepositoryStar(authKey: string, listener: (change: Change) => void) {
  if (viewer !== authKey) {
    // Clearing the requests also invalidates A → B → A completions.
    viewer = authKey;
    requests.clear();
    states.clear();
  }
  subscribers.add(listener);
  return () => { subscribers.delete(listener); };
}

/** The window, not an individual detail, owns the Core request and last confirmed display state. */
export async function repositoryStar(id: string, authKey: string, desired?: boolean) {
  const key = normalizeId(id);
  if (viewer === undefined) viewer = authKey;
  if (viewer !== authKey) return;
  const current = requests.get(key);
  if (current?.write) return current.request;
  const write = desired !== undefined;
  const previous = states.get(key)?.snapshot;
  const publish = (state: Status) => {
    states.set(key, state);
    subscribers.forEach((notify) => notify({ id, authKey, ...state }));
  };
  const request = tauriApi.repositoryStar(id, desired);
  requests.set(key, { write, request });
  publish({ pending: true, write, snapshot: previous, unavailable: false });
  let confirmed: RepositoryStar | undefined;
  try {
    const result = await request;
    if (result && typeof result.starred === 'boolean') {
      confirmed = { ...result, stars: result.stars ?? previous?.stars ?? null };
    }
    return result;
  } finally {
    if (requests.get(key)?.request === request) {
      requests.delete(key);
      const snapshot = confirmed ?? previous;
      publish({ pending: false, write: false, snapshot, unavailable: !snapshot });
    }
  }
}
