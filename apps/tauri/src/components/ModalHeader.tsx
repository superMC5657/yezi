import React from 'react';
import { X } from 'lucide-react';

interface ModalHeaderProps {
  /** 标题节点 id，供 `ModalShell ariaLabelledBy` 引用。 */
  titleId?: string;
  /** 标题前的应用图标；传入后按实体名片头部排版，标题与图标垂直居中。 */
  icon?: React.ReactNode;
  title: React.ReactNode;
  subtitle?: React.ReactNode;
  /** 标题区下方的补充内容（如合集备注）。 */
  children?: React.ReactNode;
  /** 关闭钮左侧的操作；按钮用 `btn-compact`，与 28px 关闭钮同高。 */
  actions?: React.ReactNode;
  onClose: () => void;
  closeLabel: string;
  closeDisabled?: boolean;
}

/** 标题型弹窗头部：标题 + 可选副标题，右侧操作区与关闭钮，间距与字号由 `.modal-header` 统一提供。 */
export const ModalHeader: React.FC<ModalHeaderProps> = ({
  titleId,
  icon,
  title,
  subtitle,
  children,
  actions,
  onClose,
  closeLabel,
  closeDisabled = false,
}) => (
  <div className={`modal-header${icon ? ' modal-header-hero' : ''}`}>
    {icon}
    <div className="modal-heading">
      <h3 id={titleId} className="modal-title">
        {title}
      </h3>
      {subtitle && <p className="modal-subtitle">{subtitle}</p>}
      {children}
    </div>
    <div className="modal-header-actions">
      {actions}
      <button
        type="button"
        className="modal-header-btn modal-close-btn"
        onClick={onClose}
        disabled={closeDisabled}
        aria-label={closeLabel}
      >
        <X size={14} strokeWidth={1.5} aria-hidden="true" />
      </button>
    </div>
  </div>
);
