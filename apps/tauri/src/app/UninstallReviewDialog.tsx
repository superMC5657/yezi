import { useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { InlineNotice } from '../components/InlineNotice';
import { ModalShell } from '../components/ModalShell';
import { ModalHeader } from '../components/ModalHeader';
import { tauriApi } from '../services/api';
import type { CleanupReport } from '../services/api/installer';
import { detectHostOs, formatBytes } from '../utils/appHelper';
import { reviewToken, type UninstallReview } from './hooks/useReviewQueue';

interface Props {
  review: UninstallReview;
  dismiss: (applied?: boolean) => void;
  uninstall: () => Promise<void>;
  changePurge: (purge: boolean) => Promise<void>;
  claim: (item: UninstallReview) => boolean;
  /** Stops tracking the app; its files stay where they are. */
  removeFromList?: (id: string) => Promise<void>;
}

export function UninstallReviewDialog({ review, dismiss, uninstall, changePurge, claim, removeFromList }: Props) {
  const { name, outcome, continueWith } = review;
  const titleId = useId();
  const { t } = useTranslation();
  const [selected, setSelected] = useState<number[]>([]);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const running = useRef<'preview' | 'apply' | null>(null);
  const executing = busy && running.current === 'apply';
  const [report, setReport] = useState<CleanupReport>();
  const actionFailed = outcome.kind === 'action' && !!error;
  const close = () => { if (running.current !== 'apply') dismiss(!!report); };
  const run = async (mode: 'preview' | 'apply', task: () => Promise<void>) => {
    if (running.current) return;
    running.current = mode;
    setBusy(true);
    try {
      await task();
    } catch (e) {
      if (outcome.kind === 'done') setReport({ cleaned: [], failed: [String(e)], backups: [] });
      else setError(String(e));
    } finally {
      running.current = null;
      setBusy(false);
    }
  };
  const apply = () => run('apply', async () => {
    if (outcome.kind === 'confirm') return uninstall();
    if (outcome.kind === 'needs_review' || !claim(review)) return;
    if (outcome.kind === 'action') {
      // The update command consumes the binding ticket under its installation lock.
      if (continueWith !== 'update') await tauriApi.applyAction(outcome.token);
      dismiss(true);
    } else {
      setReport(await tauriApi.cleanLeftovers(outcome.token, selected));
    }
  });
  // Runs an external next-step action (reveal folder, open system settings, etc.)
  // and surfaces both thrown errors and `false` open failures.
  const runStep = async (task: () => Promise<boolean>) => {
    setError('');
    try {
      if (!(await task())) {
        setError(t('uninstall_review.open_failed'));
      }
    } catch (e) {
      setError(String(e));
    }
  };
  const openDirectory = (token: string, id: number) =>
    runStep(() => tauriApi.openLeftoverDirectory(token, id));
  const forget = () => run('apply', async () => {
    await removeFromList?.(review.id);
    dismiss(true);
  });
  const submit = outcome.kind === 'action'
    ? t(continueWith ? `uninstall_review.continue_${continueWith}` : `uninstall_review.confirm_${outcome.action}`)
    : outcome.kind === 'confirm'
      ? t(outcome.package ? 'uninstall_review.remove' : 'installed.confirm_uninstall')
      : outcome.kind === 'done' && outcome.candidates.some(item => item.can_clean) && t('uninstall_review.clean');

  return (
    <ModalShell layer="confirm" size="sm" onClose={close} ariaLabelledBy={titleId}>
      <ModalHeader titleId={titleId} title={name} onClose={close} closeDisabled={executing}
        closeLabel={t('install_confirm.close')} />
      <div className="modal-body" style={{ overflowWrap: 'anywhere', whiteSpace: 'pre-wrap' }} aria-busy={busy}>
        {outcome.kind === 'done' && outcome.warning && (
          <InlineNotice role="alert" tone="warning">{outcome.warning}</InlineNotice>
        )}
        {review.inventoryRefreshFailed && (
          <InlineNotice role="alert" tone="warning">{outcome.kind === 'done' && !outcome.warning
            ? t('toast.uninstalled_refresh_failed', { name })
            : t('uninstall_review.inventory_refresh_failed')}</InlineNotice>
        )}
        {report ? (
          <>
            {report.failed.length > 0 && (
              <InlineNotice role="alert" tone={report.cleaned.length ? 'warning' : 'error'}>
                {t(report.cleaned.length ? 'uninstall_review.partial' : 'uninstall_review.failed')}
                {' '}{t('uninstall_review.retry')}
              </InlineNotice>
            )}
            {(['cleaned', 'failed', 'backups'] as const).map(key => report[key].length > 0 && (
              <section key={key}>
                <strong>{t(`uninstall_review.${key}`)}</strong>
                <p>{report[key].join('\n')}</p>
              </section>
            ))}
          </>
        ) : outcome.kind === 'confirm' ? (
          <>
            <p className="modal-lead">{t(outcome.package ? 'uninstall_review.deb'
              : outcome.external_single_file ? 'uninstall_review.external_file_impact' : 'uninstall_review.impact')}</p>
            <p><bdi>{outcome.app_id}</bdi> · <bdi>{outcome.version}</bdi> · <bdi>{outcome.source}</bdi></p>
            <p className="text-mono"><bdi>{outcome.target}</bdi></p>
            {outcome.uninstaller && (
              <p>
                <span>{t('uninstall_review.uninstaller_label')}</span>{' '}
                <span className="text-mono"><bdi>{outcome.uninstaller}</bdi></span>
              </p>
            )}
            {outcome.package && <>
              <p className="text-mono"><bdi>{outcome.package}</bdi></p>
              <label>
                <input type="checkbox" checked={outcome.purge} disabled={busy}
                  onChange={() => void run('preview', () => changePurge(!outcome.purge))} />
                {' '}{t('uninstall_review.purge')}
              </label>
            </>}
          </>
        ) : outcome.kind === 'action' ? (
          <>
            <p className="modal-lead">{t(continueWith
              ? `uninstall_review.before_${continueWith}`
              : `uninstall_review.impact_${outcome.action}`)}</p>
            <p className="text-mono"><bdi>{outcome.target}</bdi></p>
            <p><bdi>{outcome.detail}</bdi></p>
          </>
        ) : outcome.kind === 'needs_review' ? (
          <section>
            <InlineNotice role="alert" tone="warning">
              {t(review.blocked ? 'uninstall_review.cannot_remove' : 'uninstall_review.uninstall_needs_review')}
            </InlineNotice>
            <p>{outcome.message}</p>
            <p>{t('uninstall_review.next_steps')}</p>
            <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px' }}>
              {review.target && (
                <button type="button" className="btn-fluent btn-compact" disabled={busy}
                  onClick={() => void runStep(() => tauriApi.showFileInFolder(review.target!))}>
                  {t('uninstall_review.open_location')}
                </button>
              )}
              {detectHostOs() === 'windows' && (
                <button type="button" className="btn-fluent btn-compact" disabled={busy}
                  onClick={() => void runStep(() => tauriApi.openInstalledAppsSettings())}>
                  {t('uninstall_review.open_system_settings')}
                </button>
              )}
              {removeFromList && (
                <button type="button" className="btn-fluent btn-compact" disabled={busy} onClick={() => void forget()}>
                  {t('uninstall_review.remove_from_list')}
                </button>
              )}
            </div>
          </section>
        ) : (
          <>
            {outcome.candidates.length > 0 && <p>{t('uninstall_review.files')}</p>}
            {!outcome.candidates.length && !outcome.warning && !review.inventoryRefreshFailed && <p>{t('uninstall_review.empty')}</p>}
            {outcome.candidates.map(item => (
              <section key={item.id}>
                <strong>{t(`uninstall_review.${item.kind}`)} · {t(`uninstall_review.${item.evidence}`)}</strong>
                {item.size_bytes != null && <> · {formatBytes(item.size_bytes)}</>}
                <div>
                  {item.can_clean ? (
                    <label>
                      <input type="checkbox" disabled={busy} checked={selected.includes(item.id)}
                        onChange={() => setSelected(prev => prev.includes(item.id)
                          ? prev.filter(i => i !== item.id) : [...prev, item.id])} />
                      {' '}<bdi>{item.target}</bdi>
                    </label>
                  ) : <bdi>{item.target}</bdi>}
                </div>
                <div>{item.reason}</div>
                {item.can_open && <button type="button" disabled={busy || !outcome.token} className="btn-fluent btn-compact"
                  onClick={() => void openDirectory(outcome.token, item.id)}>
                  {t('uninstall_review.open')}
                </button>}
              </section>
            ))}
          </>
        )}
        {error && <InlineNotice role="alert" tone="error">{error}</InlineNotice>}
      </div>
      <div className="modal-footer">
        <button type="button" className="btn-fluent btn-secondary" disabled={executing} onClick={close}>
          {report || actionFailed || !submit ? t('install_confirm.close') : t('install_confirm.cancel')}
        </button>
        {!report && !actionFailed && submit && (
          <button type="button" className="btn-fluent btn-primary"
            disabled={busy || !reviewToken(outcome) || (outcome.kind === 'done' && !selected.length)} onClick={apply}>
            {submit}
          </button>
        )}
      </div>
    </ModalShell>
  );
}
