import React from 'react';
import type { NoticeTone } from '../types';
import { NoticeIcon } from './NoticeIcon';

interface InlineNoticeProps {
  tone: NoticeTone;
  children: React.ReactNode;
  variant?: 'text' | 'badge';
  size?: 'xs' | 'sm';
  icon?: React.ReactNode | false;
  action?: React.ReactNode;
  role?: 'status' | 'alert';
  ariaLive?: 'polite' | 'assertive';
  className?: string;
  dataTestId?: string;
  title?: string;
  selectableText?: boolean;
}

/** 行内状态与结果反馈原语，统一图标、语义色与间距。 */
export const InlineNotice: React.FC<InlineNoticeProps> = ({
  tone,
  children,
  variant = 'text',
  size = 'sm',
  icon,
  action,
  role,
  ariaLive,
  className,
  dataTestId,
  title,
  selectableText = false,
}) => {
  const iconNode =
    icon === false ? null : (
      <span className="inline-notice-icon" aria-hidden="true">
        {icon ?? <NoticeIcon tone={tone} size={size === 'xs' ? 12 : 13} />}
      </span>
    );

  return (
    <span
      className={`inline-notice is-${variant} is-${tone} is-${size}${className ? ` ${className}` : ''}`}
      role={role}
      aria-live={ariaLive}
      data-testid={dataTestId}
      title={title}
      tabIndex={selectableText ? 0 : undefined}
      style={selectableText ? { userSelect: 'all', WebkitUserSelect: 'all' } : undefined}
      onKeyDown={selectableText ? (event) => {
        if (event.target !== event.currentTarget || !(event.ctrlKey || event.metaKey) ||
          event.altKey || event.shiftKey || event.key.toLowerCase() !== 'c') return;
        // Select only the diagnostic, not the whole dialog, for native Ctrl/Cmd+C.
        const selection = event.currentTarget.ownerDocument.getSelection();
        selection?.selectAllChildren(event.currentTarget);
      } : undefined}
      onBlur={selectableText ? (event) => {
        const selection = event.currentTarget.ownerDocument.getSelection();
        if (event.currentTarget.contains(selection?.anchorNode ?? null)
          && event.currentTarget.contains(selection?.focusNode ?? null)) selection?.removeAllRanges();
      } : undefined}
    >
      {iconNode}
      <span className="inline-notice-text">{children}</span>
      {action}
    </span>
  );
};
