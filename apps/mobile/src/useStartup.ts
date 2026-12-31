import { useEffect, useRef, useState } from 'react';
import { commands, type DeviceInfo, type StartupSnapshot } from './commands';

interface State {
  snapshot?: StartupSnapshot;
  readFailed: boolean;
  refresh: 'local' | 'pending' | 'synced' | 'failed' | 'offline';
  device?: DeviceInfo | null;
}

const initial: State = { readFailed: false, refresh: 'local' };

export function mergeSnapshot(previous: StartupSnapshot | undefined, next: StartupSnapshot) {
  return {
    generation: next.generation,
    apps: next.apps ?? previous?.apps,
    host_quotas: next.host_quotas ?? previous?.host_quotas,
  };
}

// One controller per document. Foreground and rotation only re-read local state.
function attach(publish: (state: State) => void, previous?: StartupSnapshot) {
  let state: State = { ...initial, snapshot: previous };
  let disposed = false;
  let readId = 0;
  let syncId = 0;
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

  async function refresh(force: boolean) {
    if (state.refresh === 'pending') return;
    const id = ++syncId;
    update({ refresh: 'pending' });
    try {
      await commands.refresh(force);
      if (disposed || id !== syncId) return;
      update({ refresh: 'synced' });
    } catch {
      if (!disposed && id === syncId) update({ refresh: navigator.onLine ? 'failed' : 'offline' });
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
      if (navigator.onLine) void refresh(false);
      else update({ refresh: 'offline' });
    } catch {
      if (!disposed && readId === id) update({ readFailed: true });
    }
  }

  function resume() {
    if (document.hidden) return;
    void read();
  }

  function offline() {
    ++syncId;
    update({ refresh: 'offline' });
  }

  function online() {
    if (started && state.refresh === 'offline') void refresh(false);
  }

  function retry() {
    if (state.readFailed) void read();
    else void refresh(true);
  }

  const unsubscribe = commands.listenCatalog(() => void read());
  void read();
  void device();
  window.addEventListener('orientationchange', resume);
  document.addEventListener('visibilitychange', resume);
  window.addEventListener('offline', offline);
  window.addEventListener('online', online);
  return {
    retry,
    device,
    snapshot: () => state.snapshot,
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
    let previous: StartupSnapshot | undefined;
    function connect() {
      controller.current ??= attach(setState, previous);
    }
    function disconnect() {
      previous = controller.current?.snapshot();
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
