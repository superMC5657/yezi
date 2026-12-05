import React from 'react';
import type { NoticeTone } from '../types';
import { NoticeIcon } from './NoticeIcon';

interface StatusBannerProps {
  tone: NoticeTone;
  children: React.ReactNode;
  icon?: React.ReactNode | false;
  actions?: React.ReactNode;
  role?: 'status' | 'alert';
  className?: string;
  dataTestId?: string;
}

/** 持久状态与提示横幅原语：统一页顶提示条、离线降级条与告警卡片视觉。 */
export const StatusBanner: React.FC<StatusBannerProps> = ({
  tone,
  children,
  icon,
  actions,
  role = tone === 'error' ? 'alert' : 'status',
  className,
  dataTestId,
}) => {
  const iconNode =
    icon === false ? null : (
      <span className="status-banner-icon" aria-hidden="true">
        {icon ?? <NoticeIcon tone={tone} size={14} />}
      </span>
    );

  return (
    <div
      className={`status-banner is-${tone}${className ? ` ${className}` : ''}`}
      role={role}
      data-testid={dataTestId}
    >
      <div className="status-banner-main">
        {iconNode}
        <span className="status-banner-text">{children}</span>
      </div>
      {actions && <div className="status-banner-actions">{actions}</div>}
    </div>
  );
};
