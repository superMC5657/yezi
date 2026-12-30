import { useContext, useEffect, useId, useLayoutEffect, useMemo, useReducer, useRef, useState } from 'react';
import { ChevronDown, ChevronUp, Puzzle, RotateCw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AppActionsContext } from '../../app/AppContext';
import { pluginAction, pluginReference, type Access, type Installed, type Offer, type Output, type Prompt, type Reference, type Snapshot, type Tone } from '../../services/api/plugins';
import { SegmentedControl } from '../SegmentedControl';
import { entryOf } from './entry';
import { PluginGlyph } from './Glyph';
import { Manager } from './Manager';
import { PluginCopy, PluginOutput } from './Result';
import { Disclosure, name, PluginError, Runtime, runtimeFailure, title, TrustNotice, useRequest, useSnapshot } from './shared';

type Source = Omit<Reference, 'digest'> & { text: string };
type Props = Source & {
  /** Whether a result is shown in place of the text. The text itself stays mounted. */
  onReplace?: (replaced: boolean) => void;
};
type Command = Installed['package']['manifest']['commands'][number];
const btn = 'btn-fluent btn-secondary btn-compact';
const ghost = 'btn-fluent btn-ghost btn-compact';

/** Plugin commands for the text below, with the confirmation and the result opened in place. */
export function PluginCommands({ appId, kind, language, releaseId, tag, text, onReplace }: Props) {
  const { t, i18n } = useTranslation();
  const { snapshot } = useSnapshot();
  const { onOpenPlugins } = useContext(AppActionsContext);
  const bar = useRef<HTMLDivElement>(null);
  const entries = Object.entries(snapshot?.plugins ?? {}).flatMap(([id, plugin]) =>
    plugin.enabled ? plugin.package.manifest.commands
      .filter(c => c.location === 'app.' + kind + '.actions')
      .map(command => ({ id, plugin, command, key: id + ':' + command.id, label: title(command, i18n.language) })) : []);
  const [session, recheck] = useReducer((value: number) => value + 1, 0);
  const source = useMemo<Source>(() => ({ appId, kind, language, releaseId, tag, text }),
    [appId, kind, language, releaseId, tag, text, session]);
  const [check, set] = useState<{ source: Source; reference?: Reference }>();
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
  if (!snapshot) return null;
  if (!available) return onOpenPlugins ? <div className="plugin-actions">
    <button type="button" className={ghost} onClick={onOpenPlugins}><Puzzle aria-hidden />{t('plugins.inline_empty')}</button>
  </div> : null;
  const reference = check?.source === source ? check.reference : undefined;
  const open = target && target.reference === reference && snapshot.plugins[target.id]?.enabled &&
    snapshot.plugins[target.id].generation === target.generation ? target : undefined;
  const current = open && entries.find(e => e.key === open.id + ':' + open.command);
  const glyph = (id: string) => {
    const { offer, plugin } = entryOf(snapshot, id);
    return { icon: offer?.icon, tone: plugin?.tone ?? offer?.tone };
  };

  function close() {
    const inside = document.activeElement;
    if (open && (inside === document.body || bar.current?.nextElementSibling?.contains(inside))) {
      const key = open.id + ':' + open.command;
      [...bar.current?.querySelectorAll<HTMLElement>('[data-command]') ?? []].find(el => el.dataset.command === key)?.focus();
    }
    select(undefined);
  }

  return <>
    <div className="plugin-actions" ref={bar}>
      {entries.map(({ id, command, plugin, key, label }) => {
        const owner = name(plugin.package, i18n.language);
        const state = plugin.paused ? ' · ' + t('plugins.fault') : '';
        const shared = entries.some(other => other.key !== key && other.label === label);
        const active = current?.key === key;
        return <button key={key} type="button" data-command={key} className={btn} disabled={!reference || !!plugin.paused}
          aria-label={owner + ' · ' + label + state} title={owner} aria-expanded={active}
          onClick={() => {
            if (active) close();
            else if (reference) select({ id, command: command.id, generation: plugin.generation, reference, configure: !!plugin.needs_configuration?.length });
          }}>
          <PluginGlyph size="xs" {...glyph(id)} />{shared && owner + ' · '}{label}{state}</button>;
      })}
      {check?.source === source && !reference && <>
        <span>{t('plugins.unverified')}</span>
        <button className={btn} onClick={recheck}>{t('plugins.retry')}</button>
      </>}
    </div>
    {open && current && (open.configure ? <Manager initialId={open.id} close={close} />
      : <Run key={open.generation + ':' + open.command} id={open.id} reference={open.reference} command={current.command} plugin={current.plugin}
        glyph={glyph(open.id)} runtime={snapshot.runtime} close={close} onReplace={onReplace} />)}
  </>;
}

