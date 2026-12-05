import { useCallback, useEffect, useRef, useState } from 'react';
import type { NoticeTone, ToastMessage, ToastOptions } from './types';

const TOAST_DURATION_MS: Record<NoticeTone, number> = {
  info: 3800,
  success: 3800,
  warning: 4500,
  error: 5000,
};

/** 通过 `yezi:toast` 事件向根组件投递一条 Toast，失败时静默忽略。 */
export function notifyToast(
  text: string,
  type: NoticeTone = 'info',
  options?: ToastOptions,
): void {
  try {
    window.dispatchEvent(
      new CustomEvent('yezi:toast', {
        detail: {
          text,
          type,
          dedupeKey: options?.dedupeKey,
          durationMs: options?.durationMs,
        },
      }),
    );
  } catch {
    // 忽略派发异常，避免阻塞业务流程
  }
}

/** 应用级 Toast 状态管理与 `yezi:toast` 事件订阅 Hook。 */
export function useToasts() {
  const [toasts, setToasts] = useState<ToastMessage[]>([]);
  const timersRef = useRef<Map<string, ReturnType<typeof setTimeout>>>(new Map());

  const clearTimer = useCallback((id: string) => {
    const timer = timersRef.current.get(id);
    if (timer !== undefined) {
      clearTimeout(timer);
      timersRef.current.delete(id);
    }
  }, []);

  useEffect(() => {
    const timers = timersRef.current;
    return () => {
      timers.forEach((timer) => clearTimeout(timer));
      timers.clear();
    };
  }, []);

  const handleDismissToast = useCallback(
    (id: string) => {
      clearTimer(id);
      setToasts((prev) => prev.filter((t) => t.id !== id));
    },
    [clearTimer],
  );

  const showToast = useCallback(
    (text: string, type: NoticeTone = 'info', options?: ToastOptions) => {
      const id = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
      const dedupeKey = options?.dedupeKey;
      const durationMs = options?.durationMs ?? TOAST_DURATION_MS[type] ?? 3800;

      setToasts((prev) => {
        const filtered = dedupeKey
          ? prev.filter((item) => {
              if (item.dedupeKey === dedupeKey) {
                clearTimer(item.id);
                return false;
              }
              return true;
            })
          : prev;
        return [...filtered.slice(-2), { id, text, type, dedupeKey, durationMs }];
      });

      const timer = setTimeout(() => {
        timersRef.current.delete(id);
        setToasts((prev) => prev.filter((t) => t.id !== id));
      }, durationMs);
      timersRef.current.set(id, timer);
    },
    [clearTimer],
  );

  useEffect(() => {
    const handler = (e: Event) => {
      const detail = (e as CustomEvent).detail as
        | { text?: string; type?: NoticeTone; dedupeKey?: string; durationMs?: number }
        | undefined;
      if (detail?.text) {
        showToast(detail.text, detail.type || 'info', {
          dedupeKey: detail.dedupeKey,
          durationMs: detail.durationMs,
        });
      }
    };
    window.addEventListener('yezi:toast', handler);
    return () => {
      window.removeEventListener('yezi:toast', handler);
    };
  }, [showToast]);

  return { toasts, showToast, handleDismissToast };
}
