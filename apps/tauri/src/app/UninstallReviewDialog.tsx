import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ModalShell } from '../components/ModalShell';
import { ModalHeader } from '../components/ModalHeader';
import { tauriApi } from '../services/api';
import type { CleanupReport } from '../services/api/installer';
import type { UninstallReview } from './hooks/useInstallState';

interface Props {
  review: UninstallReview;
  dismiss: () => void;
  uninstall?: (id: string, token: string, purge: boolean) => Promise<void>;
}

export function UninstallReviewDialog({ review: { id, name, outcome }, dismiss, uninstall }: Props) {
  const titleId = useId();
  const { t } = useTranslation();
  const [selected, setSelected] = useState<number[]>([]);
  const [openError, setOpenError] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<CleanupReport>();
  const deb = outcome.kind === 'confirm_deb';
  const close = () => { if (!busy) dismiss(); };
  const apply = async () => {
    if (busy) return;
    if (deb) {
      if (!uninstall) return;
      dismiss();
      await uninstall(id, outcome.token, selected.includes(0));
      return;
    }
    setBusy(true);
    try {
      setReport(await tauriApi.cleanLeftovers(outcome.token, selected));
    } catch (error) {
      setReport({ cleaned: [], failed: [String(error)], backups: [] });
    } finally {
      setBusy(false);
    }
  };

  return (
    <ModalShell layer="confirm" size="sm" onClose={close} ariaLabelledBy={titleId}>
      <ModalHeader titleId={titleId} title={name} onClose={close} closeLabel={t('install_confirm.close')} />
      <div className="modal-body" style={{ overflowWrap: 'anywhere', whiteSpace: 'pre-wrap' }}>
        {report ? (
          <>
            {report.failed.length > 0 && <p>{t('uninstall_review.retry')}</p>}
            {(['cleaned', 'failed', 'backups'] as const).map(key => report[key].length > 0 && (
              <section key={key}>
                <strong>{t(`uninstall_review.${key}` as const)}</strong>
                <p>{report[key].join('\n')}</p>
              </section>
            ))}
          </>
        ) : (
          <>
            <p className="modal-lead">{deb ? t('uninstall_review.deb') : t('uninstall_review.files')}</p>
            {deb ? <p className="text-mono">{outcome.package}</p> : outcome.warning && <p>{outcome.warning}</p>}
            {!deb && !outcome.items.length && !outcome.read_only?.length && !outcome.warning && <p>{t('uninstall_review.empty')}</p>}
            {!deb && !!outcome.read_only?.length && <section>
              <strong>{t('uninstall_review.readonly')}</strong>
              {outcome.read_only.map(path => <p key={path}><bdi>{path}</bdi>
                {!/^HK(CU|LM)\\/.test(path) && <button type="button" className="btn-fluent btn-compact"
                  onClick={() => void tauriApi.openFolder(path).catch(error => setOpenError(String(error)))}>{t('uninstall_review.open')}</button>}
              </p>)}
              {openError && <p role="alert">{openError}</p>}
            </section>}
            {(deb ? [t('uninstall_review.purge')] : outcome.items).map((item, index) => (
              <label key={item} style={{ display: 'flex', gap: 10, paddingBlock: 8 }}>
                <input
                  type="checkbox" disabled={busy} checked={selected.includes(index)}
                  onChange={() => setSelected(prev => prev.includes(index)
                    ? prev.filter(i => i !== index) : [...prev, index])}
                />
                <bdi>{item}</bdi>
              </label>
            ))}
          </>
        )}
      </div>
      <div className="modal-footer">
        <button type="button" className="btn-fluent btn-secondary" disabled={busy} onClick={close}>
          {report ? t('install_confirm.close') : t('install_confirm.cancel')}
        </button>
        {!report && (deb || outcome.items.length > 0) && (
          <button type="button" className="btn-fluent btn-primary" disabled={busy || (!deb && !selected.length)} onClick={apply}>
            {deb ? t('uninstall_review.remove') : t('uninstall_review.clean')}
          </button>
        )}
      </div>
    </ModalShell>
  );
}
