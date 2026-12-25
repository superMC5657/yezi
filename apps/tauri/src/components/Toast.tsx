import React, { useEffect, useLayoutEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { X } from 'lucide-react';
import type { ToastMessage } from '../types';
import { NoticeIcon } from './NoticeIcon';

/** 退场动画放完后才移除，与 components-toast.css 的时长一致。 */
const EXIT_MS = 180;

interface ToastRow {
  toast: ToastMessage;
  leaving: boolean;
}

interface ToastContainerProps {
  toasts: ToastMessage[];
  onDismiss: (id: string) => void;
  /** 指针停在任意一条上为 `true`，移开为 `false`。 */
  onHold: (held: boolean) => void;
}

/** `toasts` 里的全部通知，加上刚移除、还在放退场动画的几条。 */
function useToastRows(toasts: ToastMessage[]): ToastRow[] {
  const [rows, setRows] = useState<ToastRow[]>([]);

  useLayoutEffect(() => {
    setRows((prev) => {
      const live = new Set(toasts.map((toast) => toast.id));
      const known = new Set(prev.map((row) => row.toast.id));
      return [
        ...prev.map((row) => (live.has(row.toast.id) ? row : { ...row, leaving: true })),
        ...toasts.filter((toast) => !known.has(toast.id)).map((toast) => ({ toast, leaving: false })),
      ];
    });
  }, [toasts]);

  useEffect(() => {
    if (!rows.some((row) => row.leaving)) return;
    const timer = setTimeout(() => setRows((prev) => prev.filter((row) => !row.leaving)), EXIT_MS);
    return () => clearTimeout(timer);
  }, [rows]);

  return rows;
}

/** 右下角通知。最新的在最下面，其余依次上移；颜色只出现在图标上。 */
export const ToastContainer: React.FC<ToastContainerProps> = ({ toasts, onDismiss, onHold }) => {
  const { t } = useTranslation();
  const rows = useToastRows(toasts);
  const [hoveredId, setHoveredId] = useState<string | null>(null);
  // 指针下的那条被关掉时不一定有离开事件，所以按它是否还在来判断。
  const held = toasts.some((toast) => toast.id === hoveredId);

  useEffect(() => onHold(held), [held, onHold]);

  return (
    <div className="toast-container" aria-live="polite">
      {rows.map(({ toast, leaving }) => {
        const tone = toast.type ?? 'info';
        return (
          <div key={toast.id} className={`toast-slot${leaving ? ' is-leaving' : ''}`} aria-hidden={leaving || undefined}>
            <div className="toast-slot-content">
              <div
                className="toast"
                data-tone={tone}
                onPointerEnter={() => setHoveredId(toast.id)}
                onPointerLeave={() => setHoveredId((id) => (id === toast.id ? null : id))}
              >
                <span className="toast-icon">
                  <NoticeIcon tone={tone} size={16} />
                </span>
                <span className="toast-text">{toast.text}</span>
                <button
                  type="button"
                  className="toast-close-btn"
                  onClick={() => onDismiss(toast.id)}
                  disabled={leaving}
                  title={t('common.close_notice')}
                  aria-label={t('common.close_notice')}
                >
                  <X size={14} strokeWidth={1.5} aria-hidden="true" />
                </button>
              </div>
            </div>
          </div>
        );
      })}
    </div>
  );
};
