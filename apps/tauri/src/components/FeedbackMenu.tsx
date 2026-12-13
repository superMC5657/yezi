import React, { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import '../i18n';
import { MoreHorizontal } from 'lucide-react';
import type { AppSummary, FeedbackScope } from '../types';

/** 推荐负反馈菜单（「不感兴趣」/「少推这类」）：键盘可达，Esc 或点击外部关闭，点击与按键不冒泡到外层卡片。 */
export const FeedbackMenu: React.FC<{
  app: AppSummary;
  categoryLabel: string;
  onDismiss: (app: AppSummary, scope: FeedbackScope) => void;
}> = ({ app, categoryLabel, onDismiss }) => {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLSpanElement | null>(null);
  useEffect(() => {
    if (!open) return;
    const onDocDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('mousedown', onDocDown);
    return () => document.removeEventListener('mousedown', onDocDown);
  }, [open]);
  const choose = (scope: FeedbackScope) => {
    setOpen(false);
    onDismiss(app, scope);
  };
  return (
    <span
      ref={rootRef}
      className="card-feedback"
      onClick={(e) => e.stopPropagation()}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === 'Escape') setOpen(false);
      }}
    >
      <button
        type="button"
        className="btn-fav-card"
        data-testid={`feedback-menu-${app.id}`}
        aria-haspopup="menu"
        aria-expanded={open}
        title={t('featured.feedback.menu')}
        aria-label={t('featured.feedback.menu')}
        onClick={() => setOpen((v) => !v)}
      >
        <MoreHorizontal size={14} strokeWidth={1.5} aria-hidden="true" />
      </button>
      {open && (
        <span className="popover-surface card-feedback-menu" role="menu">
          <button
            type="button"
            role="menuitem"
            data-testid={`dismiss-app-${app.id}`}
            onClick={() => choose('app')}
          >
            {t('featured.feedback.not_interested')}
          </button>
          <button
            type="button"
            role="menuitem"
            data-testid={`dismiss-category-${app.id}`}
            onClick={() => choose('category')}
          >
            {t('featured.feedback.less_category', { category: categoryLabel })}
          </button>
        </span>
      )}
    </span>
  );
};
