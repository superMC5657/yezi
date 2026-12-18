import { useSyncExternalStore } from 'react';
import type { UpdateCheckProgressPayload } from '../types';

type Listener = () => void;
const none = () => null;
const noop = () => () => {};
export function createUpdateProgressStore() {
  let value: UpdateCheckProgressPayload | null = null;
  const listeners = new Set<Listener>();
  return {
    getSnapshot: () => value,
    subscribe(fn: Listener) { listeners.add(fn); return () => { listeners.delete(fn); }; },
    publish(next: UpdateCheckProgressPayload | null) {
      if (value === next) return;
      value = next;
      for (const fn of [...listeners]) fn();
    },
  };
}
export type UpdateProgressStore = ReturnType<typeof createUpdateProgressStore>;

export function useUpdateCheckProgress(store?: UpdateProgressStore) {
  return useSyncExternalStore(store?.subscribe ?? noop, store?.getSnapshot ?? none, none);
}
