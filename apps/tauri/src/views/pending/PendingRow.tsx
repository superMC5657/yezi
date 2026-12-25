/** 收录页的一行：图标、名称、简介，右侧是当前状态的主要动作与更多菜单。 */
import React, { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { ParseKeys } from 'i18next';
import { Copy, Link2, MoreHorizontal, Pencil, Trash2, Undo2, type LucideIcon } from 'lucide-react';
import { AppIconFrame } from '../../components/AppIconFrame';
import { FlyoutMenu } from '../../components/FlyoutMenu';
import { ManageMenuItem } from '../manage/ManageMenuItem';
import { rowClickHandler } from '../manage/rowClick';
import { entryGroup, resolvePendingDraftDescription, type CustomDraftEntry, type PendingGroupId } from './draftModel';

type PendingMenuAction = 'edit' | 'link' | 'duplicate' | 'delete' | 'revert' | 'withdraw';
export type PendingRowAction = PendingMenuAction | 'collect' | 'submit';

/** 各状态的主要动作；其余状态的主要动作是打开已有的 Issue。 */
const PRIMARY_ACTIONS: Partial<Record<PendingGroupId, { action: PendingRowAction; label: ParseKeys; title?: ParseKeys }>> = {
  draft: { action: 'collect', label: 'pending.collect_local' },
  to_submit: { action: 'submit', label: 'pending.pr.submit_pr', title: 'pending.pr.prefill_hint' },
};

const MENU_ACTIONS: Record<PendingGroupId, readonly PendingMenuAction[]> = {
  draft: ['edit', 'delete'],
  to_submit: ['link', 'revert'],
  submitted: ['withdraw', 'delete'],
  archived: ['duplicate', 'delete'],
};

interface MenuEntry {
  icon: LucideIcon;
  label: ParseKeys;
  title?: ParseKeys;
  /** 需要再次确认时确认按钮的文字与颜色。 */
  confirm?: { label: ParseKeys; className: string };
}

const MENU_ENTRIES: Record<PendingMenuAction, MenuEntry> = {
  edit: { icon: Pencil, label: 'pending.edit' },
  link: { icon: Link2, label: 'pending.add_issue_link' },
  duplicate: { icon: Copy, label: 'pending.duplicate_as_new_draft' },
  delete: {
    icon: Trash2,
    label: 'pending.delete',
    title: 'pending.delete_hint',
    confirm: { label: 'pending.confirm_delete', className: 'btn-danger btn-tinted' },
  },
  revert: {
    icon: Undo2,
    label: 'pending.revert_to_draft',
    confirm: { label: 'pending.confirm_revert', className: 'btn-warning btn-tinted' },
  },
  withdraw: {
    icon: Undo2,
    label: 'pending.withdraw_submitted',
    confirm: { label: 'pending.confirm_revert', className: 'btn-warning btn-tinted' },
  },
};

const CONFIRM_TIMEOUT_MS = 4000;

interface PendingRowProps {
  entry: CustomDraftEntry;
  /** 点击整行：草稿打开编辑弹窗，其余打开应用详情。 */
  onOpen?: () => void;
  busy: boolean;
  onAction: (action: PendingRowAction, entry: CustomDraftEntry) => Promise<void> | void;
}

export const PendingRow: React.FC<PendingRowProps> = ({ entry, busy, onOpen: openEntry, onAction }) => {
  const { t, i18n } = useTranslation();
  const { id, item } = entry;
  const group = entryGroup(entry);
  const [menuOpen, setMenuOpen] = useState(false);
  const [confirming, setConfirming] = useState<PendingMenuAction | null>(null);
  const onOpen = busy ? undefined : openEntry;
  const menuTrigger = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!confirming) return;
    const timer = setTimeout(() => setConfirming(null), CONFIRM_TIMEOUT_MS);
    return () => clearTimeout(timer);
  }, [confirming]);

  const run = (action: PendingRowAction) => {
    if (busy) return;
    setConfirming(null);
    void onAction(action, entry);
  };

  const chooseMenu = (action: PendingMenuAction) => {
    // 菜单项随菜单一起移除，先把焦点还给触发按钮，弹窗关闭后才有落点。
    menuTrigger.current?.focus();
    setMenuOpen(false);
    if (MENU_ENTRIES[action].confirm) setConfirming(action);
    else void run(action);
  };

  const name = item.name || id;
  const openTitle = onOpen && t(group === 'draft' ? 'pending.edit' : 'app.view_details');
  const primary = PRIMARY_ACTIONS[group];
  const confirm = confirming && MENU_ENTRIES[confirming].confirm;

  return (
    <div className={`manage-row${menuOpen ? ' is-menu-open' : ''}`} data-testid="pending-row">
      <div className={`manage-row-main${onOpen ? ' is-clickable' : ''}`} onClick={rowClickHandler(onOpen)}>
        <div className="manage-identity">
          <AppIconFrame icon={item.icon} name={name} appId={id} onClick={onOpen} title={openTitle} />
          <div className="manage-identity-text" title={id}>
            <div className="manage-title-line">
              <span className={`manage-app-name${onOpen ? ' is-clickable' : ''}`}>{name}</span>
            </div>
            <div className="manage-meta-line">
              <span className="manage-extra-text is-truncated">
                {resolvePendingDraftDescription(item, i18n.language) || id}
              </span>
            </div>
          </div>
        </div>

        <div className="manage-row-actions" data-row-click-ignore>
          {confirming && confirm ? (
            <div className="installed-actions-group" role="group" aria-live="polite">
              <button
                type="button"
                className={`btn-fluent btn-compact ${confirm.className}`}
                disabled={busy}
                onClick={() => void run(confirming)}
              >
                {t(confirm.label)}
              </button>
              <button type="button" className="btn-fluent btn-compact btn-ghost" onClick={() => setConfirming(null)}>
                {t('common.cancel')}
              </button>
            </div>
          ) : (
            <div className="installed-actions-group">
              {primary ? (
                <button
                  type="button"
                  className="btn-fluent btn-compact btn-fill"
                  disabled={busy}
                  title={primary.title && t(primary.title)}
                  onClick={() => void run(primary.action)}
                >
                  {t(primary.label)}
                </button>
              ) : entry.pr_url && (
                <a
                  className="btn-fluent btn-compact btn-fill"
                  href={entry.pr_url}
                  target="_blank"
                  rel="noreferrer"
                  title={entry.pr_url}
                >
                  {t('pending.pr.open_pr')}
                </a>
              )}
              <div className="pending-row-menu">
                <button
                  ref={menuTrigger}
                  type="button"
                  className="btn-fluent btn-compact btn-ghost btn-icon-only"
                  aria-expanded={menuOpen}
                  aria-label={t('installed.more_options')}
                  title={t('installed.more_options')}
                  disabled={busy}
                  onClick={() => setMenuOpen((open) => !open)}
                >
                  <MoreHorizontal size={14} strokeWidth={1.5} aria-hidden="true" />
                </button>
                <FlyoutMenu isOpen={menuOpen} onClose={() => setMenuOpen(false)}>
                  {MENU_ACTIONS[group].map((action) => {
                    if (group === 'archived' && action === 'delete' && !entry.can_delete_archive) return null;
                    const { icon: Icon, label, title } = MENU_ENTRIES[action];
                    return (
                      <ManageMenuItem
                        key={action}
                        icon={<Icon size={13} strokeWidth={1.5} />}
                        label={t(label)}
                        title={title && t(title)}
                        danger={action === 'delete'}
                        onClick={() => chooseMenu(action)}
                      />
                    );
                  })}
                </FlyoutMenu>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
