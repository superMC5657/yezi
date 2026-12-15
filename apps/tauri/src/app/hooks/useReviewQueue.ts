import { createContext, useCallback, useEffect, useRef, useState } from 'react';
import { tauriApi } from '../../services/api';
import type { ActionPreview, LifecycleAction, UninstallOutcome } from '../../services/api/installer';

export type UninstallReview = {
  id: string;
  name: string;
  inventoryRefreshFailed?: boolean;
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
  const queue = useRef<UninstallReview[]>([]);
  const claimed = useRef<UninstallReview | undefined>(undefined);
  const [head, setHead] = useState<UninstallReview>();
  const active = useRef(true);

  useEffect(() => {
    active.current = true;
    const clear = () => {
      active.current = false;
      for (const item of queue.current.splice(0)) {
        if (item !== claimed.current) revokeUnused(reviewToken(item.outcome));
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
    if (!active.current) return revokeUnused(reviewToken(review.outcome));
    queue.current.push(review);
    setHead(queue.current[0]);
  }, []);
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
    if (claimed.current !== head) revokeUnused(reviewToken(head.outcome));
    claimed.current = undefined;
    queue.current.shift();
    setHead(queue.current[0]);
    head.onFinish?.(applied);
  };
  return { queue, head, enqueueReview, claim, replace, dismissReview };
}
