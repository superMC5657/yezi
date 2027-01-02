import { createContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { Downloads } from './useDownloads';
import { CMD, tauriInvoke, type Capabilities } from './commands';
import { newAttempt, useTaskSnapshot } from './useTaskSnapshot';

export interface Install {
  attempt_id: string;
  install_id: string;
  can_redownload?: boolean;
  app_id: string;
  app_name?: string;
  package_name: string;
  version: string;
  version_code: number | string;
  version_name?: string | null;
  status: 'preparing' | 'submitted' | 'pending' | 'unknown' | 'installed'
    | 'cancelled' | 'denied' | 'conflict' | 'no_space' | 'failed' | 'file_changed';
}

export interface PackageInfo {
  id: string;
  app_id: string;
  package_name: string;
  version_code: number | string;
  version_name?: string | null;
  release_repo: string;
  signer_sha256: string[];
}

export interface ManagedApp extends PackageInfo {
  app_name?: string;
  origin: 'yezi' | 'manual';
  visibility: 'confirmed' | 'removed' | 'restricted' | 'conflict';
  update?: {
    status: 'found' | 'failed' | 'rate_limited' | 'no_candidate' | 'current' | 'frozen' | 'skipped' | 'source_changed';
    version: string | null;
    release_repo: string;
  } | null;
}

export interface InstallPreview {
  id: string;
  previous: ManagedApp | null;
  source_changed: boolean;
}

interface Snapshot {
  enabled: boolean;
  global_install_permission: boolean;
  revision: number;
  installs: Install[];
  installed: ManagedApp[];
}

export interface InstallTarget {
  attemptId: string;
  previousInstallId: string | null;
}

function activeInstall(row: Install) {
  return row.status === 'preparing' || row.status === 'submitted' || row.status === 'pending';
}

export function unresolved(row: Install) {
  return activeInstall(row) || row.status === 'unknown';
}

const read = () => tauriInvoke<Snapshot>(CMD.installs, 12_000);

export function useInstalls(capabilities: Capabilities | undefined, downloads: Downloads,
  reloadSupport: () => void, confirm: (target: InstallTarget) => void) {
  const canQuery = capabilities?.query === true;
  const canInstall = canQuery && (capabilities.install === 'global' || capabilities.install === 'source');
  const retrySupport = capabilities?.install === 'failed' ? reloadSupport : undefined;
  const canUninstall = capabilities?.uninstall === true;
  const { snapshot, writeSnapshot, readFailed, reload } = useTaskSnapshot(canQuery, read, row => row.installs.some(activeInstall));
  const { tasks, reload: reloadDownloads } = downloads;
  const latest = useRef({ tasks, snapshot });
  useLayoutEffect(() => { latest.current = { tasks, snapshot }; }, [tasks, snapshot]);

  function current(target: InstallTarget) {
    const { tasks, snapshot } = latest.current;
    const row = snapshot?.installs.find(i => i.attempt_id === target.attemptId);
    return tasks?.some(t => t.attempt_id === target.attemptId) &&
      (row?.install_id ?? null) === target.previousInstallId;
  }

  const submitting = useRef(new Set<string>());
  const [busy, setBusy] = useState(new Set<string>());
  const changed = snapshot?.installs.filter(i => i.status === 'file_changed').map(i => i.install_id).join();
  useEffect(() => {
    if (changed) reloadDownloads();
  }, [changed, reloadDownloads]);

  // Android can retire a session before the result reaches the private receiver.
  const unknown = snapshot?.installs.filter(i => i.status === 'unknown').map(i => i.install_id).join();
  useEffect(() => {
    if (!unknown) return;
    const timers = [1_000, 4_000].map(delay => window.setTimeout(reload, delay));
    return () => timers.forEach(timer => window.clearTimeout(timer));
  }, [unknown, reload]);

  async function submit(target: InstallTarget, packageName: string, allowUnverified: boolean,
    previewId: string, allowSourceChange: boolean) {
    if (!canInstall || !snapshot?.enabled) throw 'unavailable';
    if (submitting.current.has(packageName)) throw 'already_started';
    submitting.current.add(packageName);
    setBusy(new Set(submitting.current));
    try {
      const { attemptId, previousInstallId } = target;
      await writeSnapshot(() => tauriInvoke<Snapshot>(CMD.install, null, {
        request: { attemptId, previousInstallId, installId: newAttempt(), allowUnverified, previewId, allowSourceChange },
      }));
    } catch (error) {
      reload();
      throw error;
    } finally {
      submitting.current.delete(packageName);
      setBusy(new Set(submitting.current));
    }
  }

  const occupied = new Set(snapshot?.installs.filter(unresolved).map(i => i.package_name));
  return { snapshot, canInstall, canQuery, canUninstall, retrySupport, busy, occupied, readFailed, reload, submit, confirm, current };
}

export const Installs = createContext<ReturnType<typeof useInstalls> | null>(null);
