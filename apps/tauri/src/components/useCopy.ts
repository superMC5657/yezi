import { useCallback, useEffect, useRef, useState } from 'react';
import { copyTextToClipboard } from '../utils/appHelper';

/** 对勾停留的时长，到点恢复成复制图标。 */
const COPIED_MS = 1500;

/**
 * 复制文字或执行自定义剪贴板写入，并记住刚复制的是哪一项，配合 `CopyIcon` 使用。
 *
 * 连续复制时以最后一次为准。过期请求不再尝试备用复制，返回 undefined。
 */
export function useCopy<K extends string = string>() {
  const [copiedKey, setCopiedKey] = useState<K | null>(null);
  const [failedKey, setFailedKey] = useState<K | null>(null);
  const attempt = useRef<AbortController | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);

  const reset = useCallback(() => {
    attempt.current?.abort();
    clearTimeout(timer.current);
    setCopiedKey(null);
    setFailedKey(null);
  }, []);

  useEffect(
    () => () => {
      attempt.current?.abort();
      clearTimeout(timer.current);
    },
    [],
  );

  const copy = useCallback(async (
    key: K, value: string | ((signal: AbortSignal) => Promise<void>),
  ): Promise<boolean | undefined> => {
    attempt.current?.abort();
    const current = new AbortController();
    attempt.current = current;
    setFailedKey(null);
    let ok = false;
    try {
      if (typeof value === 'string') ok = await copyTextToClipboard(value, current.signal);
      else {
        await value(current.signal);
        ok = true;
      }
    } catch {
      ok = false;
    }
    if (current.signal.aborted) return;
    clearTimeout(timer.current);
    setCopiedKey(ok ? key : null);
    setFailedKey(ok ? null : key);
    if (ok) timer.current = setTimeout(() => setCopiedKey(null), COPIED_MS);
    return ok;
  }, []);

  return { copiedKey, failedKey, copy, reset };
}
