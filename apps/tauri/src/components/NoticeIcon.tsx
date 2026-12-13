import React from 'react';
import { AlertCircle, AlertTriangle, CheckCircle2, Info } from 'lucide-react';
import type { NoticeTone } from '../types';

interface NoticeIconProps {
  tone: NoticeTone;
  size?: number;
  strokeWidth?: number;
  className?: string;
}

/** 统一语义图标：供 Toast、行内通知与状态横幅共用。 */
export const NoticeIcon: React.FC<NoticeIconProps> = ({
  tone,
  size = 13,
  strokeWidth = 1.5,
  className,
}) => {
  switch (tone) {
    case 'success':
      return <CheckCircle2 size={size} strokeWidth={strokeWidth} className={className} aria-hidden="true" />;
    case 'warning':
      return <AlertTriangle size={size} strokeWidth={strokeWidth} className={className} aria-hidden="true" />;
    case 'error':
      return <AlertCircle size={size} strokeWidth={strokeWidth} className={className} aria-hidden="true" />;
    case 'info':
    default:
      return <Info size={size} strokeWidth={strokeWidth} className={className} aria-hidden="true" />;
  }
};
