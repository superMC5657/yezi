import type { ClientUpdateBackend, ClientUpdateDownload } from '../../services/clientUpdate';
import { demoRunCallback } from '../demoState';

let stage: 'idle' | 'available' | 'downloading' | 'ready' | 'latest' = 'idle';
let offerId = 0;
let cancelled = false;
const current_version = '0.3.0';
const version = '0.3.1';

export async function handleClientUpdate(cmd: string, args: Record<string, unknown>): Promise<unknown> {
  if (cmd === 'client_update_check') {
    if (stage === 'downloading') throw new Error('Demo update is already downloading');
    let result: Extract<ClientUpdateBackend, { kind: 'core' }>['result'];
    if (stage === 'ready') {
      result = { kind: 'ready', version };
    } else if (stage === 'latest') {
      result = { kind: 'latest', current_version: version };
    } else {
      stage = 'available';
      result = { kind: 'available', id: ++offerId, version, current_version, notes: '' };
    }
    return { kind: 'core', result, releases_url: '' } satisfies ClientUpdateBackend;
  }

  if (cmd === 'client_update_cancel') {
    if (stage !== 'downloading' || args.offerId !== offerId) return false;
    cancelled = true;
    return true;
  }

  if (cmd === 'client_update_restart') {
    if (stage !== 'ready') throw new Error('No demo update is ready');
    stage = 'latest';
    return { kind: 'simulated' };
  }

  if (stage !== 'available' || args.offerId !== offerId) throw new Error('Expired demo update');
  const id = (args.onProgress as { id?: number } | null)?.id;
  stage = 'downloading';
  cancelled = false;
  let index = 0;
  try {
    for (const downloaded of [0, 256, 512, 768, 1024]) {
      await new Promise<void>(resolve => setTimeout(resolve, 100));
      if (cancelled) {
        stage = 'available';
        return { kind: 'cancelled' } satisfies ClientUpdateDownload;
      }
      if (id !== undefined) demoRunCallback(id, { index: index++, message: { downloaded, total: 1024 } });
    }
    stage = 'ready';
    return { kind: 'ready' } satisfies ClientUpdateDownload;
  } finally {
    if (id !== undefined) demoRunCallback(id, { index, end: true });
  }
}
