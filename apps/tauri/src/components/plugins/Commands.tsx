import { useEffect, useMemo, useReducer, useState } from 'react';
import { ChevronDown, Shield } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { pluginAction, pluginReference, type Access, type Output, type Prompt, type Reference } from '../../services/api/plugins';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';
import { Manager } from './Manager';
import { PluginResult } from './Result';
import { Disclosure, name, PluginError, Runtime, runtimeFailure, title, TrustNotice, useRequest, useSnapshot } from './shared';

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
  const [target, select] = useState<{ id: string; command: string; generation: string; reference: Reference; configure: boolean }>();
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
        onClick={() => reference && select({ id, command: command.id, generation: plugin.generation, reference, configure: !!plugin.needs_configuration?.length })}>
        {name(plugin.package, i18n.language)} · {title(command, i18n.language)}
        {plugin.paused && ' · ' + t('plugins.fault')}</button>)}
    {check?.source === source && !reference && <>
      <span>{t('plugins.unverified')}</span>
      <button className={btn} onClick={recheck}>{t('plugins.retry')}</button>
    </>}
    {target && target.reference === reference && snapshot.plugins[target.id]?.enabled &&
      snapshot.plugins[target.id]?.generation === target.generation &&
      (target.configure ? <Manager initialId={target.id} close={() => select(undefined)} />
        : <Run key={target.generation + ':' + target.command} {...target} paused={snapshot.plugins[target.id].paused}
        runtime={snapshot.runtime} close={() => select(undefined)} />)}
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
  const [editing, edit] = useState(false);
  const { perform, owner, busy, error } = useRequest();
  const prepare = () => perform(request => pluginAction<Prompt>({
    action: 'authorize', id, command, reference, locale: i18n.language, request,
  }), set, { retain: true });
  useEffect(() => { prepare(); }, []);
  if (editing) return <Manager initialId={error === 'provider_required' ? undefined : id} close={close} />;
  const heading = output ? t('plugins.result') : t('plugins.access');
  const ready = !output && !error && !busy && !paused && prompt;
  const selected = ready && ready.plugin.package.manifest.commands.find(c => c.id === command);
  const context = ready && [ready.account, ready.repo, selected ? title(selected, i18n.language) : command, t(`plugins.${reference.kind}`), reference.language, reference.tag]
    .filter(Boolean).join('  ·  ');
  return <ModalShell layer="top" size="md" onClose={close} ariaLabel={heading}>
    <ModalHeader title={heading} onClose={close} closeLabel={t('plugins.close')}
      icon={ready && <span className="plugin-glyph plugin-hero"><Shield size={22} strokeWidth={1.5} aria-hidden /></span>}
      subtitle={context} />
    <div className="modal-body plugin-body">
      {output && prompt ? <PluginResult output={output} pkg={prompt.plugin.package} /> : <>
        {runtime.state !== 'ready' && <Runtime runtime={runtime} />}
        {paused ? <><PluginError error="paused" />
          <button className={btn} disabled={busy}
            onClick={() => perform(() => pluginAction({ action: 'enable', id, enabled: true }), close)}>
            {t('plugins.resume')}
          </button>
        </> : error ? <>{error !== runtimeFailure(runtime) && <PluginError error={error} />}
          {(error === 'configuration_required' || error === 'provider_required') && <button className={btn} onClick={() => edit(true)}>{t('plugins.configure')}</button>}
          <button className={btn} onClick={() => { set(undefined); allow('once'); prepare(); }}>{t('plugins.retry')}</button>
        </> : busy ? <span role="status">{t('plugins.busy')} · {t('plugins.cancel_note')}</span>
          : prompt && <>
            <Disclosure pkg={prompt.plugin.package} settings={prompt.plugin.settings} />
            {prompt.chat_provider && <Disclosure pkg={prompt.chat_provider.package} settings={prompt.chat_provider.settings} />}
            <TrustNotice />
            <span className="plugin-note">{t(prompt.plugin.package.source === 'development' || prompt.chat_provider?.package.source === 'development' ? 'plugins.once' : 'plugins.scope')}</span>
          </>}
      </>}
    </div>
    <div className="modal-footer plugin-confirm-footer">
      {ready && !ready.granted && ready.plugin.package.source !== 'development' && ready.chat_provider?.package.source !== 'development' &&
        <span className="modal-footer-start plugin-select">
          <select aria-label={t('plugins.access')} value={access} onChange={e => allow(e.target.value as Access)}>
            <option value="once">{t('plugins.once')}</option><option value="session">{t('plugins.session')}</option>
            <option value="always">{t('plugins.always')}</option>
          </select>
          <ChevronDown size={14} strokeWidth={1.5} aria-hidden />
        </span>}
      <div className="modal-footer-actions">
        <button className="btn-fluent btn-secondary" onClick={close}>{output ? t('plugins.back') : t('common.cancel')}</button>
        {ready && <button className="btn-fluent btn-primary" disabled={runtime.state === 'unsupported'}
          onClick={() => perform(() => pluginAction<Output>({ action: 'run', permit: ready.permit, access }), show, { request: owner.current })}>
          {ready.granted ? t('plugins.granted') : t('plugins.run')}</button>}
      </div>
    </div>
  </ModalShell>;
}
