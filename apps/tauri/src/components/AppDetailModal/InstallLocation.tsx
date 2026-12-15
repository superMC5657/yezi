import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { tauriApi } from '../../services/api';
import { InlineNotice } from '../InlineNotice';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';

interface Props {
  asset: string;
  portable: boolean;
  close: () => void;
  install: (dir?: string, fileName?: string) => void;
}

export function InstallLocation({ asset, portable, close, install }: Props) {
  const titleId = useId();
  const { t } = useTranslation();
  const [mode, setMode] = useState<'managed' | 'dedicated' | 'shared'>(portable ? 'managed' : 'shared');
  const [dir, setDir] = useState('');
  const [fileName, setFileName] = useState('');
  const [target, setTarget] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const reset = () => {
    setTarget('');
    setError('');
  };
  const request = async (preview: boolean) => {
    if (busy) return;
    reset();
    setBusy(true);
    try {
      if (preview) setTarget(await tauriApi.previewSingleFile(dir, fileName));
      else {
        const folder = await tauriApi.selectFolder();
        if (folder) setDir(folder);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  const canInstall = mode === 'managed' || (mode === 'dedicated' ? !!dir : !!target);
  return <ModalShell size="sm" layer="confirm" onClose={close} ariaLabelledBy={titleId}>
    <ModalHeader titleId={titleId} title={t('uninstall_review.options')} subtitle={asset}
      closeLabel={t('install_confirm.close')} onClose={close} />
    <div className="modal-body" style={{ overflowWrap: 'anywhere' }}>
      {portable && (['managed', 'dedicated', 'shared'] as const).map(option => (
        <label key={option}>
          <input type="radio" name={titleId} disabled={busy} checked={mode === option}
            onChange={() => { reset(); setMode(option); }} /> {t(`uninstall_review.${option}`)}
        </label>
      ))}
      {mode !== 'managed' && <div>
        <button className="btn-fluent btn-secondary btn-compact" disabled={busy} type="button"
          onClick={() => void request(false)}>{t('uninstall_review.choose')}</button>
        {' '}<bdi>{dir}</bdi>
      </div>}
      {mode === 'shared' && <>
        <p>{t('uninstall_review.shared_hint')}</p>
        <label>{t('uninstall_review.filename')}
          <input className="settings-input" value={fileName} disabled={busy}
            onChange={e => { reset(); setFileName(e.target.value); }} />
        </label>
        <div>
          <button className="btn-fluent btn-secondary btn-compact" disabled={busy || !dir || !fileName}
            type="button" onClick={() => void request(true)}>{t('uninstall_review.preview')}</button>
        </div>
        {target && <bdi className="text-mono" role="status">{target}</bdi>}
      </>}
      {error && <InlineNotice role="alert" tone="error">{error}</InlineNotice>}
    </div>
    <div className="modal-footer">
      <button type="button" className="btn-fluent btn-secondary" onClick={close}>{t('install_confirm.cancel')}</button>
      <button type="button" className="btn-fluent btn-primary" disabled={busy || !canInstall}
        onClick={() => install(mode === 'managed' ? undefined : dir, mode === 'shared' ? fileName : undefined)}>
        {t('uninstall_review.confirm_install')}
      </button>
    </div>
  </ModalShell>;
}
