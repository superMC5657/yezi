import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { tauriApi } from '../../../services/api';
import type { UninstallHistory } from '../../../services/api/installer';
import type { UninstallReview } from '../../../app/hooks/useInstallState';
import { UninstallReviewDialog } from '../../../app/UninstallReviewDialog';

export function UninstallHistoryRow() {
  const { t } = useTranslation();
  const [rows, setRows] = useState<UninstallHistory[]>();
  const [review, setReview] = useState<UninstallReview>();
  const [confirm, setConfirm] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const run = async (task: () => Promise<unknown>) => {
    if (busy) return;
    setError('');
    setConfirm(undefined);
    setBusy(true);
    try {
      await task();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  const refresh = async () => setRows(await tauriApi.uninstallHistory());
  return <div className="settings-row" style={{ display: 'block', overflowWrap: 'anywhere' }}>
    <button className="btn-fluent btn-secondary" disabled={busy} onClick={() => {
      if (rows) { setRows(undefined); setConfirm(undefined); }
      else void run(refresh);
    }}>{t('uninstall_review.history')}</button>
    {rows && <>
      <button className="btn-fluent btn-compact" disabled={busy} onClick={() => void run(refresh)}>{t('uninstall_review.refresh')}</button>
      <p>{t('uninstall_review.help')}</p>
      {!rows.length && <p>{t('uninstall_review.no_history')}</p>}
      {rows.map(row => <div key={row.id} style={{ paddingBlock: 10 }}>
        <strong>{row.name}</strong> · {new Date(row.created * 1000).toLocaleString()}
        <div><bdi>{row.target}</bdi></div>
        {row.backup ? <>
          <div>{row.status !== 'scan' && t(('uninstall_review.' + row.status) as 'uninstall_review.restored')} · <bdi>{row.backup}</bdi></div>
          <button className="btn-fluent btn-compact" disabled={busy} onClick={() => void run(() => tauriApi.openFolder(row.backup!.replace(/[\\/][^\\/]+$/, '')))}>{t('uninstall_review.open')}</button>
          {row.status !== 'restored' && <button className="btn-fluent btn-secondary" disabled={busy} onClick={() => {
            if (confirm !== row.id) setConfirm(row.id);
            else void run(async () => { await tauriApi.restoreRegistryBackup(row.id); await refresh(); });
          }}>{t(confirm === row.id ? 'uninstall_review.confirm_restore' : 'uninstall_review.restore')}</button>}
        </> : <button className="btn-fluent btn-secondary" disabled={busy} onClick={() => void run(async () => {
          const outcome = await tauriApi.rescanLeftovers(row.id);
          setReview({ id: row.app_id, name: row.name, outcome });
        })}>{t('uninstall_review.rescan')}</button>}
      </div>)}
    </>}
    {error && <p role="alert">{error}</p>}
    {review && <UninstallReviewDialog review={review} dismiss={() => { setReview(undefined); void run(refresh); }} />}
  </div>;
}
