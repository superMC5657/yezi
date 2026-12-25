/** 收录草稿弹窗：新建、编辑、收录与删除。失败写在弹窗底部，成功后关闭并用轻提示告知。 */
import React, { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { AppIconFrame } from '../../components/AppIconFrame';
import { InlineConfirmButton } from '../../components/InlineConfirmButton';
import { InlineNotice } from '../../components/InlineNotice';
import { ModalHeader } from '../../components/ModalHeader';
import { ModalShell } from '../../components/ModalShell';
import { useFeedbackState, type FeedbackEntry } from '../../components/useFeedbackState';
import type { CustomAppsStore } from '../../app/hooks/useCustomApps';
import { isDraftAlreadyCataloged, isDraftIdConflict } from '../../services/customDraftErrors';
import type { ShowToast } from '../../types';
import { PendingDraftForm } from './PendingDraftForm';
import { errorMessage, reportCommitted } from './reportCommitted';
import { usePendingDraftEditor } from './usePendingDraftEditor';
import type { PendingDraftErrors, PendingDraftItem } from './draftModel';

interface PendingDraftDialogProps {
  /** 打开时载入的内容。 */
  item: PendingDraftItem;
  /** 正在编辑的草稿 ID；新建时为空。 */
  sourceId: string | null;
  versionToken?: string;
  /** 打开时就要标出的问题（在列表里直接收录、校验没有通过）。 */
  errors?: PendingDraftErrors;
  /** 打开时显示的提示。 */
  notice?: FeedbackEntry;
  customApps: Pick<CustomAppsStore, 'handleSaveCustomApp' | 'handleCollectLocalApp' | 'handleDeleteCustomApp'>;
  onNotify?: ShowToast;
  /** 新建的草稿已保存。 */
  onCreated: () => void;
  onClose: () => void;
}

export const PendingDraftDialog: React.FC<PendingDraftDialogProps> = ({
  item,
  sourceId,
  versionToken,
  errors,
  notice,
  customApps,
  onNotify,
  onCreated,
  onClose,
}) => {
  const { t } = useTranslation();
  const titleId = useId();
  const editor = usePendingDraftEditor(item, errors);
  const { feedback, show, clear } = useFeedbackState();
  const [busy, setBusy] = useState(false);
  const version = useRef(versionToken);
  // 有改动时第一次关闭只提醒，再次关闭才放弃；继续编辑后重新提醒。
  const [discardArmed, setDiscardArmed] = useState(false);
  const bodyRef = useRef<HTMLDivElement>(null);
  const focusError = useRef(false);

  useEffect(() => {
    if (errors) {
      focusError.current = true;
      show(t('pending.fix_errors'), 'warning');
    } else if (notice) {
      show(notice.text, notice.tone);
    }
    // 只在打开时执行一次。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // 改动后撤掉上一次操作留下的提示。
  const edited = editor.item;
  const lastEdited = useRef(edited);
  useEffect(() => {
    if (lastEdited.current === edited) return;
    lastEdited.current = edited;
    setDiscardArmed(false);
    clear();
  }, [edited, clear]);

  // 写入期间控件停用，等恢复后再把焦点移到第一个有问题的字段。
  useEffect(() => {
    if (busy || !focusError.current) return;
    focusError.current = false;
    const first = bodyRef.current?.querySelector('.pending-field-error');
    const control = first?.closest('.pending-field')?.querySelector<HTMLElement>('input, textarea, button');
    if (control) control.focus();
    else first?.scrollIntoView?.({ block: 'center' });
  }, [busy, editor.errors]);

  const run = async (task: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    setDiscardArmed(false);
    clear();
    try {
      await task();
    } finally {
      setBusy(false);
    }
  };

  const validate = async (strict: boolean): Promise<boolean> => {
    try {
      if (await editor.validate(strict)) return true;
      focusError.current = true;
      show(t('pending.fix_errors'), 'warning');
    } catch {
      show(t('pending.validation_unavailable'), 'warning');
    }
    return false;
  };

  /** 保存当前内容，失败时说明原因并返回空。 */
  const write = async () => {
    const { id } = editor.item;
    try {
      const saved = await customApps.handleSaveCustomApp(editor.item, sourceId, version.current);
      version.current = saved.entry.version_token;
      editor.markSaved();
      return saved;
    } catch (error) {
      if (isDraftAlreadyCataloged(error)) show(t('pending.from_repo.cataloged', { id }), 'warning');
      else if (isDraftIdConflict(error)) show(t('pending.duplicate_conflict_hint', { id }), 'warning');
      else show(t('pending.save_failed', { id, error: errorMessage(error) }), 'error');
      return null;
    }
  };

  const save = () => run(async () => {
    if (!(await validate(false))) return;
    const saved = await write();
    if (!saved) return;
    if (!sourceId) onCreated();
    onClose();
    reportCommitted(t, onNotify, 'pending.saved', saved.entry.id, saved.refreshFailure);
  });

  // 收录的是已保存的内容，有改动时先保存；两步各自可能失败。
  const collect = (id: string) => run(async () => {
    if (!(await validate(true))) return;
    const wrote = editor.dirty;
    if (wrote && !(await write())) return;
    try {
      const { refreshFailure } = await customApps.handleCollectLocalApp(id);
      onClose();
      reportCommitted(t, onNotify, 'pending.collected', id, refreshFailure);
    } catch (error) {
      show(t(wrote ? 'pending.saved_collect_failed' : 'pending.collect_failed', { id, error: errorMessage(error) }), 'error');
    }
  });

  const remove = (id: string) => run(async () => {
    try {
      const { refreshFailure } = await customApps.handleDeleteCustomApp(id, version.current ?? '');
      onClose();
      reportCommitted(t, onNotify, 'pending.deleted', id, refreshFailure);
    } catch (error) {
      show(t('pending.delete_failed', { id, error: errorMessage(error) }), 'error');
    }
  });

  const requestClose = () => {
    if (busy) return;
    if (!editor.dirty || discardArmed) {
      onClose();
      return;
    }
    setDiscardArmed(true);
    show(t('pending.unsaved_discard_hint'), 'warning');
  };

  const { name, icon } = editor.item;
  const id = sourceId ?? (editor.item.owner && editor.item.repo ? editor.item.id : '');
  const title = name || id || t('pending.new_draft');

  return (
    <ModalShell size="md" panelClassName="pending-dialog" ariaLabelledBy={titleId} onClose={requestClose}>
      <ModalHeader
        titleId={titleId}
        icon={<AppIconFrame icon={icon} name={name} appId={id} size="lg" />}
        title={title}
        subtitle={id !== title && id}
        onClose={requestClose}
        closeLabel={t('install_confirm.close')}
        closeDisabled={busy}
      />
      <div ref={bodyRef} className="modal-body pending-form">
        <fieldset disabled={busy}>
          <PendingDraftForm editor={editor} locked={sourceId !== null} />
        </fieldset>
      </div>
      <div className="modal-footer">
        <div className="modal-footer-start">
          {sourceId && (
            <InlineConfirmButton
              variant="ghost"
              testId="pending-delete"
              disabled={busy}
              onConfirm={() => remove(sourceId)}
              confirmText={t('pending.confirm_delete')}
              title={t('pending.delete_hint')}
            >
              {t('pending.delete')}
            </InlineConfirmButton>
          )}
          {feedback && (
            <InlineNotice tone={feedback.tone} role={feedback.tone === 'error' ? 'alert' : 'status'} dataTestId="pending-dialog-notice">
              {feedback.text}
            </InlineNotice>
          )}
        </div>
        <div className="modal-footer-actions">
          <button
            type="button"
            className={`btn-fluent ${sourceId ? 'btn-fill' : 'btn-primary'}`}
            data-testid="pending-save"
            disabled={busy || (sourceId !== null && !editor.dirty)}
            onClick={() => void save()}
          >
            {t('pending.save')}
          </button>
          {sourceId && (
            <button
              type="button"
              className="btn-fluent btn-primary"
              data-testid="pending-collect"
              disabled={busy}
              onClick={() => void collect(sourceId)}
            >
              {t('pending.collect_local')}
            </button>
          )}
        </div>
      </div>
    </ModalShell>
  );
};
