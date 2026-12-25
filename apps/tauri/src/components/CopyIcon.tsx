import React from 'react';
import { Check, Copy, type LucideIcon } from 'lucide-react';

interface CopyIconProps {
  copied: boolean;
  size?: number;
  /** 未复制时的图标。 */
  icon?: LucideIcon;
}

/** 复制按钮的图标。复制成功后原位换成对勾，按钮的文字和宽度都不变。 */
export const CopyIcon: React.FC<CopyIconProps> = ({ copied, size = 13, icon: Idle = Copy }) => (
  <span
    className="copy-icon"
    data-copied={copied}
    style={{ width: size, height: size }}
    aria-hidden="true"
  >
    <Idle size={size} strokeWidth={1.5} />
    <Check size={size} strokeWidth={2} />
  </span>
);
