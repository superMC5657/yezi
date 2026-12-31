import { useLayoutEffect, useRef, useState } from 'react';
import { ChevronDown, ChevronUp } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { pluginAction, type Snapshot } from '../../services/api/plugins';
import { mib, Runtime } from './shared';
import type { Library } from './useLibrary';

const btn = 'btn-fluent btn-secondary btn-compact';
const ghost = 'btn-fluent btn-ghost btn-compact';

/** The shared Bun runtime: one quiet line until the user needs it, or an alert with its repair when `raised`. */
export function RuntimePanel({ library, runtime, raised, diagnostics }: {
  raised: boolean; library: Library; runtime: Snapshot['runtime']; diagnostics?: () => void;
}) {
  const { t } = useTranslation();
  const [expanded, expand] = useState(raised);
  const { busy, job, refresh } = library;
  return <section className="plugin-runtime" data-raised={raised || undefined}>
    <button className="plugin-runtime-toggle" aria-expanded={expanded} onClick={() => expand(!expanded)}>
      <span>{t('plugins.environment')}</span>
      <span data-state={runtime.state}>{t(`plugins.${runtime.state}`)}</span>
      {expanded ? <ChevronUp size={14} aria-hidden /> : <ChevronDown size={14} aria-hidden />}
    </button>
    <Runtime runtime={runtime} compact={!expanded} error={job.runtimeError} />
    {expanded && !busy && runtime.state !== 'preparing' && runtime.state !== 'unsupported' &&
      <RuntimeActions key={runtime.state} runtime={runtime} diagnostics={diagnostics}
        clean={() => library.submit({ action: 'clean' })}
        repair={() => job.perform(request => pluginAction({ action: 'repair', request }), refresh, { runtime: true })} />}
  </section>;
}

// A confirmation belongs to this set of available actions. A new job or navigation unmounts it.
function RuntimeActions({ runtime, diagnostics, clean, repair }: {
  runtime: Snapshot['runtime']; diagnostics?: () => void; clean: () => void; repair: () => void;
}) {
  const { t } = useTranslation();
  const [confirm, setConfirm] = useState<'clean' | 'repair'>();
  const cleanButton = useRef<HTMLButtonElement>(null);
  const repairButton = useRef<HTMLButtonElement>(null);
  const previous = useRef(confirm);
  useLayoutEffect(() => {
    if (!confirm && previous.current) {
      (previous.current === 'clean' ? cleanButton : repairButton).current?.focus();
    }
    previous.current = confirm;
  }, [confirm]);
  if (confirm) {
    const cleaning = confirm === 'clean';
    return <>
      <span role="status">{cleaning ? t('plugins.clean_note') : t('plugins.repair_note', { size: mib(runtime.bytes) })}</span>
      <div className="plugin-actions">
        <button autoFocus className={btn} onClick={() => setConfirm(undefined)}>{t('common.cancel')}</button>
        <button className={`btn-fluent btn-compact ${cleaning ? 'btn-danger' : 'btn-primary'}`} onClick={cleaning ? clean : repair}>
          {t(cleaning ? 'plugins.confirm_clean' : 'plugins.confirm_repair')}</button>
      </div>
    </>;
  }
  const missing = runtime.state === 'missing';
  return <div className="plugin-actions">
    <button ref={repairButton} className={btn} onClick={missing ? repair : () => setConfirm('repair')}>
      {t(missing ? 'plugins.prepare' : 'plugins.repair')}</button>
    {diagnostics && <button className={ghost} onClick={diagnostics}>{t('plugins.diagnostics')}</button>}
    {runtime.disk > 0 && <button ref={cleanButton} className={btn} onClick={() => setConfirm('clean')}>{t('plugins.clean')}</button>}
  </div>;
}
