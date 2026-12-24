/** 新建草稿的第一步：填写 GitHub 仓库地址，由核心取得资料并存为草稿。 */
import React, { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { InlineNotice } from '../../components/InlineNotice';
import { ModalHeader } from '../../components/ModalHeader';
import { ModalShell } from '../../components/ModalShell';
import { useFeedbackState } from '../../components/useFeedbackState';
import type { CustomAppsStore } from '../../app/hooks/useCustomApps';
import { parseGithubRepo } from '../../services/normalizeId';
import type { NoticeTone, ShowToast } from '../../types';
import { CODE_INPUT, PendingTextField } from './PendingField';
import { errorMessage, reportCommitted } from './reportCommitted';
import type { CustomDraftEntry } from './draftModel';

interface PendingRepoDialogProps {
  customApps: Pick<CustomAppsStore, 'handleDraftFromRepo'>;
  onNotify?: ShowToast;
  /** 草稿已建好，接着打开编辑弹窗。 */
  onCreated: (entry: CustomDraftEntry, refreshFailure: { error: unknown } | null) => void;
  /** 改为手动填写，带上已经能识别的仓库。 */
  onManual: (coord: { owner: string; repo: string } | null) => void;
  onClose: () => void;
}

export const PendingRepoDialog: React.FC<PendingRepoDialogProps> = ({
  customApps,
  onNotify,
  onCreated,
  onManual,
  onClose,
}) => {
  const { t } = useTranslation();
  const titleId = useId();
  const formId = useId();
  const [repo, setRepo] = useState('');
  const [busy, setBusy] = useState(false);
  const { feedback, show, clear } = useFeedbackState();
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  const fetchDraft = async () => {
    if (busy || !repo.trim()) return;
    setBusy(true);
    clear();
    // 取资料期间可以关闭弹窗，关闭后结果改用轻提示告知。
    const report = (text: string, tone: NoticeTone) =>
      mounted.current ? show(text, tone) : onNotify?.(text, tone);
    try {
      const result = await customApps.handleDraftFromRepo(repo);
      if (result.status === 'created') {
        if (mounted.current) onCreated(result.entry, result.refreshFailure);
        else reportCommitted(t, onNotify, 'custom.moved_in', result.entry.id, result.refreshFailure);
      } else if (result.status === 'invalid_repo') {
        report(t('pending.from_repo.invalid'), 'warning');
      } else {
        report(t(`pending.from_repo.${result.status}`, { id: result.id }), 'warning');
      }
    } catch (error) {
      report(t('pending.from_repo.failed', { error: errorMessage(error) }), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <ModalShell size="sm" panelClassName="pending-dialog" ariaLabelledBy={titleId} onClose={onClose}>
      <ModalHeader
        titleId={titleId}
        title={t('pending.new_draft')}
        onClose={onClose}
        closeLabel={t('install_confirm.close')}
      />
      <form
        id={formId}
        className="modal-body pending-form"
        onSubmit={(event) => {
          event.preventDefault();
          void fetchDraft();
        }}
      >
        <div className="pending-field">
          <PendingTextField
            {...CODE_INPUT}
            autoFocus
            inputMode="url"
            label={t('pending.fields.coords')}
            placeholder={t('pending.from_repo.placeholder')}
            value={repo}
            readOnly={busy}
            onChange={(value) => {
              setRepo(value);
              clear();
            }}
          />
          {feedback && (
            <InlineNotice tone={feedback.tone} role={feedback.tone === 'error' ? 'alert' : 'status'} dataTestId="pending-dialog-notice">
              {feedback.text}
            </InlineNotice>
          )}
        </div>
      </form>
      <div className="modal-footer">
        <div className="modal-footer-start">
          <button
            type="button"
            className="btn-fluent btn-ghost"
            disabled={busy}
            onClick={() => onManual(parseGithubRepo(repo))}
          >
            {t('pending.from_repo.manual')}
          </button>
        </div>
        <button type="submit" form={formId} className="btn-fluent btn-primary" disabled={busy || !repo.trim()}>
          {t(busy ? 'pending.from_repo.fetching' : 'pending.from_repo.next')}
        </button>
      </div>
    </ModalShell>
  );
};
