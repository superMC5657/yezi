import { useContext, useEffect, useRef, useState } from 'react';
import { Copy } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { tauriApi } from '../../../services/api';
import type { UninstallHistory } from '../../../services/api/installer';
import { ReviewContext, reviewToken, revokeUnused, type UninstallReview } from '../../../app/hooks/useReviewQueue';
import { InlineNotice } from '../../../components/InlineNotice';
import { copyTextToClipboard, formatBytes } from '../../../utils/appHelper';

const PAGE = 20;
type HistoryAction = 'rescan' | 'restore' | 'delete_backup';

export function UninstallHistoryRow() {
  const { t } = useTranslation();
  const enqueue = useContext(ReviewContext);
  const [rows, setRows] = useState<UninstallHistory[]>();
  const [offset, setOffset] = useState(0);
  const [more, setMore] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [refreshError, setRefreshError] = useState('');
  const [copied, setCopied] = useState<{ id: string; path: string; ok: boolean }>();
  const copyRequest = useRef(0);
  const request = useRef(0);
  const live = useRef(true);
  useEffect(() => {
    live.current = true;
    return () => { live.current = false; };
  }, []);

  const refresh = async (start = offset) => {
    const seq = ++request.current;
    setBusy(true);
    try {
      const page = await tauriApi.uninstallHistory(start, PAGE + 1);
      if (!live.current || seq !== request.current) return;
      setOffset(start);
      setMore(page.length > PAGE);
      setRows(page.slice(0, PAGE));
      setRefreshError('');
    } catch (e) {
      if (seq === request.current) setRefreshError(String(e));
    } finally {
      if (seq === request.current) setBusy(false);
    }
  };

  const copyBackup = async (id: string, path: string) => {
    const seq = ++copyRequest.current;
    setCopied(undefined);
    const ok = await copyTextToClipboard(path);
    if (live.current && seq === copyRequest.current) setCopied({ id, path, ok });
  };

  const preview = async (row: UninstallHistory, action: HistoryAction) => {
    if (!enqueue || busy) return;
    setError('');
    setBusy(true);
    try {
      const outcome: UninstallReview['outcome'] = action === 'rescan'
        ? await tauriApi.rescanLeftovers(row.id)
        : { ...await tauriApi.previewAction(row.id, action), kind: 'action', action };
      if (!live.current) return revokeUnused(reviewToken(outcome));
      enqueue({
        id: row.id, name: row.name, outcome,
        onFinish: applied => {
          if (!applied || !live.current) return;
          // A stale page must not invite an already completed restore a second time.
          if (action !== 'rescan') {
            setRows(prev => prev?.map(item => item.id !== row.id ? item : {
              ...item, can_restore: false, can_delete: false,
              status: action === 'restore' ? 'restored' : 'deleted',
            }));
          }
          void refresh();
        },
      });
      if (action === 'rescan') await refresh();
    } catch (e) {
      if (live.current) setError(String(e));
    } finally {
      if (live.current) setBusy(false);
    }
  };

  return <div className="settings-row" style={{ display: 'block', overflowWrap: 'anywhere' }}>
    <button className="btn-fluent btn-secondary" disabled={busy} onClick={() => {
      if (rows) {
        copyRequest.current++;
        setCopied(undefined);
        setRows(undefined);
      }
      else void refresh(0);
    }}>{t('uninstall_review.history')}</button>
    {rows && <>
      <button className="btn-fluent btn-compact" disabled={busy}
        onClick={() => void refresh()}>{t('uninstall_review.refresh')}</button>
      <p>{t('uninstall_review.help')}</p>
    </>}
    {error && <p><InlineNotice tone="error" role="alert">{error}</InlineNotice></p>}
    {refreshError && <p><InlineNotice tone="warning" role="alert">
      {t('uninstall_review.refresh_failed')} {refreshError}
    </InlineNotice></p>}
    {rows && <>
      {!rows.length && <p>{t('uninstall_review.no_history')}</p>}
      {rows.map(row => {
        if (row.status === 'corrupt') return <p key={row.id}>
          <InlineNotice tone="error" role="alert">{t('uninstall_review.corrupt')} · {row.id}</InlineNotice>
        </p>;
        const actions: HistoryAction[] = [];
        if (row.installation_id) {
          if (row.can_rescan) actions.push('rescan');
          if (row.can_restore) actions.push('restore');
          if (row.can_delete) actions.push('delete_backup');
        }
        return <section key={row.id} style={{ paddingBlock: 10, userSelect: 'text' }}>
          <strong>{row.name} {row.version}</strong> · {new Date(row.created * 1000).toLocaleString()}
          <div>{row.installation_id || t('uninstall_review.readonly')}</div>
          <div>{t(`uninstall_review.${row.status}`, { defaultValue: row.status })}</div>
          <div><bdi>{row.target}</bdi></div>
          {row.backup && <div><bdi>{row.backup}</bdi>
            {row.size_bytes != null && <> · {formatBytes(row.size_bytes)}</>}
            {row.installation_id && <button type="button" className="btn-fluent btn-compact btn-ghost btn-icon-only"
              title={t('uninstall_review.copy')} aria-label={t('uninstall_review.copy')}
              onClick={() => { if (row.backup) void copyBackup(row.id, row.backup); }}>
              <Copy size={14} strokeWidth={1.5} aria-hidden="true" />
            </button>}
            {copied?.id === row.id && copied.path === row.backup && <InlineNotice
              tone={copied.ok ? 'success' : 'error'} role={copied.ok ? 'status' : 'alert'}>
              {t(copied.ok ? 'uninstall_review.copied' : 'uninstall_review.copy_failed')}
            </InlineNotice>}
          </div>}
          {actions.map(action => <button key={action} type="button" className="btn-fluent btn-compact btn-secondary"
            disabled={busy || !enqueue} onClick={() => void preview(row, action)}>
            {t(`uninstall_review.${action}`)}
          </button>)}
        </section>;
      })}
      {offset > 0 && <button className="btn-fluent btn-compact" disabled={busy}
        onClick={() => void refresh(offset - PAGE)}>{t('uninstall_review.previous')}</button>}
      {more && <button className="btn-fluent btn-compact" disabled={busy}
        onClick={() => void refresh(offset + PAGE)}>{t('uninstall_review.next')}</button>}
    </>}
  </div>;
}
