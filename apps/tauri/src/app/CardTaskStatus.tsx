import { createContext, useCallback, useContext, useLayoutEffect, useMemo, useState, useSyncExternalStore } from 'react';
import type { PropsWithChildren } from 'react';
import type { DownloadTaskItem } from '../types';
import { normalizeId } from '../services/normalizeId';
import type { DownloadTasksStore } from '../services/downloadTasksStore';

type Phase = ReturnType<typeof compactPhase>;
function compactPhase(task: DownloadTaskItem | undefined) {
  if (!task) return;
  if (task.isTampered) return 'card_task.blocked';
  switch (task.status) {
    case 'error': return task.mode === 'install' ? 'card_task.install_failed'
      : task.mode === 'update' ? 'card_task.update_failed' : 'installed.download_status_failed';
    case 'install_needs_verification': return 'card_task.check';
    case 'restart_required': return 'card_task.restart';
    case 'installing': return 'app.installing';
    case 'downloading':
      if (task.isCancelling) return 'installed.download_status_cancelling';
      if (task.fileVerdict === 'verified') return 'detail.install.hash_verified';
      if (task.fileVerdict === 'completed_unverified') return 'card_task.transferred';
      if (task.isVerifying) return 'installed.download_status_verifying';
      return task.totalBytes > 0 ? Math.min(100, Math.floor(100 * task.downloadedBytes / task.totalBytes))
        : 'detail.install.downloading';
  }
}

const review = new Set<Phase>(['card_task.blocked', 'card_task.install_failed', 'card_task.update_failed',
  'installed.download_status_failed', 'card_task.check', 'card_task.restart']);
export function cardTaskAction(phase: Phase) {
  return phase === undefined ? undefined : review.has(phase) ? 'detail' : 'installing';
}

// Scope the subscription to this app instance and this app id. Dispatching each
// byte frame to every card would repeatedly repaint an unrelated catalog.
function channel() {
  let tasks: ReadonlyMap<string, DownloadTaskItem> = new Map();
  const watchers = new Map<string, Set<() => void>>();
  return {
    phase: (id: string) => compactPhase(tasks.get(id)),
    publish(next: ReadonlyMap<string, DownloadTaskItem>) {
      const prev = tasks;
      tasks = next;
      for (const [id, task] of next) {
        const old = prev.get(id);
        if (task !== old && compactPhase(old) !== compactPhase(task)) watchers.get(id)?.forEach(fn => fn());
      }
      for (const id of prev.keys())
        if (!next.has(id) && compactPhase(prev.get(id)) !== undefined) watchers.get(id)?.forEach(fn => fn());
    },
    subscribe(id: string, fn: () => void) {
      const set = watchers.get(id) ?? new Set();
      watchers.set(id, set);
      set.add(fn);
      return () => { set.delete(fn); if (!set.size) watchers.delete(id); };
    },
  };
}
const Context = createContext<Pick<ReturnType<typeof channel>, 'phase' | 'subscribe'> | null>(null);
export function CardTaskProvider({ tasks, store, children }: PropsWithChildren<{
  tasks?: ReadonlyMap<string, DownloadTaskItem>;
  store?: DownloadTasksStore;
}>) {
  const [staticSource] = useState(channel);
  const source = useMemo(() => store ? {
    phase: (id: string) => compactPhase(store.getTask(id)),
    subscribe: (id: string, notify: () => void) => store.subscribeTask(id, notify, compactPhase),
  } : staticSource, [store, staticSource]);
  useLayoutEffect(() => { if (tasks) staticSource.publish(tasks); }, [staticSource, tasks]);
  return <Context.Provider value={source}>{children}</Context.Provider>;
}
const empty = () => undefined;
export function useCardTaskPhase(appId: string): Phase {
  const id = normalizeId(appId), source = useContext(Context);
  const subscribe = useCallback((notify: () => void) => source?.subscribe(id, notify) ?? empty, [source, id]);
  return useSyncExternalStore(subscribe, () => source?.phase(id), empty);
}
