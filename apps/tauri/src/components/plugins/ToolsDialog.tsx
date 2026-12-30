import { FolderOpen } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { Snapshot } from '../../services/api/plugins';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';

/** Diagnostics for everyone. Debug builds can also load a plugin from its output folder. */
export function ToolsDialog({ snapshot, busy, load, close }: {
  snapshot: Snapshot; busy: boolean; load: () => void; close: () => void;
}) {
  const { t } = useTranslation();
  const heading = t(snapshot.development ? 'plugins.tools' : 'plugins.diagnostics');
  return <ModalShell layer="top" size="md" onClose={close} ariaLabel={heading}>
    <ModalHeader title={heading} closeLabel={t('plugins.close')} onClose={close} />
    <div className="modal-body plugin-body">
      {snapshot.development && <>
        <span className="plugin-note">{t('plugins.develop_hint')}</span>
        <div className="plugin-actions"><button disabled={busy} className="btn-fluent btn-secondary btn-compact" onClick={load}>
          <FolderOpen aria-hidden />{t('plugins.develop')}</button></div>
        <strong>{t('plugins.diagnostics')}</strong>
      </>}
      {!snapshot.diagnostics.length && <span className="plugin-note">{t('plugins.no_diagnostics')}</span>}
      {snapshot.diagnostics.map((d, i) => <div className="plugin-note" key={i}>
        {d.id} · {d.version} · {d.phase} · {d.elapsed_ms} ms{d.error && ' · ' + d.error}</div>)}
    </div>
  </ModalShell>;
}
