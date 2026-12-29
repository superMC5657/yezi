import { useEffect, useMemo, useReducer, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { pluginAction, pluginReference, type Access, type Output, type Prompt, type Reference } from '../../services/api/plugins';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';
import { CopyIcon } from '../CopyIcon';
import { useCopy } from '../useCopy';
import { Disclosure, name, PluginError, Runtime, runtimeFailure, title, useRequest, useSnapshot } from './shared';

type Props = Omit<Reference, 'digest'> & { text: string };
const btn = 'btn-fluent btn-secondary btn-compact';

export function PluginCommands({ appId, kind, language, releaseId, tag, text }: Props) {
  const { t, i18n } = useTranslation();
  const { snapshot } = useSnapshot();
  const entries = Object.entries(snapshot?.plugins ?? {}).flatMap(([id, plugin]) =>
    plugin.enabled ? plugin.package.manifest.commands
      .filter(c => c.location === 'app.' + kind + '.actions')
      .map(command => ({ id, plugin, command })) : []);
  const [session, recheck] = useReducer((value: number) => value + 1, 0);
  const source = useMemo(() => ({ appId, kind, language, releaseId, tag, text }),
    [appId, kind, language, releaseId, tag, text, session]);
  const [check, set] = useState<{ source: Props; reference?: Reference }>();
  const [target, select] = useState<{ id: string; command: string; generation: string; reference: Reference }>();
  const available = entries.length > 0;
  useEffect(() => {
    window.addEventListener('yezi:oauth-changed', recheck);
    return () => window.removeEventListener('yezi:oauth-changed', recheck);
  }, []);
  useEffect(() => {
    select(undefined);
    set(undefined);
    if (!available) return;
    let active = true;
    const { text: body, ...identity } = source;
    void pluginReference(identity, body).then(reference => {
      if (active) set({ source, reference });
    }, () => { if (active) set({ source }); });
    return () => { active = false; };
  }, [source, available]);
  if (!available || !snapshot) return null;
  const reference = check?.source === source ? check.reference : undefined;
  return <div className="plugin-actions">
    {entries.map(({ id, command, plugin }) =>
      <button key={id + ':' + command.id} type="button" className={btn} disabled={!reference || !!plugin.paused}
        onClick={() => reference && select({ id, command: command.id, generation: plugin.generation, reference })}>
        {name(plugin.package, i18n.language)} · {title(command, i18n.language)}
        {plugin.paused && ' · ' + t('plugins.fault')}</button>)}
    {check?.source === source && !reference && <>
      <span>{t('plugins.unverified')}</span>
      <button className={btn} onClick={recheck}>{t('plugins.retry')}</button>
    </>}
    {target && target.reference === reference && snapshot.plugins[target.id]?.enabled &&
      snapshot.plugins[target.id]?.generation === target.generation &&
      <Run key={target.generation + ':' + target.command} {...target} paused={snapshot.plugins[target.id].paused}
        runtime={snapshot.runtime} close={() => select(undefined)} />}
  </div>;
}

function Run({ id, command, reference, runtime, paused, close }: {
  id: string; command: string; reference: Reference; runtime: import('../../services/api/plugins').Snapshot['runtime'];
  paused?: string; close: () => void;
}) {
  const { t, i18n } = useTranslation();
  const [prompt, set] = useState<Prompt>();
  const [access, allow] = useState<Access>('once');
  const [output, show] = useState<Output>();
  const { copiedKey, copy, failedKey } = useCopy();
  const { perform, owner, busy, error } = useRequest();
  const prepare = () => perform(request => pluginAction<Prompt>({
    action: 'authorize', id, command, reference, locale: i18n.language, request,
  }), set, { retain: true });
  useEffect(() => { prepare(); }, []);
  const heading = output ? t('plugins.result') : t('plugins.access');
  return <ModalShell layer="top" size="md" fillHeight onClose={close} ariaLabel={heading}>
    <ModalHeader title={heading} onClose={close} closeLabel={t('plugins.close')} />
    <div className="modal-body plugin-body">
      {output ? <>
        <div className="plugin-result">{output.content}</div>
        <button className={btn} aria-label={copiedKey ? t('plugins.copied') : undefined}
          onClick={() => void copy('result', output.content)}>
          <CopyIcon copied={!!copiedKey} />{t('plugins.copy')}</button>
        {failedKey && <span role="alert">{t('common.copy_failed')}</span>}
      </> : <>
        {runtime.state !== 'ready' && <Runtime runtime={runtime} />}
        {paused ? <><PluginError error="paused" />
          <button className={btn} disabled={busy}
            onClick={() => perform(() => pluginAction({ action: 'enable', id, enabled: true }), close)}>
            {t('plugins.resume')}
          </button>
        </> : error ? <>{error !== runtimeFailure(runtime) && <PluginError error={error} />}
          <button className={btn} onClick={() => { set(undefined); allow('once'); prepare(); }}>{t('plugins.retry')}</button>
        </> : busy ? <span role="status">{t('plugins.busy')} · {t('plugins.cancel_note')}</span>
          : prompt && <>
            <strong>{prompt.account} · {prompt.repo} · {t(`plugins.${reference.kind}`)} {reference.language} · {command}</strong>
            <Disclosure pkg={prompt.plugin.package} settings={prompt.plugin.settings} />
            <span>{t('plugins.scope')}</span>
            {!prompt.granted && prompt.plugin.package.source !== 'development' &&
              <select aria-label={t('plugins.access')} value={access} onChange={e => allow(e.target.value as Access)}>
                <option value="once">{t('plugins.once')}</option><option value="session">{t('plugins.session')}</option>
                <option value="always">{t('plugins.always')}</option>
              </select>}
            <button className="btn-fluent btn-fill" disabled={runtime.state === 'unsupported'}
              onClick={() => perform(() => pluginAction<Output>({ action: 'run', permit: prompt.permit, access }), show, { request: owner.current })}>
              {prompt.granted ? t('plugins.granted') : t('plugins.run')}</button>
          </>}
      </>}
      <button className={btn} onClick={close}>{output ? t('plugins.back') : t('common.cancel')}</button>
    </div>
  </ModalShell>;
}
