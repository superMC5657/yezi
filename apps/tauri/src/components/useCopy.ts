import { useCallback, useEffect, useRef, useState } from 'react';
import { copyTextToClipboard } from '../utils/appHelper';

/** 对勾停留的时长，到点恢复成复制图标。 */
const COPIED_MS = 1500;

/**
 * 复制文字，并记住刚复制的是哪一项，配合 `CopyIcon` 使用。
 *
 * 连续复制时以最后一次为准。`copy` 只在需要告诉用户失败时返回 `false`。
 */
export function useCopy<K extends string = string>() {
  const [copiedKey, setCopiedKey] = useState<K | null>(null);
  const attempt = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);

  const reset = useCallback(() => {
    attempt.current += 1;
    clearTimeout(timer.current);
    setCopiedKey(null);
  }, []);

  useEffect(
    () => () => {
      attempt.current += 1;
      clearTimeout(timer.current);
    },
    [],
  );

  const copy = useCallback(async (key: K, text: string): Promise<boolean> => {
    const current = ++attempt.current;
    const ok = await copyTextToClipboard(text);
    if (current !== attempt.current) return true;
    clearTimeout(timer.current);
    setCopiedKey(ok ? key : null);
    if (ok) timer.current = setTimeout(() => setCopiedKey(null), COPIED_MS);
    return ok;
  }, []);

  return { copiedKey, copy, reset };
}
