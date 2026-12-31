import { useCallback, useEffect, useRef, useState } from 'react';

export function newAttempt() {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, '0')).join('');
}

export function useApkSnapshot<Snapshot extends { revision: number }>(
  ready: boolean, fetchSnapshot: () => Promise<Snapshot>, poll: (snapshot: Snapshot) => boolean,
) {
  const [snapshot, setSnapshot] = useState<Snapshot>();
  const [readFailed, setReadFailed] = useState(false);
  const reload = useRef<() => void>(undefined);
  const running = !!snapshot && poll(snapshot);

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
    function pause() {
      disposed = true;
      window.removeEventListener('yezi://downloads-changed', read);
      window.removeEventListener('yezi://catalog-changed', read);
      window.removeEventListener('orientationchange', read);
      document.removeEventListener('visibilitychange', read);
    }
    function resume() {
      disposed = false;
      window.addEventListener('yezi://downloads-changed', read);
      window.addEventListener('yezi://catalog-changed', read);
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
  }, [ready, accept, fetchSnapshot]);

  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => reload.current?.(), 2_000);
    return () => window.clearInterval(timer);
  }, [running]);

  return { snapshot, accept, readFailed, reload: useCallback(() => reload.current?.(), []) };
}
