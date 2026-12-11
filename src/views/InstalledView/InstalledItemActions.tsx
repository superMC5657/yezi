import React from 'react';
import { useTranslation } from 'react-i18next';
import {
  Copy,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  FileText,
  LoaderCircle,
  Lock,
  MinusCircle,
  MoreHorizontal,
  Pencil,
  Play,
  RotateCcw,
  Search,
  SkipForward,
  Trash2,
  Unlock,
} from 'lucide-react';
import { isInstalledVersionEditable, type InstalledApp, type UpdateItem } from '../../types';
import { FlyoutMenu } from '../../components/FlyoutMenu';
import { ManageMenuItem } from '../manage/ManageMenuItem';

/** 行内需要二次确认的动作类型。 */
export type ConfirmActionKind = 'uninstall' | 'unmanage' | 'probe';

interface InstalledItemActionsProps {
  app: InstalledApp;
  isFrozen: boolean;
  isHidden: boolean;
  isMenuOpen: boolean;
  isUninstallingLoading?: boolean;
  confirmingKind?: ConfirmActionKind | null;
  /** 该应用正在探测版本：菜单项置灰。 */
  isProbingVersion?: boolean;
  /** 该应用正在行内编辑版本：菜单项置灰。 */
  isEditingVersion?: boolean;
  onTriggerUninstall: (id: string) => void;
  onTriggerUnmanage: (id: string) => void;
  /** 手动探测版本（运行主程序 `--version`）；缺席时不提供入口。 */
  onTriggerProbeVersion?: (id: string) => void;
  /** 打开行内版本编辑；缺席时不提供入口。 */
  onEditVersion?: (id: string) => void;
  onCancelConfirm: () => void;
  onLaunch: (id: string) => void;
  onOpenDetail?: (id: string) => void;
  onCopyPath?: (id: string, path: string) => void;
  onToggleMenu: (id: string, e: React.MouseEvent) => void;
  onCloseMenu: () => void;
  onToggleRuleFrozen?: (appId: string, isFrozen: boolean) => Promise<boolean | void>;
  onToggleRuleHidden?: (appId: string, isHidden: boolean) => Promise<boolean | void>;
  /** 该行有可用更新时传入：主按钮由「启动」换为「更新」，「启动」收进更多菜单。 */
  updateActions?: RowUpdateActions;
}

/** 有可用更新的行的更新状态与动作（已绑定到该行）。 */
export interface RowUpdateActions {
  item: UpdateItem;
  isUpdating: boolean;
  /** 批量更新或检查进行中，行内更新按钮暂不可点。 */
  isBlocked: boolean;
  isChangelogOpen: boolean;
  onToggleChangelog: () => void;
  onApply: () => void;
  onSkip?: () => Promise<boolean | void>;
}

/** 卸载 / 取消管理 / 探测版本二次确认的按钮变体与文案键。 */
const CONFIRM_VARIANTS = {
  uninstall: {
    className: 'btn-danger btn-tinted',
    label: 'installed.confirm_uninstall',
    tooltip: 'installed.confirm_uninstall_tooltip',
  },
  unmanage: {
    className: 'btn-warning btn-tinted',
    label: 'installed.confirm_unmanage',
    tooltip: 'installed.confirm_unmanage_tooltip',
  },
  probe: {
    className: 'btn-secondary',
    label: 'installed.confirm_probe_version',
    tooltip: 'installed.confirm_probe_version_tooltip',
  },
} as const;

