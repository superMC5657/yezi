import { CMD } from './api';
import { createIpcChannel, tauriInvoke } from './api/client';

export interface ClientUpdateOffer {
  id: number;
  version: string;
  current_version: string;
  notes: string;
}

export type ClientUpdateCheck =
  | { kind: 'latest'; current_version: string }
  | ({ kind: 'available' } & ClientUpdateOffer)
  | { kind: 'ready'; version: string };

export type ClientUpdateBackend =
  | { kind: 'legacy' }
  | { kind: 'core'; result: ClientUpdateCheck; releases_url: string };

export interface ClientUpdateProgress {
  downloaded: number;
  total: number | null;
}

export type ClientUpdateDownload =
  | { kind: 'ready' | 'cancelled' | 'installer_launched' }
  | { kind: 'manual'; path: string };

export const checkClientUpdate = () => tauriInvoke<ClientUpdateBackend>(CMD.clientUpdateCheck);

export function downloadClientUpdate(offerId: number, progress: (event: ClientUpdateProgress) => void) {
  const onProgress = createIpcChannel(progress);
  return tauriInvoke<ClientUpdateDownload>(CMD.clientUpdateDownload, { offerId, onProgress })
    .finally(() => { onProgress.onmessage = () => undefined; });
}

export const cancelClientUpdate = (offerId: number) =>
  tauriInvoke<boolean>(CMD.clientUpdateCancel, { offerId });

export const restartClientUpdate = () => tauriInvoke<{ kind: 'simulated' } | undefined>(CMD.clientUpdateRestart);
