import { useCallback, useEffect, useRef, useState } from 'react';
import { useDocumentEffect } from './useDocumentEffect';

export function newAttempt() {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, '0')).join('');
}

export function useTaskSnapshot<Snapshot extends { revision: number }>(
  ready: boolean, fetchSnapshot: () => Promise<Snapshot>, poll: (snapshot: Snapshot) => boolean,
  event = 'yezi://downloads-changed',
) {
  const [snapshot, setSnapshot] = useState<Snapshot>();
  const [readFailed, setReadFailed] = useState(false);
  const reload = useRef<() => void>(undefined);
  const running = ready && !!snapshot && poll(snapshot);

  // Events and command receipts can race. Only the core orders attempts and their terminal states.
  const latest = useRef(-1);
  const accept = useCallback((next: Snapshot) => {
    if (!reload.current || next.revision < latest.current) return;
    setReadFailed(false);
    if (next.revision === latest.current) return;
    latest.current = next.revision;
    setSnapshot(next);
  }, []);

  useDocumentEffect(() => {
    if (!ready) {
      latest.current = -1;
      setSnapshot(undefined);
      setReadFailed(false);
      return () => {};
    }
    let disposed = false;
    let reading = false;
    let queued = false;
    async function read() {
      if (disposed || document.hidden) return;
      if (reading) { queued = true; return; }
      reading = true;
      const revision = latest.current;
      try {
        const next = await fetchSnapshot();
        if (disposed) return;
        accept(next);
      } catch {
        if (!disposed && revision === latest.current) setReadFailed(true);
      } finally {
        reading = false;
        if (queued) { queued = false; void read(); }
      }
    }
    reload.current = read;
    window.addEventListener(event, read);
    window.addEventListener('yezi://catalog-changed', read);
    window.addEventListener('orientationchange', read);
    document.addEventListener('visibilitychange', read);
    void read();
    return () => {
      disposed = true;
      window.removeEventListener(event, read);
      window.removeEventListener('yezi://catalog-changed', read);
      window.removeEventListener('orientationchange', read);
      document.removeEventListener('visibilitychange', read);
      reload.current = undefined;
    };
  }, [ready, accept, fetchSnapshot, event]);

  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => reload.current?.(), 2_000);
    return () => window.clearInterval(timer);
  }, [running]);

  async function writeSnapshot(send: () => Promise<Snapshot>) {
    const reader = reload.current;
    if (!reader) return;
    try {
      const next = await send();
      if (reload.current === reader) accept(next);
    } catch (error) {
      if (reload.current === reader) throw error;
    }
    // A restored document owns its own projection, even when its first read failed.
    if (reload.current !== reader) reload.current?.();
  }

  return { snapshot: ready ? snapshot : undefined, writeSnapshot, readFailed: ready && readFailed, reload: useCallback(() => reload.current?.(), []) };
}