/** 已装行固定宽度的动作簇，支持就地展开卸载/取消管理/探测版本的二次确认。 */
export const InstalledItemActions: React.FC<InstalledItemActionsProps> = ({
  app,
  isFrozen,
  isHidden,
  isMenuOpen,
  isUninstallingLoading = false,
  confirmingKind = null,
  isProbingVersion = false,
  isEditingVersion = false,
  onTriggerUninstall,
  onTriggerUnmanage,
  onTriggerProbeVersion,
  onEditVersion,
  onCancelConfirm,
  onLaunch,
  onOpenDetail,
  onCopyPath,
  onToggleMenu,
  onCloseMenu,
  onToggleRuleFrozen,
  onToggleRuleHidden,
  updateActions,
}) => {
  const { t } = useTranslation();

  if (isUninstallingLoading) {
    return (
      <div className="installed-actions-group">
        <button
          type="button"
          className="btn-fluent btn-compact btn-danger btn-tinted"
          aria-busy="true"
          disabled
          title={t('installed.uninstalling_tooltip')}
        >
          <LoaderCircle size={13} strokeWidth={1.5} className="icon-spin" aria-hidden="true" />
          <span>{t('installed.uninstalling')}</span>
        </button>
      </div>
    );
  }

  const confirmHandlers: Record<ConfirmActionKind, ((id: string) => void) | undefined> = {
    uninstall: onTriggerUninstall,
    unmanage: onTriggerUnmanage,
    probe: onTriggerProbeVersion,
  };
  const activeConfirmHandler = confirmingKind ? confirmHandlers[confirmingKind] : undefined;

  if (confirmingKind && activeConfirmHandler) {
    const variant = CONFIRM_VARIANTS[confirmingKind];
    return (
      <div className="installed-actions-group" role="group" aria-live="polite">
        <button
          type="button"
          className={`btn-fluent btn-compact ${variant.className}`}
          onClick={() => activeConfirmHandler(app.app_id)}
          title={t(variant.tooltip)}
        >
          {t(variant.label)}
        </button>
        <button
          type="button"
          className="btn-fluent btn-compact btn-ghost"
          onClick={onCancelConfirm}
          title={t('installed.cancel_confirm_tooltip')}
        >
          {t('common.cancel')}
        </button>
      </div>
    );
  }

  const u = updateActions;
  const changelogLabel = u?.isChangelogOpen
    ? t('installed.collapse_changelog')
    : t('installed.view_changelog');
  const versionEditable = isInstalledVersionEditable(app);
  // 仅无静态版本源且不由包管理器托管的应用，开放手动设置/修改与探测（含重探）入口。
  const canEditVersion = Boolean(onEditVersion) && versionEditable;
  const canProbeVersion = Boolean(onTriggerProbeVersion) && versionEditable;
  const hasNavItems =
    Boolean(u) || Boolean(onOpenDetail) || Boolean(app.install_path && onCopyPath) || canEditVersion || canProbeVersion;
  const hasRuleItems = Boolean(onToggleRuleFrozen) || Boolean(onToggleRuleHidden) || Boolean(u?.onSkip);

  return (
    <div className="installed-actions-group">
      {u && (
        <button
          type="button"
          className="btn-fluent btn-compact btn-ghost btn-icon-only"
          aria-expanded={u.isChangelogOpen}
          aria-label={changelogLabel}
          title={changelogLabel}
          onClick={u.onToggleChangelog}
        >
          <FileText size={14} strokeWidth={1.5} />
        </button>
      )}

      {u ? (
        <button
          type="button"
          className="btn-fluent btn-compact btn-secondary"
          disabled={u.isUpdating || u.isBlocked}
          onClick={u.onApply}
          title={t('installed.latest_version', { version: u.item.latest_version })}
        >
          {u.isUpdating ? (
            <RotateCcw size={13} strokeWidth={1.5} className="icon-spin" aria-hidden="true" />
          ) : (
            <Download size={13} strokeWidth={1.5} aria-hidden="true" />
          )}
          <span>{u.isUpdating ? t('installed.updating') : t('installed.update_now')}</span>
        </button>
      ) : (
        <button
          type="button"
          className="btn-fluent btn-compact btn-secondary"
          onClick={() => onLaunch(app.app_id)}
          title={t('installed.launch_tooltip')}
        >
          <Play size={13} strokeWidth={1.5} aria-hidden="true" />
          <span>{t('installed.launch')}</span>
        </button>
      )}

      <div style={{ position: 'relative' }}>
        <button
          type="button"
          className="btn-fluent btn-compact btn-ghost btn-icon-only"
          aria-expanded={isMenuOpen}
          onClick={(e) => onToggleMenu(app.app_id, e)}
          title={t('installed.more_options_tooltip')}
          aria-label={t('installed.more_options')}
        >
          <MoreHorizontal size={14} strokeWidth={1.5} />
        </button>

        <FlyoutMenu isOpen={isMenuOpen} onClose={onCloseMenu} align="right" width={210}>
          <div style={{ display: 'flex', flexDirection: 'column', gap: '2px', width: '100%' }}>
            {u && (
              <ManageMenuItem
                icon={<Play size={13} strokeWidth={1.5} />}
                label={t('installed.launch')}
                title={t('installed.launch_tooltip')}
                onClick={() => {
                  onCloseMenu();
                  onLaunch(app.app_id);
                }}
              />
            )}

            {onOpenDetail && (
              <ManageMenuItem
                icon={<ExternalLink size={13} strokeWidth={1.5} />}
                label={t('installed.view_details')}
                onClick={() => {
                  onCloseMenu();
                  onOpenDetail(app.app_id);
                }}
              />
            )}

            {app.install_path && onCopyPath && (
              <ManageMenuItem
                icon={<Copy size={13} strokeWidth={1.5} />}
                label={t('installed.copy_path_menu')}
                onClick={() => {
                  onCloseMenu();
                  onCopyPath(app.app_id, app.install_path);
                }}
              />
            )}

            {canEditVersion && (
              <ManageMenuItem
                icon={<Pencil size={13} strokeWidth={1.5} />}
                label={app.version.trim() ? t('installed.edit_version') : t('installed.set_version')}
                title={t('installed.edit_version_tooltip')}
                disabled={isProbingVersion || isEditingVersion}
                onClick={() => {
                  onCloseMenu();
                  onEditVersion?.(app.app_id);
                }}
              />
            )}

            {canProbeVersion && (
              <ManageMenuItem
                icon={<Search size={13} strokeWidth={1.5} />}
                label={
                  isProbingVersion
                    ? t('installed.probing_version')
                    : app.version.trim()
                      ? t('installed.reprobe_version')
                      : t('installed.probe_version')
                }
                title={t('installed.probe_version_tooltip')}
                disabled={isProbingVersion}
                onClick={() => {
                  onCloseMenu();
                  onTriggerProbeVersion?.(app.app_id);
                }}
              />
            )}

            {hasNavItems && hasRuleItems && <div className="flyout-divider" />}

            {u?.onSkip && (
              <ManageMenuItem
                icon={<SkipForward size={13} strokeWidth={1.5} />}
                label={t('installed.skip_version')}
                title={t('installed.skip_version_tooltip')}
                onClick={async () => {
                  onCloseMenu();
                  await u.onSkip?.();
                }}
              />
            )}

            {onToggleRuleFrozen && (
              <ManageMenuItem
                icon={isFrozen ? <Unlock size={13} strokeWidth={1.5} /> : <Lock size={13} strokeWidth={1.5} />}
                label={isFrozen ? t('installed.unlock_version') : t('installed.lock_version')}
                badge={isFrozen ? t('installed.locked') : undefined}
                title={isFrozen ? t('installed.unlock_version_tooltip') : t('installed.lock_version_tooltip')}
                onClick={async () => {
                  onCloseMenu();
                  await onToggleRuleFrozen(app.app_id, !isFrozen);
                }}
              />
            )}

            {onToggleRuleHidden && (
              <ManageMenuItem
                icon={isHidden ? <Eye size={13} strokeWidth={1.5} /> : <EyeOff size={13} strokeWidth={1.5} />}
                label={isHidden ? t('installed.unhide_app') : t('installed.hide_app')}
                badge={isHidden ? t('installed.hidden') : undefined}
                title={isHidden ? t('installed.unhide_app_tooltip') : t('installed.hide_app_tooltip')}
                onClick={async () => {
                  onCloseMenu();
                  await onToggleRuleHidden(app.app_id, !isHidden);
                }}
              />
            )}

            <div className="flyout-divider" />

            <ManageMenuItem
              icon={<Trash2 size={13} strokeWidth={1.5} />}
              label={t('installed.uninstall')}
              danger
              title={t('installed.uninstall_tooltip')}
              onClick={() => {
                onCloseMenu();
                onTriggerUninstall(app.app_id);
              }}
            />

            <ManageMenuItem
              icon={<MinusCircle size={13} strokeWidth={1.5} />}
              label={t('installed.unmanage')}
              danger
              title={t('installed.unmanage_tooltip')}
              onClick={() => {
                onCloseMenu();
                onTriggerUnmanage(app.app_id);
              }}
            />
          </div>
        </FlyoutMenu>
      </div>
    </div>
  );
};
