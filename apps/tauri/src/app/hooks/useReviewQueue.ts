import { createContext, useCallback, useEffect, useRef, useState } from 'react';
import { tauriApi } from '../../services/api';
import type { ActionPreview, LifecycleAction, UninstallOutcome } from '../../services/api/installer';
import type { InstallPlacement } from '../../types';

export interface UnverifiedInstallPrompt {
  id: string;
  assetFileName: string;
  assetName?: string;
  customInstallDir?: string;
  placement?: InstallPlacement;
  mode?: 'update';
}

type ChecksumReview = {
  id: string;
  prompt: UnverifiedInstallPrompt;
  onFinish: (confirmed: boolean) => void;
};

export type UninstallReview = {
  id: string;
  name: string;
  inventoryRefreshFailed?: boolean;
  /** Installed location, offered as "open folder" when YeZi cannot remove the app itself. */
  target?: string;
  /** The preview itself refused: nothing was attempted. */
  blocked?: boolean;
  continueWith?: 'update' | 'uninstall';
  outcome: Exclude<UninstallOutcome, { kind: 'cancelled' }>
    | (ActionPreview & { kind: 'action'; action: LifecycleAction });
  onFinish?: (applied: boolean) => void;
};

export const ReviewContext = createContext<((review: UninstallReview) => void) | null>(null);

export function reviewToken(outcome: UninstallOutcome | UninstallReview['outcome']): string {
  return 'token' in outcome ? outcome.token : '';
}

export function revokeUnused(token: string) {
  if (token) void tauriApi.revokeReview(token).catch(() => undefined);
}

// All review flows share a single visible head. Advance by object identity, not app ID:
// a late handler must never dismiss, replace or confirm the next installation's plan.
export function useReviewQueue() {
  type Entry = UninstallReview | ChecksumReview;
  const queue = useRef<Entry[]>([]);
  const claimed = useRef<UninstallReview | undefined>(undefined);
  const [front, setHead] = useState<Entry>();
  const head = front && 'outcome' in front ? front : undefined;
  const checksum = front && 'prompt' in front ? front : undefined;
  const active = useRef(true);

  useEffect(() => {
    active.current = true;
    const clear = () => {
      active.current = false;
      for (const item of queue.current.splice(0)) {
        if ('outcome' in item && item !== claimed.current) revokeUnused(reviewToken(item.outcome));
        item.onFinish?.(false);
      }
      claimed.current = undefined;
      setHead(undefined);
    };
    window.addEventListener('pagehide', clear);
    return () => {
      window.removeEventListener('pagehide', clear);
      clear();
    };
  }, []);

  const enqueueReview = useCallback((review: UninstallReview) => {
    if (!active.current) {
      revokeUnused(reviewToken(review.outcome));
      review.onFinish?.(false);
      return;
    }
    queue.current.push(review);
    setHead(queue.current[0]);
  }, []);
  const waitForUnverifiedConfirm = useCallback((prompt: UnverifiedInstallPrompt, signal?: AbortSignal) => {
    if (!active.current || signal?.aborted) return Promise.resolve(false);
    return new Promise<boolean>(resolve => {
      const item: ChecksumReview = {
        id: prompt.id, prompt,
        onFinish: confirmed => {
          signal?.removeEventListener('abort', cancel);
          resolve(confirmed);
        },
      };
      const cancel = () => {
        const index = queue.current.indexOf(item);
        if (index < 0) return;
        queue.current.splice(index, 1);
        setHead(queue.current[0]);
        item.onFinish(false);
      };
      signal?.addEventListener('abort', cancel);
      queue.current.push(item);
      setHead(queue.current[0]);
    });
  }, []);
  const settleUnverifiedInstall = useCallback((confirmed: boolean) => {
    if (!checksum || queue.current[0] !== checksum) return;
    queue.current.shift();
    setHead(queue.current[0]);
    checksum.onFinish(confirmed);
  }, [checksum]);

  const claim = (item: UninstallReview) => {
    if (queue.current[0] !== item || claimed.current) return false;
    claimed.current = item;
    return true;
  };
  const replace = (item: UninstallReview, next: UninstallReview) => {
    if (queue.current[0] !== item) return revokeUnused(reviewToken(next.outcome));
    claimed.current = undefined;
    queue.current[0] = next;
    setHead(next);
  };
  const dismissReview = (applied = false) => {
    if (!head || queue.current[0] !== head) return;
    if (head.continueWith && applied && claimed.current !== head) return;
    if (claimed.current !== head) revokeUnused(reviewToken(head.outcome));
    claimed.current = undefined;
    queue.current.shift();
    setHead(queue.current[0]);
    head.onFinish?.(applied);
  };
  return {
    queue, head, enqueueReview, claim, replace, dismissReview, active,
    unverifiedInstallPrompt: checksum?.prompt ?? null, waitForUnverifiedConfirm, settleUnverifiedInstall,
  };
}
