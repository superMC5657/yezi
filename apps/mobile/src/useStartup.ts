import { useEffect, useRef, useState } from 'react';
import { commands, type DeviceInfo, type StartupSnapshot } from './commands';
import { catalogSourcesApi, type SyncReport } from './catalogSourcesApi';

interface State {
  catalogRevision: number;
  snapshot?: StartupSnapshot;
  readFailed: boolean;
  offline: boolean;
  refresh: 'local' | 'pending' | 'synced' | 'failed';
  report?: SyncReport;
  device?: DeviceInfo | null;
}

const initial: State = { catalogRevision: 0, readFailed: false, refresh: 'local', offline: false };

export function mergeSnapshot(previous: StartupSnapshot | undefined, next: StartupSnapshot) {
  return {
    generation: next.generation,
    capabilities: next.capabilities,
    appearance: next.appearance,
    startup_catalog_sync_token: next.startup_catalog_sync_token,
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
  let refreshId = 0;
  let pendingSave: { revision: number; hasDocuments: boolean } | undefined;
  let reconnectPending = previous?.offline === true && navigator.onLine;
  let deviceId = 0;
  let started = false;

  function update(patch: Partial<State>) {
    state = { ...state, ...patch };
    publish(state);
  }

  async function device() {
    if (disposed || state.snapshot?.capabilities?.device !== true) return;
    const id = ++deviceId;
    update({ device: undefined });
    const result = await commands.device().catch(() => null);
    if (!disposed && id === deviceId) update({ device: result });
  }

  async function refresh(reason: Parameters<typeof commands.refresh>[0]) {
    if (state.refresh === 'pending') return;
    const id = ++refreshId;
    reconnectPending = false;
    update({ refresh: 'pending', report: undefined });
    let report: SyncReport | null | undefined;
    try {
      report = (await commands.refresh(reason)) ?? null;
    } catch {
      report = undefined;
    }
    if (disposed || refreshId !== id) return;
    const failed = report === undefined || report?.all_failed || report?.failed_sources || report?.failures.length;
    update({ refresh: failed ? 'failed' : 'synced', report: report ?? undefined });
    const saved = pendingSave;
    pendingSave = undefined;
    if (saved && report?.source_revision !== saved.revision) {
      afterSave(saved.revision, saved.hasDocuments);
    } else if ((failed || report?.documents_only) && reconnectPending && !state.offline) {
      void refresh('reconnect');
    }
  }

  async function read() {
    const id = ++readId;
    try {
      const revision = commands.appearanceRevision;
      const next = await commands.startup();
      if (disposed || readId !== id || next.generation < (state.snapshot?.generation ?? 0)) return;
      const supported = next.capabilities?.device === true;
      const probe = supported && (!deviceId || !state.snapshot?.capabilities?.device);
      if (!supported) deviceId++;
      update({
        snapshot: mergeSnapshot(state.snapshot, next), readFailed: next.apps == null,
        device: supported ? state.device : undefined,
      });
      if (probe) void device();
      // Acknowledge only the exact token covered by a usable local projection.
      if (next.apps && next.startup_catalog_sync_token != null) {
        void catalogSourcesApi.acknowledge(next.startup_catalog_sync_token).catch(() => {});
      }
      // A write invalidates the appearance projection, including unrelated imported keys.
      if (revision !== commands.appearanceRevision) void read();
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

  function afterSave(revision: number, hasDocuments: boolean) {
    if (disposed || (state.offline && !hasDocuments)) return false;
    if (state.refresh === 'pending') {
      pendingSave = { revision, hasDocuments };
    } else if (state.report?.source_revision !== revision) {
      void refresh(state.offline ? 'documents' : 'manual');
    }
    return true;
  }

  function imported() {
    commands.settingsImported();
    refreshId++;
    pendingSave = undefined;
    update({ refresh: 'local', report: undefined });
    void read();
  }

  const unsubscribe = commands.listenCatalog(() => {
    update({ catalogRevision: state.catalogRevision + 1 });
    void read();
  });
  void read();
  window.addEventListener('orientationchange', resume);
  window.addEventListener('yezi://settings-changed', imported);
  document.addEventListener('visibilitychange', resume);
  window.addEventListener('offline', offline);
  window.addEventListener('online', online);
  return {
    retry,
    read,
    afterSave,
    sync: () => refresh(state.offline ? 'documents' : 'manual'),
    device,
    currentState: () => state,
    dispose() {
      disposed = true;
      unsubscribe();
      window.removeEventListener('orientationchange', resume);
      window.removeEventListener('yezi://settings-changed', imported);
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
    reload: () => controller.current?.read(),
    afterSave: (revision: number, hasDocuments: boolean) => controller.current?.afterSave(revision, hasDocuments),
    sync: () => controller.current?.sync(),
    retry: () => controller.current?.retry(),
    retryDevice: () => controller.current?.device(),
  };
}
