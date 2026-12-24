/** 填写 Issue 链接：提交后把链接贴回来，条目转入「提交」。 */
import React, { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { InlineNotice } from '../../components/InlineNotice';
import { ModalHeader } from '../../components/ModalHeader';
import { ModalShell } from '../../components/ModalShell';
import { useFeedbackState } from '../../components/useFeedbackState';
import type { CustomAppsStore } from '../../app/hooks/useCustomApps';
import type { ShowToast } from '../../types';
import { CODE_INPUT, PendingTextField } from './PendingField';
import { errorMessage, reportCommitted } from './reportCommitted';
import type { CustomDraftEntry } from './draftModel';

interface PendingIssueDialogProps {
  entry: CustomDraftEntry;
  customApps: Pick<CustomAppsStore, 'handleMarkCustomSubmitted'>;
  onNotify?: ShowToast;
  onClose: () => void;
}

export const PendingIssueDialog: React.FC<PendingIssueDialogProps> = ({ entry, customApps, onNotify, onClose }) => {
  const { t } = useTranslation();
  const titleId = useId();
  const formId = useId();
  const [url, setUrl] = useState(entry.pr_url ?? '');
  const [busy, setBusy] = useState(false);
  const { feedback, show, clear } = useFeedbackState();

  const submit = async () => {
    const link = url.trim();
    if (busy || !link) return;
    if (!link.startsWith('https://')) {
      show(t('pending.errors.pr_url_scheme'), 'warning');
      return;
    }
    setBusy(true);
    clear();
    try {
      const { refreshFailure } = await customApps.handleMarkCustomSubmitted(entry.id, link);
      onClose();
      reportCommitted(t, onNotify, 'pending.marked_submitted', entry.id, refreshFailure);
    } catch (error) {
      show(t('pending.mark_submitted_failed', { id: entry.id, error: errorMessage(error) }), 'error');
    } finally {
      setBusy(false);
    }
  };

  const requestClose = () => { if (!busy) onClose(); };

  return (
    <ModalShell size="sm" panelClassName="pending-dialog" ariaLabelledBy={titleId} onClose={requestClose}>
      <ModalHeader
        titleId={titleId}
        title={t('pending.issue_link')}
        subtitle={entry.item.name || entry.id}
        onClose={requestClose}
        closeLabel={t('install_confirm.close')}
        closeDisabled={busy}
      />
      <form
        id={formId}
        className="modal-body pending-form"
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <div className="pending-field">
          <PendingTextField
            {...CODE_INPUT}
            autoFocus
            inputMode="url"
            label={t('pending.issue_link')}
            placeholder={t('pending.issue_link_placeholder')}
            value={url}
            readOnly={busy}
            onChange={(value) => {
              setUrl(value);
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
        <button type="submit" form={formId} className="btn-fluent btn-primary" disabled={busy || !url.trim()}>
          {t('pending.mark_submitted')}
        </button>
      </div>
    </ModalShell>
  );
};