function Run({ id, command, plugin, glyph, reference, runtime, close, onReplace }: {
  id: string; command: Command; plugin: Installed; glyph: { icon?: Offer['icon']; tone?: Tone }; reference: Reference;
  runtime: Snapshot['runtime']; close: () => void; onReplace?: Props['onReplace'];
}) {
  const { t, i18n } = useTranslation();
  const root = useRef<HTMLDivElement>(null);
  const heading = useId();
  const details = useId();
  const [asking, ask] = useState(true);
  const [prompt, set] = useState<Prompt>();
  const [access, allow] = useState<Access>('once');
  const [expanded, expand] = useState(false);
  const [output, show] = useState<Output>();
  const [original, toggle] = useState(false);
  const [editing, edit] = useState(false);
  const { perform, cancel, owner, busy, error } = useRequest();
  const label = title(command, i18n.language);
  const maker = name(plugin.package, i18n.language);
  function prepare() {
    set(undefined);
    allow('once');
    expand(false);
    ask(true);
    perform(request => pluginAction<Prompt>({
      action: 'authorize', id, command: command.id, reference, locale: i18n.language, request,
    }), set, { retain: true });
  }
  useEffect(() => { prepare(); }, []);

  const replaced = output?.type === 'markdown' && !original;
  useLayoutEffect(() => {
    onReplace?.(replaced);
    return () => onReplace?.(false);
  }, [replaced, onReplace]);

  const phase = !asking ? 'done' : plugin.paused || error ? 'error' : busy ? (prompt ? 'running' : 'preparing') : 'confirm';
  // The control just used may be gone after a step, which would drop focus to the page.
  const started = useRef(false);
  useEffect(() => {
    if (!started.current || document.activeElement === document.body) root.current?.focus({ preventScroll: true });
    started.current = true;
  }, [phase]);

  if (editing) return <Manager initialId={error === 'provider_required' ? undefined : id} close={close} />;

  // Leaves an earlier result in place when only the new run is dropped.
  const dismiss = () => {
    if (!asking || !output) return close();
    cancel();
    ask(false);
  };
  const run = (permit: string) => perform(() => pluginAction<Output>({ action: 'run', permit, access }), result => {
    show(result);
    toggle(false);
    ask(false);
  }, { request: owner.current });
  const status = phase === 'done' ? t('plugins.result_done', { name: label })
    : phase === 'running' ? t('plugins.running', { name: label }) + ' ' + t('plugins.cancel_note')
    : phase === 'preparing' ? t('plugins.busy') : '';
  const ready = phase === 'confirm' && prompt;
  const provider = ready && ready.chat_provider;
  const development = ready && [ready.plugin, provider].some(item => item && item.package.source === 'development');
  const question = ready && (provider
    ? t(`plugins.send_${reference.kind}`, { name: name(provider.package, i18n.language) })
    : t(`plugins.allow_${reference.kind}`, { name: maker }));

  return <div className="plugin-inline" ref={root} role="group" tabIndex={-1} aria-label={maker + ' · ' + label}
    onKeyDown={e => {
      if (e.key !== 'Escape' || e.nativeEvent.isComposing) return;
      e.stopPropagation();
      dismiss();
    }}>
    <span className="sr-only" role="status">{ready ? question : status}</span>
    {asking && <div className="plugin-strip" data-phase={phase}>
      <div className="plugin-strip-line">
        <PluginGlyph {...glyph} />
        <div className="plugin-strip-text">
          {ready ? <>
            <strong id={heading}>{question}</strong>
            <span>{[ready.delivery.hosts.join(', ') || t('plugins.dest_none'), ready.delivery.model,
              ready.delivery.forwarding && t('plugins.forward'), ready.delivery.paid && t('plugins.paid')].filter(Boolean).join(' · ')}</span>
          </> : phase === 'error' ? <>
            <strong>{label}</strong>
            {plugin.paused ? <PluginError error="paused" /> : error !== runtimeFailure(runtime) && <PluginError error={error} />}
          </> : <span aria-hidden>{status}</span>}
        </div>
        <div className="plugin-strip-actions">
          {ready && <button type="button" className={ghost} aria-expanded={expanded} aria-controls={details} onClick={() => expand(!expanded)}>
            {t('plugins.details')}{expanded ? <ChevronUp aria-hidden /> : <ChevronDown aria-hidden />}</button>}
          {ready && !ready.granted && !development && <span className="plugin-select">
            <select aria-label={t('plugins.access')} value={access} onChange={e => allow(e.target.value as Access)}>
              <option value="once">{t('plugins.once')}</option><option value="session">{t('plugins.session')}</option>
              <option value="always">{t('plugins.always')}</option>
            </select>
            <ChevronDown size={14} strokeWidth={1.5} aria-hidden />
          </span>}
          <button type="button" className={btn} onClick={dismiss}>{t('common.cancel')}</button>
          {plugin.paused ? <button type="button" className={btn} disabled={busy}
            onClick={() => perform(() => pluginAction({ action: 'enable', id, enabled: true }), close)}>{t('plugins.resume')}</button>
            : phase === 'error' && <>
              {(error === 'configuration_required' || error === 'provider_required') &&
                <button type="button" className={btn} onClick={() => edit(true)}>
                  {t(error === 'provider_required' ? 'plugins.connect' : 'plugins.configure')}</button>}
              <button type="button" className={btn} onClick={prepare}>{t('plugins.retry')}</button>
            </>}
          {ready && <button type="button" className="btn-fluent btn-primary btn-compact" aria-describedby={heading}
            disabled={runtime.state === 'unsupported'} onClick={() => run(ready.permit)}>
            {t(ready.granted ? 'plugins.granted' : 'plugins.run')}</button>}
        </div>
      </div>
      {ready && !expanded && access !== 'once' && <span className="plugin-note">{t('plugins.scope')}</span>}
      {runtime.state !== 'ready' && <Runtime runtime={runtime} />}
      {ready && expanded && <div className="plugin-strip-details" id={details}>
        <span className="plugin-note">{[ready.account, ready.repo, label, t(`plugins.${reference.kind}`), reference.language, reference.tag]
          .filter(Boolean).join('  ·  ')}</span>
        <Disclosure pkg={ready.plugin.package} settings={ready.plugin.settings} />
        {provider && <Disclosure pkg={provider.package} settings={provider.settings} />}
        <TrustNotice />
        <span className="plugin-note">{t(development ? 'plugins.authorized_once' : 'plugins.scope')}</span>
      </div>}
    </div>}
    {output && <div className="plugin-output" data-type={output.type}>
      <div className="plugin-output-header">
        <PluginGlyph size="xs" {...glyph} />
        <strong>{maker}</strong><span className="status-tag">{t('plugins.generated')}</span>
        {output.type === 'markdown' && <SegmentedControl size="compact" value={original ? 'original' : 'result'}
          onChange={value => toggle(value === 'original')} ariaLabel={t('plugins.view_label')}
          options={[{ value: 'result', label: t('plugins.view_result') }, { value: 'original', label: t('plugins.example_source') }]} />}
        <div className="plugin-strip-actions">
          <PluginCopy output={output} />
          {!asking && <button type="button" className={ghost} onClick={prepare}><RotateCw aria-hidden />{t('plugins.rerun')}</button>}
          <button type="button" className={ghost} onClick={close}>{t('common.collapse')}</button>
        </div>
      </div>
      {(output.type !== 'markdown' || !original) && <PluginOutput output={output} />}
    </div>}
  </div>;
}
