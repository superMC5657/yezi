/** 收录弹窗的表单字段：标签在上，控件在下并占满整列，校验问题写在控件下方。 */
import React from 'react';
import { ChevronDown, ChevronUp } from 'lucide-react';
import { SettingsHint } from '../../components/SettingsRow';

/** 代码类取值（仓库、协议、链接等）关闭输入法联想与首字母大写。 */
export const CODE_INPUT = {
  autoComplete: 'off',
  autoCorrect: 'off',
  autoCapitalize: 'none',
  spellCheck: false,
} as const;

interface PendingFieldProps {
  label: string;
  /** 补充说明，收在标签旁的图标里。 */
  hint?: string;
  /** 占满整行；不传则占两列中的一列。 */
  wide?: boolean;
  /** 控件下方的校验问题，没有时不占高度。 */
  error?: React.ReactNode;
  children?: React.ReactNode;
}

export const PendingField: React.FC<PendingFieldProps> = ({ label, hint, wide = false, error, children }) => (
  <div className={`pending-field${wide ? ' is-wide' : ''}`}>
    <span className="pending-field-label">
      <span>{label}</span>
      {hint && <SettingsHint text={hint} />}
    </span>
    {children}
    {error}
  </div>
);

interface PendingTextFieldProps extends Omit<React.InputHTMLAttributes<HTMLInputElement>, 'onChange'> {
  label: string;
  value: string;
  onChange: (value: string) => void;
  invalid?: boolean;
}

/** 单行输入框：名称由上方标签给出，这里只作读屏文本。 */
export const PendingTextField: React.FC<PendingTextFieldProps> = ({ label, onChange, invalid = false, ...rest }) => (
  <div className="settings-field">
    <input
      className="settings-input"
      aria-label={label}
      aria-invalid={invalid || undefined}
      onChange={(event) => onChange(event.target.value)}
      {...rest}
    />
  </div>
);

interface PendingSectionProps {
  title: string;
  open: boolean;
  onToggle: () => void;
  testId?: string;
  children: React.ReactNode;
}

/** 可收起的一组字段，点击整行标题展开。 */
export const PendingSection: React.FC<PendingSectionProps> = ({ title, open, onToggle, testId, children }) => {
  const Chevron = open ? ChevronUp : ChevronDown;
  return (
    <div className="pending-section" data-testid={testId}>
      <button type="button" className="pending-section-toggle" aria-expanded={open} onClick={onToggle}>
        <span>{title}</span>
        <Chevron size={16} strokeWidth={1.5} aria-hidden="true" />
      </button>
      {open && <div className="pending-fields">{children}</div>}
    </div>
  );
};
