import { useCallback, useEffect, useRef, useState } from 'react';
import { CMD, tauriInvoke } from './commands';

interface ApkFacts {
  package_name: string;
  version_code: number;
  version_name: string | null;
  signer_sha256: string[];
  min_sdk: number;
  split: boolean;
  native_abis: string[];
  device_sdk: number;
  device_abis: string[];
  system_version: string;
}

export interface DownloadTask {
  app_id: string;
  selection_key: string;
  attempt_id: string;
  release_repo: string;
  version: string;
  file_name: string;
  package_name: string;
  status: 'downloading' | 'inspecting' | 'cancelled' | 'interrupted' | 'failed' | 'blocked'
    | 'verified' | 'completed_unverified';
  received: number;
  total: number | null;
  sha256: string | null;
  digest: 'pending' | 'verified' | 'completed_unverified' | 'mismatch' | 'unavailable' | 'conflict';
  reason: string | null;
  facts: ApkFacts | null;
}

interface Snapshot {
  revision: number;
  tasks: DownloadTask[];
}

export function active(task: DownloadTask) {
  return task.status === 'downloading' || task.status === 'inspecting';
}

function newAttempt() {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, '0')).join('');
}

const api = {
  snapshot: () => tauriInvoke<Snapshot>(CMD.downloads, 8_000),
  start: (appId: string, selectionKey: string, previousAttemptId?: string) =>
    tauriInvoke<Snapshot>(CMD.startDownload, 12_000, { request: { appId, selectionKey, attemptId: newAttempt(), previousAttemptId: previousAttemptId ?? null } }),
  cancel: (attemptId: string) =>
    tauriInvoke<Snapshot>(CMD.cancelDownload, 12_000, { request: { attemptId } }),
};

export const downloadMessages = {
  selection_changed: '文件选择已失效，请刷新详情并重新选择。',
  no_space: '设备可用空间不足，请释放空间后重试。',
};

function feedback(error: unknown) {
  switch (error) {
    case 'selection_changed':
    case 'no_space': return downloadMessages[error];
    case 'digest_unavailable': return '缺少官方校验记录，请刷新详情后重试。';
    case 'storage_failed': return '无法保存任务，请检查可用空间。';
    case 'already_started': return '已有下载任务，请查看最新进度。';
    case 'device_unknown': return '无法读取设备信息，请稍后重试。';
    default: return '无法确认操作结果，请查看最新任务。';
  }
}

interface Failure { previous?: string; selection?: string; message: string; refresh: boolean }

export function useDownloads(ready: boolean) {
  const [snapshot, setSnapshot] = useState<Snapshot>();
  const [readFailed, setReadFailed] = useState(false);
  const [pending, setPending] = useState(new Set<string>());
  const writing = useRef(new Set<string>());
  const [errors, setErrors] = useState(new Map<string, Failure>());
  const reload = useRef<() => void>(undefined);
  const running = snapshot?.tasks.some(active);

  // Events and command receipts can race. Only the core orders attempts and their terminal states.
  const latest = useRef(-1);
  const accept = useCallback((next: Snapshot) => {
    if (next.revision < latest.current) return;
    setReadFailed(false);
    if (next.revision === latest.current) return;
    latest.current = next.revision;
    setSnapshot(next);
  }, []);

  useEffect(() => {
    if (!ready) return;
    let disposed = false;
    let reading = false;
    let queued = false;
    async function read() {
      if (disposed || document.hidden) return;
      if (reading) { queued = true; return; }
      reading = true;
      const revision = latest.current;
      try {
        const next = await api.snapshot();
        if (disposed) return;
        accept(next);
      } catch {
        if (!disposed && revision === latest.current) setReadFailed(true);
      } finally {
        reading = false;
        if (queued) { queued = false; void read(); }
      }
    }
    function pause() {
      disposed = true;
      window.removeEventListener('yezi://downloads-changed', read);
      window.removeEventListener('orientationchange', read);
      document.removeEventListener('visibilitychange', read);
    }
    function resume() {
      disposed = false;
      window.addEventListener('yezi://downloads-changed', read);
      window.addEventListener('orientationchange', read);
      document.addEventListener('visibilitychange', read);
      void read();
    }
    reload.current = read;
    resume();
    window.addEventListener('pagehide', pause);
    window.addEventListener('pageshow', resume);
    return () => {
      pause();
      reload.current = undefined;
      window.removeEventListener('pagehide', pause);
      window.removeEventListener('pageshow', resume);
    };
  }, [ready, accept]);

  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => reload.current?.(), 2_000);
    return () => window.clearInterval(timer);
  }, [running]);

  async function write(id: string, action: (previous?: string) => Promise<Snapshot>, selection?: string) {
    if (writing.current.has(id)) return;
    writing.current.add(id);
    setPending(new Set(writing.current));
    setErrors(current => {
      const next = new Map(current);
      next.delete(id);
      return next;
    });
    const previous = snapshot?.tasks.find(task => task.app_id === id)?.attempt_id;
    try {
      accept(await action(previous));
    } catch (error) {
      setErrors(current => new Map(current).set(id, {
        previous, selection, message: feedback(error),
        refresh: error === 'selection_changed' || error === 'digest_unavailable',
      }));
      reload.current?.();
    } finally {
      writing.current.delete(id);
      setPending(new Set(writing.current));
    }
  }

  return {
    tasks: snapshot?.tasks,
    readFailed,
    reload: () => reload.current?.(),
    pending,
    error(id: string, task?: DownloadTask, selection?: string | null) {
      const failure = errors.get(id);
      if (!failure || failure.previous !== task?.attempt_id) return;
      if (failure.selection ? failure.selection === selection : task && active(task)) return failure;
    },
    start: (id: string, key: string) => write(id, previous => api.start(id, key, previous), key),
    cancel: (task: DownloadTask) => write(task.app_id, () => api.cancel(task.attempt_id)),
  };
}

export type Downloads = ReturnType<typeof useDownloads>;
