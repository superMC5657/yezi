import { useCallback, useSyncExternalStore } from 'react';
import type { DownloadTaskItem } from '../types';
import { normalizeId } from './normalizeId';

type Listener = () => void;
type TaskProjection = (task: DownloadTaskItem | undefined) => unknown;
type TaskChange = (before: DownloadTaskItem | undefined, after: DownloadTaskItem | undefined) => boolean;
type DetailTask = Pick<DownloadTaskItem,
  'appId' | 'status' | 'mode' | 'isTampered' | 'isCancelling' | 'assetName' | 'requestedAsset' | 'downloadResult'
>;
const empty = () => undefined;
const noop = () => empty;

function sameListRow(a: DownloadTaskItem, b: DownloadTaskItem) {
  return a.appId === b.appId && a.rawAppId === b.rawAppId && a.appName === b.appName &&
    a.assetName === b.assetName && a.status === b.status && a.startedAt === b.startedAt && a.finishedAt === b.finishedAt;
}

function sameDetail(a?: DetailTask, b?: DetailTask) {
  if (!a || !b) return a === b;
  return a.appId === b.appId && a.status === b.status && a.mode === b.mode &&
    a.isTampered === b.isTampered && a.isCancelling === b.isCancelling &&
    a.assetName === b.assetName && a.requestedAsset === b.requestedAsset && a.downloadResult === b.downloadResult;
}

/** A single owner per shell instance. Only its consumers, not its owner, read byte frames. */
export function createDownloadTasksStore() {
  let tasks: DownloadTaskItem[] = [];
  let rows: DownloadTaskItem[] = [];
  let byId = new Map<string, DownloadTaskItem>();
  const detail = new Map<string, DetailTask>();
  let pending = '';
  const rowListeners = new Set<Listener>();
  const pendingListeners = new Set<Listener>();
  const watchers = new Map<string, Map<Listener, TaskChange>>();
  const subscribe = (group: Set<Listener>, fn: Listener) => {
    group.add(fn);
    return () => { group.delete(fn); };
  };
  const watchTask = (id: string, notify: Listener, changed: TaskChange) => {
    const bucket = watchers.get(id) ?? new Map();
    watchers.set(id, bucket);
    bucket.set(notify, changed);
    return () => {
      bucket.delete(notify);
      if (!bucket.size) watchers.delete(id);
    };
  };
  return {
    getTasks: () => tasks,
    getRows: () => rows,
    getTask: (id: string) => byId.get(id),
    getDetail: (id: string) => detail.get(id),
    getPending: () => pending,
    subscribeRows: (fn: Listener) => subscribe(rowListeners, fn),
    subscribePending: (fn: Listener) => subscribe(pendingListeners, fn),
    subscribeTask: (id: string, fn: Listener, project: TaskProjection) =>
      watchTask(id, fn, (previous, next) => !Object.is(project(previous), project(next))),
    subscribeDetail: (id: string, fn: Listener) =>
      watchTask(id, fn, (previous, next) => !sameDetail(previous, next)),
    update(change: (previous: DownloadTaskItem[]) => DownloadTaskItem[]) {
      const next = change(tasks);
      if (next === tasks) return;
      const previousById = byId;
      tasks = next;
      byId = new Map(next.map(task => [task.appId, task]));
      for (const task of next) {
        if (!sameDetail(detail.get(task.appId), task)) detail.set(task.appId, task);
      }
      for (const id of detail.keys()) if (!byId.has(id)) detail.delete(id);
      const rowsChanged = rows.length !== next.length || rows.some((row, i) => !sameListRow(row, next[i]));
      if (rowsChanged) rows = next;
      const nextPending = next.filter(t => t.pendingAttempt !== undefined)
        .map(t => JSON.stringify([t.appId, t.pendingAttempt])).join(',');
      const pendingChanged = pending !== nextPending;
      pending = nextPending;
      // Snapshot all updates before invoking a subscriber. A subscriber may read a different projection.
      for (const [id, bucket] of watchers) {
        const previous = previousById.get(id), current = byId.get(id);
        if (previous !== current) {
          for (const [notify, changed] of [...bucket]) {
            if (changed(previous, current)) notify();
          }
        }
      }
      if (rowsChanged) for (const notify of [...rowListeners]) notify();
      if (pendingChanged) for (const notify of [...pendingListeners]) notify();
    },
  };
}
export type DownloadTasksStore = ReturnType<typeof createDownloadTasksStore>;

export function useDownloadTask(store: DownloadTasksStore | undefined, appId: string) {
  const id = normalizeId(appId);
  const subscribe = useCallback((fn: Listener) => store?.subscribeTask(id, fn, task => task) ?? empty, [store, id]);
  return useSyncExternalStore(subscribe, () => store?.getTask(id), empty);
}

export function useDownloadTaskDetail(store: DownloadTasksStore | undefined, appId: string) {
  const id = normalizeId(appId);
  const subscribe = useCallback((fn: Listener) => store?.subscribeDetail(id, fn) ?? empty, [store, id]);
  return useSyncExternalStore(subscribe, () => store?.getDetail(id), empty);
}

const emptyRows: DownloadTaskItem[] = [];
const getEmptyRows = () => emptyRows;
export function useDownloadTaskRows(store?: DownloadTasksStore) {
  return useSyncExternalStore(store?.subscribeRows ?? noop, store?.getRows ?? getEmptyRows, getEmptyRows);
}
