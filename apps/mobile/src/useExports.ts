import { useRef, useState } from 'react';
import { CMD, tauriInvoke } from './commands';
import { newAttempt, useTaskSnapshot } from './useTaskSnapshot';

/** One release file on its way to a place the user picks. Unrelated to APK downloads and installs. */
export interface ExportTask {
  attempt_id: string;
  app_id: string;
  file_key: string;
  file_name: string;
  release_repo: string;
  version: string;
  status: 'downloading' | 'ready' | 'saving' | 'saved' | 'cancelled' | 'failed' | 'blocked';
  received: number;
  total: number | null;
  sha256: string | null;
  digest: 'pending' | 'verified' | 'unverified' | 'mismatch' | 'conflict' | 'unavailable';
  reason: string | null;
}

interface Snapshot { revision: number; tasks: ExportTask[] }

const snapshot = () => tauriInvoke<Snapshot>(CMD.exports, 8_000);

const working = (task: ExportTask) => task.status === 'downloading' || task.status === 'saving';

export function useExports(ready: boolean) {
  const { snapshot: state, writeSnapshot, readFailed, reload } =
    useTaskSnapshot(ready, snapshot, row => row.tasks.some(working), 'yezi://exports-changed');
  const [pending, setPending] = useState(new Set<string>());
  const writing = useRef(new Set<string>());
  const [errors, setErrors] = useState(new Map<string, unknown>());

  async function write(key: string, send: () => Promise<Snapshot>) {
    if (writing.current.has(key)) return;
    writing.current.add(key);
    setPending(new Set(writing.current));
    setErrors(current => {
      const next = new Map(current);
      next.delete(key);
      return next;
    });
    try {
      await writeSnapshot(send);
    } catch (error) {
      setErrors(current => new Map(current).set(key, error));
      reload();
    } finally {
      writing.current.delete(key);
      setPending(new Set(writing.current));
    }
  }

  return {
    ready, tasks: state?.tasks, readFailed, reload, pending, errors,
    start(appId: string, fileKey: string, previous?: ExportTask) {
      return write(fileKey, () => tauriInvoke<Snapshot>(CMD.startExport, 12_000, {
        request: { appId, fileKey, attemptId: newAttempt(), previousAttemptId: previous?.attempt_id ?? null },
      }));
    },
    // Saving waits for the user, so stopping it must not wait for that call. It keeps the file, unlike a discard.
    cancel: (task: ExportTask) => write('cancel:' + task.attempt_id, () =>
      tauriInvoke<Snapshot>(task.status === 'saving' ? CMD.stopSaving : CMD.cancelExport, 12_000, { request: { attemptId: task.attempt_id } })),
    save: (task: ExportTask) => write(task.file_key, () =>
      tauriInvoke<Snapshot>(CMD.saveExport, null, { request: { attemptId: task.attempt_id } })),
  };
}

export type Exports = ReturnType<typeof useExports>;
