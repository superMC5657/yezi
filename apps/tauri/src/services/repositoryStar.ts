import { tauriApi } from './api';
import type { LaunchpadPulseItem } from '../types';
import type { RepositoryStar } from './api/social';
import { normalizeId } from './normalizeId';

type Status = { snapshot?: Pick<RepositoryStar, 'stars' | 'starred'>; pending: boolean; write: boolean; unavailable: boolean };
type Change = Pick<Status, 'pending' | 'unavailable'> & {
  id: string;
  authKey: string;
  receipt?: RepositoryStar;
};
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

function publish(id: string, authKey: string, state: Status, receipt?: RepositoryStar) {
  states.set(normalizeId(id), state);
  // A failure ends the spinner; its retained snapshot is not a new card receipt.
  const { pending, unavailable } = state;
  subscribers.forEach((notify) => notify({ id, authKey, pending, unavailable, receipt }));
}

/**
 * Capture request identities at dispatch. Only a verified viewer observation can
 * retire an earlier read. A write, or a read started later, keeps its own ticket.
 */
export function beginRepositoryStarPulse(authKey: string) {
  const atDispatch = new Map(requests);
  return (pulse: LaunchpadPulseItem): boolean => {
    if (viewer !== authKey) return false;
    if (authKey === '0') return pulse.viewer_has_starred == null;
    const key = normalizeId(pulse.id);
    const pending = requests.get(key);
    if (pending) {
      if (pending.write || pending !== atDispatch.get(key) || pulse.viewer_has_starred == null) return false;
      requests.delete(key);
    }
    const previous = states.get(key)?.snapshot;
    const starred = pulse.viewer_has_starred ?? previous?.starred;
    if (starred !== undefined && (pulse.viewer_has_starred != null || pulse.stars != null)) {
      publish(pulse.id, authKey, {
        snapshot: { starred, stars: pulse.stars ?? previous?.stars ?? null },
        pending: false, write: false, unavailable: false,
      });
    }
    return true;
  };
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
  const request = tauriApi.repositoryStar(id, desired);
  requests.set(key, { write, request });
  publish(id, authKey, { pending: true, write, snapshot: previous, unavailable: false });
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
      publish(id, authKey, { pending: false, write: false, snapshot, unavailable: !snapshot }, confirmed);
    }
  }
}
