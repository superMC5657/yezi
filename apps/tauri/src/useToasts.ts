import { useCallback, useEffect, useRef, useState } from 'react';
import type { NoticeTone, ToastMessage } from './types';

const TOAST_DURATION_MS: Record<NoticeTone, number> = {
  info: 3800,
  success: 3800,
  warning: 4500,
  error: 5000,
};

/** 同时最多显示几条，超出时最早的一条先退场。 */
export const MAX_TOASTS = 3;
/** 指针移开后至少再留这么久，免得刚读完就消失。 */
const MIN_REMAINING_MS = 1000;

interface Countdown {
  remaining: number;
  startedAt: number;
  timer?: ReturnType<typeof setTimeout>;
}

/** 通过 `yezi:toast` 事件向根组件投递一条 Toast，失败时静默忽略。 */
export function notifyToast(text: string, type: NoticeTone = 'info'): void {
  try {
    window.dispatchEvent(
      new CustomEvent('yezi:toast', {
        detail: { text, type },
      }),
    );
  } catch {
    // 忽略派发异常，避免阻塞业务流程
  }
}

/** 应用级 Toast 队列：到时消失、相同内容合并、按住计时，并订阅 `yezi:toast` 事件。 */
export function useToasts() {
  const [toasts, setToasts] = useState<ToastMessage[]>([]);
  const listRef = useRef<ToastMessage[]>([]);
  const countdownsRef = useRef<Map<string, Countdown>>(new Map());
  const heldRef = useRef(false);

  const commit = useCallback((next: ToastMessage[]) => {
    listRef.current = next;
    setToasts(next);
  }, []);

  const stopCountdown = useCallback((id: string) => {
    clearTimeout(countdownsRef.current.get(id)?.timer);
    countdownsRef.current.delete(id);
  }, []);

  const handleDismissToast = useCallback(
    (id: string) => {
      stopCountdown(id);
      commit(listRef.current.filter((toast) => toast.id !== id));
    },
    [commit, stopCountdown],
  );

  const startCountdown = useCallback(
    (id: string, remaining: number) => {
      stopCountdown(id);
      countdownsRef.current.set(id, {
        remaining,
        startedAt: Date.now(),
        timer: heldRef.current ? undefined : setTimeout(() => handleDismissToast(id), remaining),
      });
    },
    [handleDismissToast, stopCountdown],
  );

  /** 指针停在任意一条上时全部暂停计时，移开后从剩余时间继续。 */
  const holdToasts = useCallback(
    (held: boolean) => {
      if (heldRef.current === held) return;
      heldRef.current = held;
      const now = Date.now();
      for (const [id, countdown] of [...countdownsRef.current]) {
        if (held) {
          clearTimeout(countdown.timer);
          countdown.remaining -= now - countdown.startedAt;
        } else {
          startCountdown(id, Math.max(countdown.remaining, MIN_REMAINING_MS));
        }
      }
    },
    [startCountdown],
  );

  const showToast = useCallback(
    (text: string, type: NoticeTone = 'info') => {
      const duration = TOAST_DURATION_MS[type] ?? TOAST_DURATION_MS.info;
      const same = listRef.current.find((toast) => toast.text === text && toast.type === type);
      if (same) {
        startCountdown(same.id, duration);
        return;
      }
      const id = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
      const overflow = listRef.current.slice(0, Math.max(0, listRef.current.length + 1 - MAX_TOASTS));
      overflow.forEach((toast) => stopCountdown(toast.id));
      commit([...listRef.current.slice(overflow.length), { id, text, type }]);
      startCountdown(id, duration);
    },
    [commit, startCountdown, stopCountdown],
  );

  useEffect(() => {
    const countdowns = countdownsRef.current;
    return () => {
      countdowns.forEach(({ timer }) => clearTimeout(timer));
      countdowns.clear();
    };
  }, []);

  useEffect(() => {
    const handler = (e: Event) => {
      const detail = (e as CustomEvent).detail as
        | { text?: string; type?: NoticeTone }
        | undefined;
      if (detail?.text) {
        showToast(detail.text, detail.type || 'info');
      }
    };
    window.addEventListener('yezi:toast', handler);
    return () => {
      window.removeEventListener('yezi:toast', handler);
    };
  }, [showToast]);

  return { toasts, showToast, handleDismissToast, holdToasts };
}
