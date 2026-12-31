import { useEffect, useRef, useState } from 'react';
import { commands, type DeviceInfo, type StartupSnapshot } from './commands';

interface State {
  catalogRevision: number;
  snapshot?: StartupSnapshot;
  readFailed: boolean;
  offline: boolean;
  refresh: 'local' | 'pending' | 'synced' | 'failed';
  device?: DeviceInfo | null;
}

const initial: State = { catalogRevision: 0, readFailed: false, refresh: 'local', offline: false };

export function mergeSnapshot(previous: StartupSnapshot | undefined, next: StartupSnapshot) {
  return {
    generation: next.generation,
    apps: next.apps ?? previous?.apps,
    host_quotas: next.host_quotas ?? previous?.host_quotas,
  };
}

// One controller per document. Foreground and rotation only re-read local state.
function attach(publish: (state: State) => void, previous?: State) {
  let state: State = {
    ...initial, snapshot: previous?.snapshot, offline: !navigator.onLine,
    catalogRevision: previous ? previous.catalogRevision + 1 : 0,
  };
  let disposed = false;
  let readId = 0;
  let reconnectPending = previous?.offline === true && navigator.onLine;
  let deviceId = 0;
  let started = false;

  function update(patch: Partial<State>) {
    state = { ...state, ...patch };
    publish(state);
  }

  async function device() {
    const id = ++deviceId;
    update({ device: undefined });
    const result = await commands.device().catch(() => null);
    if (!disposed && id === deviceId) update({ device: result });
  }

  async function refresh(reason: Parameters<typeof commands.refresh>[0]) {
    if (state.refresh === 'pending') return;
    reconnectPending = false;
    update({ refresh: 'pending' });
    try {
      await commands.refresh(reason);
      if (!disposed) update({ refresh: 'synced' });
    } catch {
      if (disposed) return;
      update({ refresh: 'failed' });
      // Connectivity can return before the interrupted request reports failure.
      if (reconnectPending && !state.offline) void refresh('reconnect');
    }
  }

  async function read() {
    const id = ++readId;
    try {
      const next = await commands.startup();
      if (disposed || readId !== id || next.generation < (state.snapshot?.generation ?? 0)) return;
      update({ snapshot: mergeSnapshot(state.snapshot, next), readFailed: next.apps == null });
      if (started || next.apps == null) return;
      started = true;
      if (!state.offline) void refresh(reconnectPending ? 'reconnect' : 'startup');
    } catch {
      if (!disposed && readId === id) update({ readFailed: true });
    }
  }

  function resume() {
    if (document.hidden) return;
    void read();
  }

  function offline() {
    update({ offline: true });
  }

  function online() {
    if (!state.offline) return;
    update({ offline: false });
    if (!started || state.refresh === 'pending') reconnectPending = true;
    else void refresh('reconnect');
  }

  function retry() {
    if (!started || state.readFailed || state.refresh === 'pending') void read();
    else void refresh('manual');
  }

  const unsubscribe = commands.listenCatalog(() => {
    update({ catalogRevision: state.catalogRevision + 1 });
    void read();
  });
  void read();
  void device();
  window.addEventListener('orientationchange', resume);
  document.addEventListener('visibilitychange', resume);
  window.addEventListener('offline', offline);
  window.addEventListener('online', online);
  return {
    retry,
    device,
    currentState: () => state,
    dispose() {
      disposed = true;
      unsubscribe();
      window.removeEventListener('orientationchange', resume);
      document.removeEventListener('visibilitychange', resume);
      window.removeEventListener('offline', offline);
      window.removeEventListener('online', online);
    },
  };
}

export function useStartup() {
  const [state, setState] = useState(initial);
  const controller = useRef<ReturnType<typeof attach>>(undefined);
  useEffect(() => {
    let previous: State | undefined;
    function connect() {
      controller.current ??= attach(setState, previous);
    }
    function disconnect() {
      previous = controller.current?.currentState();
      controller.current?.dispose();
      controller.current = undefined;
    }
    connect();
    window.addEventListener('pagehide', disconnect);
    window.addEventListener('pageshow', connect);
    return () => {
      disconnect();
      window.removeEventListener('pagehide', disconnect);
      window.removeEventListener('pageshow', connect);
    };
  }, []);
  return {
    ...state,
    retry: () => controller.current?.retry(),
    retryDevice: () => controller.current?.device(),
  };
}
