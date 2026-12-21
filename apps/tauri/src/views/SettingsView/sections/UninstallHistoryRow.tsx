import { useContext, useEffect, useRef, useState, type CSSProperties } from 'react';
import { ChevronDown, ChevronUp, Copy, RefreshCw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { tauriApi } from '../../../services/api';
import type { UninstallHistory } from '../../../services/api/installer';
import { ReviewContext, reviewToken, revokeUnused, type UninstallReview } from '../../../app/hooks/useReviewQueue';
import { InlineNotice } from '../../../components/InlineNotice';
import { useFeedbackState } from '../../../components/useFeedbackState';
import { copyTextToClipboard, formatBytes } from '../../../utils/appHelper';

const PAGE = 20;
type HistoryAction = 'rescan' | 'restore' | 'delete_backup';

const cardStyle: CSSProperties = {
  display: 'flex', flexDirection: 'column', gap: 2, padding: '6px 8px', userSelect: 'text',
  borderRadius: 'var(--radius-sm)', border: '1px solid var(--border-subtle)', background: 'var(--bg-acrylic)',
};
const metaStyle: CSSProperties = { fontSize: 'var(--font-sm)', color: 'var(--text-tertiary)' };

export function UninstallHistoryRow() {
  const { t } = useTranslation();
  const enqueue = useContext(ReviewContext);
  const [rows, setRows] = useState<UninstallHistory[]>();
  const [offset, setOffset] = useState(0);
  const [more, setMore] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [refreshError, setRefreshError] = useState('');
  const [hasKeptBackups, setHasKeptBackups] = useState(false);
  const { feedback: backupNotice, showSuccess: showBackupSuccess, showWarning: showBackupWarning, clear: clearBackupNotice } = useFeedbackState({ successDurationMs: 4000 });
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
      const [page, kept] = await Promise.all([
        tauriApi.uninstallHistory(start, PAGE + 1),
        tauriApi.hasKeptBackups ? tauriApi.hasKeptBackups().catch(() => false) : Promise.resolve(false),
      ]);
      if (!live.current || seq !== request.current) return;
      setOffset(start);
      setMore(page.length > PAGE);
      setRows(page.slice(0, PAGE));
      setHasKeptBackups(kept);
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

  // Deletes retained `quarantine/` stores and parked `.yezi-` upgrade backups.
  const clearBackups = async () => {
    if (busy) return;
    setError('');
    clearBackupNotice();
    setBusy(true);
    try {
      const report = await tauriApi.clearKeptBackups();
      if (!live.current) return;
      const args = { removed: report.removed, failed: report.failed };
      if (report.failed) {
        showBackupWarning(t('uninstall_review.clear_backups_partial', args));
      } else {
        showBackupSuccess(t('uninstall_review.clear_backups_done', args));
      }
      setBusy(false);
      await refresh();
    } catch (e) {
      if (live.current) setError(String(e));
    } finally {
      if (live.current) setBusy(false);
    }
  };

  const open = rows !== undefined;

  return <div className="settings-row"
    style={{ flexDirection: 'column', alignItems: 'stretch', gap: '8px', overflowWrap: 'anywhere' }}>
    <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
      <div className="settings-row-info">
        <span style={{ fontWeight: 510 }}>{t('uninstall_review.history')}</span>
      </div>
      <div style={{ display: 'flex', gap: '8px', alignItems: 'center' }}>
        {open && (hasKeptBackups || rows.some(row => row.backup)) && <button type="button" className="btn-fluent btn-fill btn-compact"
          disabled={busy} onClick={() => void clearBackups()}>
          <span>{t('uninstall_review.clear_backups')}</span>
        </button>}
        {open && <button type="button" className="btn-fluent btn-fill btn-compact" disabled={busy}
          onClick={() => void refresh()}>
          <RefreshCw size={13} strokeWidth={1.5} />
          <span>{t('uninstall_review.refresh')}</span>
        </button>}
        <button type="button" className="btn-fluent btn-fill btn-compact" disabled={busy} aria-expanded={open}
          onClick={() => {
            if (open) {
              copyRequest.current++;
              setCopied(undefined);
              setRows(undefined);
            } else void refresh(0);
          }}>
          {open ? <ChevronUp size={13} strokeWidth={1.5} /> : <ChevronDown size={13} strokeWidth={1.5} />}
          <span>{open ? t('common.collapse') : t('common.expand')}</span>
        </button>
      </div>
    </div>
    {open && <span className="settings-row-desc">{t('uninstall_review.help')}</span>}
    {error && <InlineNotice tone="error" role="alert">{error}</InlineNotice>}
    {backupNotice && <InlineNotice tone={backupNotice.tone} role="status">{backupNotice.text}</InlineNotice>}
    {refreshError && <InlineNotice tone="warning" role="alert">
      {t('uninstall_review.refresh_failed')} {refreshError}
    </InlineNotice>}
    {rows && <div style={{ display: 'flex', flexDirection: 'column', gap: '6px' }}>
      {!rows.length && <div style={metaStyle}>{t('uninstall_review.no_history')}</div>}
      {rows.map(row => {
        if (row.status === 'corrupt') return <InlineNotice key={row.id} tone="error" role="alert">
          {t('uninstall_review.corrupt')} · {row.id}
        </InlineNotice>;
        const actions: HistoryAction[] = [];
        if (row.installation_id) {
          if (row.can_rescan) actions.push('rescan');
          if (row.can_restore) actions.push('restore');
          if (row.can_delete) actions.push('delete_backup');
        }
        return <section key={row.id} style={cardStyle}>
          <div style={{ display: 'flex', alignItems: 'baseline', justifyContent: 'space-between', gap: '8px', flexWrap: 'wrap' }}>
            <span style={{ fontWeight: 510, color: 'var(--text-primary)' }}>{row.name} {row.version}</span>
            <span style={metaStyle}>
              <span>{t(`uninstall_review.${row.status}`, { defaultValue: row.status })}</span>
              {' · '}{new Date(row.created * 1000).toLocaleString()}
            </span>
          </div>
          <div style={metaStyle}>{row.installation_id || t('uninstall_review.readonly')}</div>
          <div className="text-mono" style={metaStyle}><bdi>{row.target}</bdi></div>
          {row.backup && <div className="text-mono" style={metaStyle}><bdi>{row.backup}</bdi>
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
          {actions.length > 0 && <div style={{ display: 'flex', gap: '6px', marginTop: 4, flexWrap: 'wrap' }}>
            {actions.map(action => <button key={action} type="button" className="btn-fluent btn-compact btn-secondary"
              disabled={busy || !enqueue} onClick={() => void preview(row, action)}>
              {t(`uninstall_review.${action}`)}
            </button>)}
          </div>}
        </section>;
      })}
      {(offset > 0 || more) && <div style={{ display: 'flex', gap: '8px', justifyContent: 'flex-end' }}>
        {offset > 0 && <button type="button" className="btn-fluent btn-fill btn-compact" disabled={busy}
          onClick={() => void refresh(offset - PAGE)}>{t('uninstall_review.previous')}</button>}
        {more && <button type="button" className="btn-fluent btn-fill btn-compact" disabled={busy}
          onClick={() => void refresh(offset + PAGE)}>{t('uninstall_review.next')}</button>}
      </div>}
    </div>}
  </div>;
}
