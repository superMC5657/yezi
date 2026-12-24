import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import { LoaderCircle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AppIconFrame } from '../../components/AppIconFrame';
import { CountBadge } from '../../components/CountBadge';
import { FlyoutMenu } from '../../components/FlyoutMenu';

export interface UpdateAllTarget {
  id: string;
  name: string;
  icon: string;
  version: string;
}

interface UpdateAllButtonProps {
  /** 确认后会更新的应用，与面板里列出的一致。 */
  targets: UpdateAllTarget[];
  isUpdating: boolean;
  disabled: boolean;
  onConfirm: () => void;
}

/** 「全部更新」会连续安装多个应用：先在面板里列出清单，确认后才开始。 */
export function UpdateAllButton({ targets, isUpdating, disabled, onConfirm }: UpdateAllButtonProps): React.ReactElement {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const titleId = useId();
  const close = useCallback(() => setOpen(false), []);

  // 检查或更新一开始，清单就不再可靠
  useEffect(() => {
    if (disabled) close();
  }, [disabled, close]);

  return (
    <div
      className="update-all"
      onKeyDown={(event) => {
        if (event.key !== 'Escape' || !open) return;
        event.stopPropagation();
        triggerRef.current?.focus();
        close();
      }}
      onBlur={(event) => {
        if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) close();
      }}
    >
      <button
        ref={triggerRef}
        type="button"
        className="btn-fluent btn-ghost btn-compact"
        aria-haspopup="dialog"
        aria-expanded={open}
        disabled={disabled}
        onClick={() => setOpen((prev) => !prev)}
      >
        {isUpdating && <LoaderCircle size={13} strokeWidth={1.5} className="icon-spin" aria-hidden="true" />}
        {isUpdating ? t('installed.updating_all') : t('installed.update_all')}
      </button>
      <FlyoutMenu isOpen={open && !disabled} onClose={close} align="right" width={308}>
        <div className="update-all-panel" role="dialog" aria-labelledby={titleId}>
          <div id={titleId} className="update-all-title">
            {t('installed.update_all_title')}
            <CountBadge value={targets.length} />
          </div>
          <ul className="update-all-list">
            {targets.map((target) => (
              <li key={target.id}>
                <AppIconFrame size="sm" icon={target.icon} name={target.name} appId={target.id} />
                <span className="update-all-name" title={target.name}>{target.name}</span>
                <span className="update-all-version" title={target.version}>{target.version}</span>
              </li>
            ))}
          </ul>
          <div className="flyout-divider" />
          <div className="update-all-actions">
            {/* 焦点先落在「取消」，连按回车不会直接开始更新 */}
            <button
              type="button"
              autoFocus
              className="btn-fluent btn-ghost btn-compact"
              onClick={() => {
                triggerRef.current?.focus();
                close();
              }}
            >
              {t('installed.cancel_confirm_tooltip')}
            </button>
            <button
              type="button"
              className="btn-fluent btn-primary btn-compact"
              onClick={() => {
                close();
                onConfirm();
              }}
            >
              {t('installed.update_all_start')}
            </button>
          </div>
        </div>
      </FlyoutMenu>
    </div>
  );
}
