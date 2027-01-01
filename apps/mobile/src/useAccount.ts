import { createContext, useContext, useLayoutEffect, useRef, useState } from 'react';
import { notifyToast } from '../../tauri/src/useToasts';
import { CMD, tauriInvoke } from './commands';
import { t } from './i18n';
import type { useStartup } from './useStartup';
import { useDocumentEffect } from './useDocumentEffect';

export type Purpose = 'account' | 'project' | 'star' | 'follow' | 'profile' | 'comment';
export interface AccountSnapshot {
  generation: number;
  attempt: number;
  status: 'anonymous' | 'signed_in' | 'offline' | 'expired' | 'unavailable';
  user: null | {
    login: string;
    avatar_url: string;
    has_list_scope: boolean;
    has_org_scope: boolean;
    is_expired: boolean;
  };
  client_id: string;
  flow: 'idle' | 'starting' | 'waiting' | 'denied' | 'expired' | 'failed' | 'network' |
    'interrupted' | 'invalid_client' | 'storage' | 'authorized';
  user_code: string | null;
  verification_uri: string | null;
  retry_ms: number | null;
  failures: number;
}

type Request = { action: 'read' }
  | { action: 'refresh' | 'logout'; generation: number }
  | { action: 'abort'; generation: number; attempt: number }
  | { action: 'start'; generation: number; attempt: number; clientId: string }
  | { action: 'poll' | 'cancel'; attempt: number };

interface Projection {
  snapshot?: AccountSnapshot;
  failed?: boolean;
  busy?: Request['action'];
}

export function active({ flow }: AccountSnapshot) {
  return flow === 'starting' || flow === 'waiting';
}

function account(request: Request) {
  return tauriInvoke<AccountSnapshot>(CMD.account, request.action === 'read' ? 5_000 : null, { request });
}

// The core owns the deadline, backoff, device secret and commit. One document
// schedules one wake-up; a suspended document may only invalidate its successor.
function connect(publish: (view: Projection) => void, invalidate: () => void, closing: { current: boolean }) {
  let snapshot: AccountSnapshot | undefined;
  let timer: number | undefined;
  let serial = 0;
  let busy: Projection['busy'];
  let disposed = false;
  let invalidated = false;

  async function send(request: Request, refresh = false) {
    if (disposed) return;
    const id = ++serial;
    window.clearTimeout(timer);
    busy = request.action === 'abort' ? 'cancel' : request.action;
    if (request.action === 'start' && snapshot) {
      snapshot = { ...snapshot, flow: 'starting', user_code: null };
    }
    if (busy !== 'read' && busy !== 'poll') publish({ snapshot, busy });
    try {
      const next = await account(request);
      if (!next) throw Error();
      if (disposed) {
        if (request.action !== 'read') invalidate();
        return;
      }
      if (serial !== id) return;
      busy = undefined;
      if (invalidated) {
        invalidated = false;
        void send({ action: 'read' }, refresh);
        return;
      }
      snapshot = next;
      // Back may arrive before a restored document knows the attempt number.
      if (closing.current) {
        closing.current = false;
        if (active(next)) {
          void send({ action: 'cancel', attempt: next.attempt });
          return;
        }
      }
      publish({ snapshot });
      if (next.retry_ms != null && !document.hidden) {
        timer = window.setTimeout(() => {
          if (id !== serial || document.hidden) return;
          void send(next.flow === 'waiting' ? { action: 'poll', attempt: next.attempt } : { action: 'read' });
        }, next.retry_ms);
      } else if (next.flow === 'authorized' && request.action !== 'cancel') {
        notifyToast(signedInNotice(), 'success');
        if (history.state?.overlay === 'account') history.back();
        void send({ action: 'cancel', attempt: next.attempt }, true);
      } else if (request.action === 'logout' && next.status === 'anonymous') {
        notifyToast(t('已退出 GitHub', 'Signed out of GitHub'), 'success');
      } else if (refresh && !active(next) && ['signed_in', 'offline', 'unavailable'].includes(next.status)) {
        void send({ action: 'refresh', generation: next.generation });
      }
      return next;
    } catch {
      if (!disposed && id === serial) {
        busy = undefined;
        publish({ failed: true });
      }
    }
  }

  function read(refresh = false) {
    if (document.hidden || (busy && busy !== 'read' && busy !== 'refresh')) return;
    void send({ action: 'read' }, refresh);
  }

  function changed() {
    publish({});
    if (busy && busy !== 'read' && busy !== 'refresh') invalidated = true;
    else {
      serial++;
      read();
    }
  }

  function resume() {
    if (document.hidden) window.clearTimeout(timer);
    else read(true);
  }

  const rotate = () => { if (busy !== 'refresh') read(); };
  window.addEventListener('yezi://account-changed', changed);
  window.addEventListener('orientationchange', rotate);
  window.addEventListener('online', resume);
  document.addEventListener('visibilitychange', resume);
  resume();

  return {
    read,
    start(clientId: string) {
      if (!snapshot || active(snapshot) || busy === 'cancel' || busy === 'logout') return;
      const { generation, attempt } = snapshot;
      void send({ action: 'start', clientId: clientId.trim(), generation, attempt });
    },
    cancel() {
      if (!snapshot) return;
      closing.current = false;
      if (snapshot.flow === 'idle' || busy === 'cancel' || busy === 'logout') return;
      const { generation, attempt } = snapshot;
      void send(busy === 'start' ? { action: 'abort', generation, attempt } : { action: 'cancel', attempt });
    },
    logout() {
      if (!snapshot || busy === 'logout' || busy === 'cancel') return;
      void send({ action: 'logout', generation: snapshot.generation });
    },
    async check(generation: number) {
      if (busy || disposed || document.hidden || generation !== snapshot?.generation) return;
      const id = serial;
      try {
        const next = await account({ action: 'read' });
        if (id !== serial || disposed || document.hidden) return;
        if (next.generation === generation && next.status === 'signed_in' && !active(next)) {
          snapshot = next;
          publish({ snapshot });
          return next;
        }
      } catch { /* A failed read never authorizes an action. */ }
      if (!disposed && id === serial) read();
    },
    dispose() {
      disposed = true;
      window.clearTimeout(timer);
      window.removeEventListener('yezi://account-changed', changed);
      window.removeEventListener('orientationchange', rotate);
      window.removeEventListener('online', resume);
      document.removeEventListener('visibilitychange', resume);
    },
  };
}

