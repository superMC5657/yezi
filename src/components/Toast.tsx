import React from 'react';
import { useTranslation } from 'react-i18next';
import { X } from 'lucide-react';
import type { NoticeTone, ToastMessage } from '../types';
import { NoticeIcon } from './NoticeIcon';

interface ToastContainerProps {
  toasts: ToastMessage[];
  onDismiss?: (id: string) => void;
}

const BADGE_STYLE: Record<NoticeTone, React.CSSProperties> = {
  success: { background: 'var(--status-success-bg)', color: 'var(--status-success)' },
  error: { background: 'var(--status-danger-bg)', color: 'var(--status-danger)' },
  warning: { background: 'var(--status-warning-bg)', color: 'var(--status-warning)' },
  info: { background: 'var(--brand-subtle)', color: 'var(--brand-primary)' },
};

export const ToastContainer: React.FC<ToastContainerProps> = ({ toasts, onDismiss }) => {
  const { t } = useTranslation();
  if (toasts.length === 0) return null;

  // 严格限制：右下角通知最多只有一个，仅取最新一条展示
  const currentToast = toasts[toasts.length - 1];
  if (!currentToast) return null;

  const tone: NoticeTone = currentToast.type ?? 'info';

  return (
    <div className="toast-container" role="status" aria-live="polite">
      <div key={currentToast.id} className="toast" data-tone={tone}>
        <div
          style={{
            width: '20px',
            height: '20px',
            borderRadius: '50%',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            flexShrink: 0,
            ...BADGE_STYLE[tone],
          }}
        >
          <NoticeIcon tone={tone} size={12} />
        </div>
        <span style={{ flex: 1, lineHeight: '1.45', fontWeight: 510 }}>{currentToast.text}</span>
        {onDismiss && (
          <button
            type="button"
            className="toast-close-btn"
            onClick={() => onDismiss(currentToast.id)}
            title={t('common.close_notice')}
            aria-label={t('common.close_notice')}
          >
            <X size={12} strokeWidth={1.5} aria-hidden="true" />
          </button>
        )}
      </div>
    </div>
  );
};
