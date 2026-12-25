import { useCallback, useContext, useEffect, useReducer, useRef, useState, type CSSProperties } from 'react';
import { RefreshCw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { tauriApi } from '../../../services/api';
import type { UninstallHistory } from '../../../services/api/installer';
import { ReviewContext, reviewToken, revokeUnused, type UninstallReview } from '../../../app/hooks/useReviewQueue';
import { CopyIcon } from '../../../components/CopyIcon';
import { InlineNotice } from '../../../components/InlineNotice';
import { SettingsDisclosure, SettingsIconButton, SettingsRow } from '../../../components/SettingsRow';
import { useCopy } from '../../../components/useCopy';
import { useFeedbackState } from '../../../components/useFeedbackState';
import { formatBytes } from '../../../utils/appHelper';

const PAGE = 20;
type RowAction = 'rescan' | 'restore' | 'delete_backup';

const cardStyle: CSSProperties = {
  display: 'flex', flexDirection: 'column', gap: 2, padding: '8px 12px', userSelect: 'text',
  borderRadius: 'var(--radius-sm)', background: 'var(--bg-fill-control)', overflowWrap: 'anywhere',
};
// Cleanup reports use `failed` for entries they left in place; a history row means the run itself.
const statusKey = (status: UninstallHistory['status']) => status === 'failed' ? 'action_failed' : status;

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
  const { copiedKey, copy, reset: resetCopy } = useCopy();
  const [copyFailedId, setCopyFailedId] = useState<string>();
  const request = useRef(0);
  const [revision, changed] = useReducer((n: number) => n + 1, 0);
  const readRevision = useRef(0);
  const live = useRef(true);
  useEffect(() => {
    live.current = true;
    window.addEventListener('yezi:installation-history-changed', changed);
    return () => {
      live.current = false;
      window.removeEventListener('yezi:installation-history-changed', changed);
    };
  }, []);

  const refresh = useCallback(async (start = offset) => {
    const seq = ++request.current;
    readRevision.current = revision;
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
      if (live.current && seq === request.current) setRefreshError(String(e));
    } finally {
      if (live.current && seq === request.current) setBusy(false);
    }
  }, [offset, revision]);

  const open = rows !== undefined;
  useEffect(() => {
    // Coalesce changes during a page read or backup operation, then reload the visible page.
    if (open && !busy && revision !== readRevision.current) void refresh();
  }, [open, busy, revision, refresh]);

  const copyBackup = async (id: string, path: string) => {
    setCopyFailedId(undefined);
    if (!(await copy(id, path))) setCopyFailedId(id);
  };

  const preview = async (row: UninstallHistory, action: RowAction) => {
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

  return <SettingsRow
    title={t('uninstall_review.history')}
    hint={t('uninstall_review.help')}
    status={(error || backupNotice || refreshError) && <>
      {error && <InlineNotice tone="error" role="alert">{error}</InlineNotice>}
      {backupNotice && <InlineNotice tone={backupNotice.tone} role="status">{backupNotice.text}</InlineNotice>}
      {refreshError && <InlineNotice tone="warning" role="alert">
        {t('uninstall_review.refresh_failed')} {refreshError}
      </InlineNotice>}
    </>}
    details={rows && <>
      {!rows.length && <span className="settings-row-note">{t('uninstall_review.no_history')}</span>}
      {rows.map(row => {
        if (row.status === 'corrupt') return <InlineNotice key={row.id} tone="error" role="alert">
          {t('uninstall_review.corrupt')} · {row.id}
        </InlineNotice>;
        const actions: RowAction[] = [];
        if (row.installation_id) {
          if (row.can_rescan) actions.push('rescan');
          if (row.can_restore) actions.push('restore');
          if (row.can_delete) actions.push('delete_backup');
        }
        return <section key={row.id} style={cardStyle}>
          <div style={{ display: 'flex', alignItems: 'baseline', justifyContent: 'space-between', gap: '8px', flexWrap: 'wrap' }}>
            <span style={{ fontWeight: 510, color: 'var(--text-primary)' }}>
              {row.name} {row.previous_version && <>{row.previous_version} → </>}{row.version}
            </span>
            <span style={metaStyle}>
              {row.action && <><span>{t(`uninstall_review.action_${row.action}`)}</span>{' · '}</>}
              <span>{t(`uninstall_review.${statusKey(row.status)}`, { defaultValue: row.status })}</span>
              {' · '}{new Date(row.created * 1000).toLocaleString()}
            </span>
          </div>
          {row.action !== 'install' && row.action !== 'update'
            && <div style={metaStyle}>{row.installation_id || t('uninstall_review.readonly')}</div>}
          {row.target && <div className="text-mono" style={metaStyle}><bdi>{row.target}</bdi></div>}
          {row.backup && <div className="text-mono" style={metaStyle}><bdi>{row.backup}</bdi>
            {row.size_bytes != null && <> · {formatBytes(row.size_bytes)}</>}
            {row.installation_id && <button type="button" className="btn-fluent btn-compact btn-ghost btn-icon-only"
              title={t('uninstall_review.copy')}
              aria-label={t(copiedKey === row.id ? 'common.copied' : 'uninstall_review.copy')}
              onClick={() => { if (row.backup) void copyBackup(row.id, row.backup); }}>
              <CopyIcon copied={copiedKey === row.id} size={14} />
            </button>}
            {copyFailedId === row.id && <InlineNotice tone="error" role="alert">
              {t('uninstall_review.copy_failed')}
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
      {(offset > 0 || more || hasKeptBackups) && <div className="settings-row-actions">
        {hasKeptBackups && <button type="button" className="btn-fluent btn-fill btn-compact" disabled={busy}
          onClick={() => void clearBackups()}>{t('uninstall_review.clear_backups')}</button>}
        {offset > 0 && <button type="button" className="btn-fluent btn-fill btn-compact" disabled={busy}
          onClick={() => void refresh(offset - PAGE)}>{t('uninstall_review.previous')}</button>}
        {more && <button type="button" className="btn-fluent btn-fill btn-compact" disabled={busy}
          onClick={() => void refresh(offset + PAGE)}>{t('uninstall_review.next')}</button>}
      </div>}
    </>}
  >
    {open && <SettingsIconButton label={t('uninstall_review.refresh')} disabled={busy} onClick={() => void refresh()}>
      <RefreshCw strokeWidth={1.5} />
    </SettingsIconButton>}
    <SettingsDisclosure open={open} disabled={busy} onToggle={() => {
      if (open) {
        resetCopy();
        setCopyFailedId(undefined);
        setRows(undefined);
      } else void refresh(0);
    }} />
  </SettingsRow>;
}