export const signedInNotice = () => t('已登录 GitHub', 'Signed in to GitHub');

export function useAccountSession(
  startup: Pick<ReturnType<typeof useStartup>, 'snapshot' | 'readFailed' | 'retry'>,
  visible: boolean, open: (purpose: Purpose) => void,
) {
  const ready = !!startup.snapshot;
  const closing = useRef(false);
  const [view, publish] = useState<Projection>({});
  const controller = useRef<ReturnType<typeof connect>>(undefined);
  const previous = useRef(visible);
  const lastStatus = useRef<AccountSnapshot['status']>(undefined);
  useDocumentEffect(() => {
    publish({});
    if (!ready) return () => {};
    controller.current = connect(publish, () => controller.current?.read(), closing);
    return () => {
      controller.current?.dispose();
      controller.current = undefined;
    };
  }, [ready]);
  useLayoutEffect(() => {
    if (previous.current && !visible) {
      closing.current = true;
      controller.current?.cancel();
    }
    previous.current = visible;
  }, [visible]);
  useLayoutEffect(() => {
    const row = view.snapshot;
    if (!row || row.status === 'unavailable') return;
    // A restored expired card describes persistent state, not a new 401.
    const previous = lastStatus.current;
    lastStatus.current = row.status;
    if (row.status === 'expired' && previous && previous !== 'expired') {
      notifyToast(t('GitHub 授权已过期，请重新登录', 'GitHub authorization expired. Sign in again.'), 'warning');
    }
  }, [view.snapshot]);
  return {
    ...view, open, capabilities: startup.snapshot?.capabilities,
    failed: ready ? view.failed : startup.readFailed,
    start: (clientId: string) => controller.current?.start(clientId),
    retry: ready ? () => controller.current?.read(true) : startup.retry,
    logout: () => controller.current?.logout(),
    check: (generation: number) => controller.current?.check(generation),
  };
}

/**
 * Counts account changes. What was read before the last one may belong to a signed-out user.
 * A snapshot that is missing for a moment, such as while it is read again, is not a change.
 */
export function useAccountEpoch(generation?: number) {
  const [seen, see] = useState({ generation, epoch: 0 });
  if (generation === undefined || generation === seen.generation) return seen.epoch;
  const epoch = seen.generation === undefined ? seen.epoch : seen.epoch + 1;
  see({ generation, epoch });
  return epoch;
}

export const Account = createContext<ReturnType<typeof useAccountSession> | null>(null);

export function useAccount() {
  return useContext(Account)!;
}
