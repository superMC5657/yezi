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
    >
      {iconNode}
      <span className="inline-notice-text">{children}</span>
      {action}
    </span>
  );
};
