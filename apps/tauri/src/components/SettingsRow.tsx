import React from 'react';
import { ChevronDown, ChevronUp, Info } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { CountBadge } from './CountBadge';

interface SettingsRowProps {
  title: string;
  /** 补充说明，收在标题右侧的图标里，悬停或聚焦时显示。 */
  hint?: string;
  /** 标题角标；为 0 时不显示。 */
  count?: number;
  /** 标题下方的状态或操作结果，没有时不占行高。 */
  status?: React.ReactNode;
  /** 右侧控件。 */
  children?: React.ReactNode;
  /** 展开后的明细，另起一行并占满宽度。 */
  details?: React.ReactNode;
  testId?: string;
}

/** 标题旁的说明图标，悬停或聚焦时显示文字。 */
export const SettingsHint: React.FC<{ text: string }> = ({ text }) => (
  <span className="settings-hint" tabIndex={0} role="note" aria-label={text}>
    <Info size={13} strokeWidth={1.5} aria-hidden="true" />
    <span className="settings-hint-bubble popover-surface" aria-hidden="true">{text}</span>
  </span>
);

/** 设置行：左侧一个标题，右侧一组控件。 */
export const SettingsRow: React.FC<SettingsRowProps> = ({
  title,
  hint,
  count = 0,
  status,
  children,
  details,
  testId,
}) => (
  <div className="settings-row" data-testid={testId}>
    <div className="settings-row-info">
      <span className="settings-row-title">
        <span>{title}</span>
        <CountBadge value={count} hideZero />
        {hint && <SettingsHint text={hint} />}
      </span>
      {status}
    </div>
    {children && <div className="settings-row-controls">{children}</div>}
    {details && <div className="settings-row-details">{details}</div>}
  </div>
);

interface SettingsIconButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  /** 按钮名称，用作悬停提示与读屏文本。 */
  label: string;
}

/** 设置行的次要动作：只显示图标，名称在悬停时给出。 */
export const SettingsIconButton: React.FC<SettingsIconButtonProps> = ({ label, title, children, ...rest }) => (
  <button
    type="button"
    className="btn-fluent btn-ghost btn-compact btn-icon-only"
    aria-label={label}
    title={title ?? label}
    {...rest}
  >
    {children}
  </button>
);

interface SettingsDisclosureProps {
  open: boolean;
  onToggle: () => void;
  disabled?: boolean;
}

/** 展开或收起设置行的明细。箭头方向已经说明作用，名称只给读屏软件。 */
export const SettingsDisclosure: React.FC<SettingsDisclosureProps> = ({ open, onToggle, disabled }) => {
  const { t } = useTranslation();
  const Chevron = open ? ChevronUp : ChevronDown;
  return (
    <SettingsIconButton
      label={open ? t('common.collapse') : t('common.expand')}
      title=""
      aria-expanded={open}
      disabled={disabled}
      onClick={onToggle}
    >
      <Chevron strokeWidth={1.5} />
    </SettingsIconButton>
  );
};
