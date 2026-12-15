import { useContext, useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ReviewContext, revokeUnused } from '../app/hooks/useReviewQueue';
import { tauriApi } from '../services/api';
import type { ToolAction, ToolOptions as Options } from '../services/api/installer';
import { InlineNotice } from './InlineNotice';
import { ModalHeader } from './ModalHeader';
import { ModalShell } from './ModalShell';

interface Props {
  id: string;
  name: string;
  close: () => void;
}

export function ToolOptions({ id, name, close }: Props) {
  const { t } = useTranslation();
  const enqueue = useContext(ReviewContext);
  const titleId = useId();
  const [options, setOptions] = useState<Options>();
  const [cwd, setCwd] = useState('');
  const [error, setError] = useState('');
  const launchError = useRef(false);
  const [busy, setBusy] = useState(false);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    let active = true;
    tauriApi.toolOptions(id).then(
      result => { if (active) setOptions(result); },
      e => { if (active) setError(String(e)); },
    );
    return () => { active = false; mounted.current = false; };
  }, [id]);

  const run = async (task: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    setError('');
    launchError.current = false;
    try {
      await task();
    } catch (e) {
      if (mounted.current) setError(String(e));
    } finally {
      if (mounted.current) setBusy(false);
    }
  };
  const launch = () => run(async () => {
    launchError.current = true;
    await tauriApi.launchTerminal(id, cwd || undefined);
    if (mounted.current) close();
  });
  const preview = (action: ToolAction) => (
    <button type="button" key={action} disabled={busy || !enqueue} className="btn-fluent btn-secondary btn-compact"
      aria-haspopup="dialog" onClick={() => void run(async () => {
        const plan = await tauriApi.previewAction(id, action);
        if (!mounted.current || !enqueue) return revokeUnused(plan.token);
        close();
        enqueue({ id, name, outcome: { kind: 'action', action, ...plan } });
      })}>
      {t(`uninstall_review.${action}`)}
    </button>
  );
  const files = options?.actions.filter(a => a === 'bind_file' || a === 'revoke_removal') ?? [];
  const commands = options?.actions.filter(a => a === 'path_add' || a === 'path_remove') ?? [];
  return <ModalShell size="sm" layer="confirm" onClose={() => { if (!busy) close(); }} ariaLabelledBy={titleId}>
    <ModalHeader titleId={titleId} title={t('uninstall_review.tools')} subtitle={name}
      closeLabel={t('install_confirm.close')} closeDisabled={busy} onClose={close} />
    <div className="modal-body" aria-busy={busy || (!options && !error)}>
      {!options && !error && <span role="status">{t('uninstall_review.tools_loading')}</span>}
      {options && !options.terminal && !options.actions.length && t('uninstall_review.tools_empty')}
      {options?.terminal && <>
        <label htmlFor={titleId + '-cwd'}>{t('uninstall_review.cwd')}</label>
        <div className="settings-input-group">
          <input className="settings-input" disabled={busy} id={titleId + '-cwd'} value={cwd}
            onChange={event => {
              setCwd(event.target.value);
              if (launchError.current) setError('');
            }} />
          <button className="btn-fluent btn-compact btn-secondary" disabled={busy} type="button"
            onClick={() => void run(async () => {
              const folder = await tauriApi.selectFolder();
              if (mounted.current && folder) setCwd(folder);
            })}>{t('uninstall_review.choose')}</button>
        </div>
        <div><button type="button" className="btn-fluent btn-primary btn-compact" disabled={busy} onClick={launch}>
          {t('uninstall_review.terminal')}
        </button></div>
      </>}
      {files.length > 0 && <>
        <strong>{t('uninstall_review.permission')}</strong>
        {files.includes('bind_file') && <span>{t('uninstall_review.file_hint')}</span>}
        <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>{files.map(preview)}</div>
      </>}
      {commands.length > 0 && <>
        <strong>{t('uninstall_review.path')}</strong>
        <div>{commands.map(preview)}</div>
      </>}
      {error && <InlineNotice tone="error" role="alert">{error}</InlineNotice>}
    </div>
  </ModalShell>;
}
