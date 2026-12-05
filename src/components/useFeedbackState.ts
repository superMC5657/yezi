import { useCallback, useEffect, useRef, useState } from 'react';
import type { NoticeTone } from '../types';

export interface FeedbackEntry {
  text: string;
  tone: NoticeTone;
}

interface UseFeedbackStateOptions {
  /** success 提示自动清空毫秒数（默认 4000ms）。 */
  successDurationMs?: number;
  /** info 提示自动清空毫秒数（默认 4000ms）。 */
  infoDurationMs?: number;
  /** warning / error 是否持久保留至下次操作或手动清除（默认 true）。 */
  persistErrors?: boolean;
}

interface FeedbackState {
  feedback: FeedbackEntry | null;
  text: string | null;
  tone: NoticeTone;
  isError: boolean;
  show: (text: string, tone?: NoticeTone) => void;
  showSuccess: (text: string) => void;
  showInfo: (text: string) => void;
  showWarning: (text: string) => void;
  showError: (text: string) => void;
  clear: () => void;
}

/**
 * 统一行内反馈状态管理：`success`/`info` 到期自动清空，`warning`/`error` 默认持久保留，
 * 卸载时清理定时器。
 */
export function useFeedbackState(options: UseFeedbackStateOptions = {}): FeedbackState {
  const {
    successDurationMs = 4000,
    infoDurationMs = 4000,
    persistErrors = true,
  } = options;
  const [feedback, setFeedback] = useState<FeedbackEntry | null>(null);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  useEffect(() => clearTimer, [clearTimer]);

  const clear = useCallback(() => {
    clearTimer();
    setFeedback(null);
  }, [clearTimer]);

  const show = useCallback(
    (text: string, tone: NoticeTone = 'info') => {
      clearTimer();
      setFeedback({ text, tone });
      const shouldAutoClear =
        tone === 'success' ||
        tone === 'info' ||
        !persistErrors;
      if (!shouldAutoClear) return;
      const delay = tone === 'success' ? successDurationMs : infoDurationMs;
      if (delay <= 0) return;
      timerRef.current = setTimeout(() => {
        timerRef.current = null;
        setFeedback(null);
      }, delay);
    },
    [clearTimer, infoDurationMs, persistErrors, successDurationMs],
  );

  const showSuccess = useCallback((text: string) => show(text, 'success'), [show]);
  const showInfo = useCallback((text: string) => show(text, 'info'), [show]);
  const showWarning = useCallback((text: string) => show(text, 'warning'), [show]);
  const showError = useCallback((text: string) => show(text, 'error'), [show]);

  return {
    feedback,
    text: feedback?.text ?? null,
    tone: feedback?.tone ?? 'info',
    isError: feedback?.tone === 'error',
    show,
    showSuccess,
    showInfo,
    showWarning,
    showError,
    clear,
  };
}
