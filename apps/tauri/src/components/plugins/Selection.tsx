import { fieldKey } from '../../lib/pluginFields';
import { useEffect, useState } from 'react';
import { ChevronRight, Columns2, ListTree, Puzzle, ShieldCheck } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  pluginAction, type CatalogDetail, type CatalogEntry, type CatalogOutput,
  type Installed, type Named, type Prompt, type Snapshot,
} from '../../services/api/plugins';
import { LocalCatalogDetail } from '../AppDetailModal/CatalogDetail';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';
import { Manager } from './Manager';
import { CatalogPicker, type Scope } from './CatalogPicker';
import { PluginCopy, PluginResult } from './Result';
import { Disclosure, name, PluginError, Runtime, runtimeFailure, title, TrustNotice, useRequest, useSnapshot } from './shared';
import './selection.css';

type Entry = { id: string; installed: Installed; command: Named; scope: Scope; table: boolean };
function entries(snapshot?: Snapshot): Entry[] {
  return Object.entries(snapshot?.plugins ?? {}).flatMap(([id, installed]) =>
    installed.enabled ? installed.package.manifest.commands.flatMap(command =>
      command.location === 'app.detail.actions' && command.input?.kind === 'catalog.selection'
        ? [{ id, command, installed, scope: command.input, table: command.result === 'table' }] : []) : []);
}

export function CatalogCommands({ current }: { current: string }) {
  return <CommandMenu key={current} current={current} />;
}

function CommandMenu({ current }: { current: string }) {
  const { t, i18n } = useTranslation();
  const { snapshot } = useSnapshot();
  const [menu, show] = useState(false);
  const [available, setAvailable] = useState<boolean>();
  const [chosen, choose] = useState<Entry>();
  const list = entries(snapshot);
  const close = () => { choose(undefined); show(false); setAvailable(undefined); };
  useEffect(() => {
    if (!menu) return;
    let active = true;
    void pluginAction({ action: 'catalog_context', current }).then(
      () => { if (active) setAvailable(true); },
      () => { if (active) setAvailable(false); },
    );
    return () => { active = false; };
  }, [menu, current]);
  useEffect(() => {
    window.addEventListener('yezi:oauth-changed', close);
    return () => window.removeEventListener('yezi:oauth-changed', close);
  }, []);
  const active = chosen && list.find(row => row.id === chosen.id && row.command.id === chosen.command.id &&
    row.installed.generation === chosen.installed.generation);
  useEffect(() => { if (!active) choose(undefined); }, [!!active]);
  if (!snapshot || !list.length) return null;
  return <>
    <button type="button" className="modal-header-btn" aria-label={t('plugins.title')} title={t('plugins.title')}
      onClick={() => show(true)}><Puzzle size={15} strokeWidth={1.6} aria-hidden /></button>
    {menu && <ModalShell layer="top" size="md" onClose={close} ariaLabel={t('plugins.title')}>
      <ModalHeader title={t('plugins.title')} subtitle={current} onClose={close} closeLabel={t('plugins.close')} />
      <div className="modal-body plugin-body">
        {available === false && <span role="alert">{t('plugins.catalog_failed')}</span>}
        {list.map(entry => {
          const { command, installed } = entry;
          const label = title(command, i18n.language);
          const pkg = installed.package;
          const pluginName = name(pkg, i18n.language);
          const byline = pluginName === label ? pkg.manifest.publisher : pluginName;
          const Icon = entry.table ? Columns2 : ListTree;
          return <button key={entry.id + ':' + command.id} type="button" className="catalog-row catalog-command"
            disabled={!available || !!installed.paused} aria-label={label} onClick={() => choose(entry)}>
            <span className="plugin-glyph"><Icon size={20} strokeWidth={1.6} aria-hidden /></span>
            <span className="catalog-row-label"><strong>{label}</strong>
              <small>{byline && <>{byline} · </>}{t(`plugins.${installed.package.source}`)}
                {installed.paused && ' · ' + t('plugins.fault')}
                {!!installed.needs_configuration?.length && ' · ' + t('plugins.needs_setup')}</small></span>
            <ChevronRight size={16} aria-hidden />
          </button>;
        })}
      </div>
    </ModalShell>}
    {menu && active && (active.installed.needs_configuration?.length
      ? <Manager initialId={active.id} close={() => choose(undefined)} />
      : <Selection key={active.installed.generation + ':' + active.command.id} current={current} entry={active}
          runtime={snapshot.runtime} close={() => choose(undefined)} />)}
  </>;
}

function Review({ prompt, scope }: { prompt: Prompt; scope: Scope }) {
  const { t } = useTranslation();
  const keys = scope.fields.map(fieldKey);
  return <>
    <div className="plugin-table"><table aria-label={t('plugins.selection')}>
      <thead><tr><th scope="col">{t('plugins.application')}</th>
        {keys.map(k => <th scope="col" key={k}>{t(`plugins.${k}`)}</th>)}</tr></thead>
      <tbody>{prompt.selection?.map(row => <tr key={row.reference}>
        <th scope="row">{row.name}</th>
        {keys.map(k => {
          const value = row.values[k];
          return <td key={k}>{Array.isArray(value) ? value.join(', ') : value ?? t('plugins.no_data')}</td>;
        })}
      </tr>)}</tbody>
    </table></div>
    <p className="plugin-note">{t('plugins.catalog_scope')}</p>
    <Disclosure pkg={prompt.plugin.package} command={prompt.command} settings={prompt.plugin.settings} />
    <TrustNotice />
  </>;
}

function Selection({ entry, current, runtime, close }: {
  entry: Entry; current: string; runtime: Snapshot['runtime']; close: () => void;
}) {
  const { t, i18n } = useTranslation();
  const [selected, change] = useState<CatalogEntry[]>([]);
  const [search, navigate] = useState({ query: '', page: 0 });
  const [prompt, grant] = useState<Prompt>();
  const [output, display] = useState<CatalogOutput>();
  const [detail, open] = useState<CatalogDetail>();
  const [expired, expire] = useState(false);
  const { perform, cancel, busy, owner, error } = useRequest();
  const { scope, command, id } = entry;
  const label = title(command, i18n.language);
  const preview = () => perform(request => pluginAction<Prompt>({
    action: 'select', id, command: command.id, current, items: [current, ...selected.map(item => item.id)],
    request, locale: i18n.language,
  }), grant, { retain: true });
  const run = () => prompt && perform(() => pluginAction<CatalogOutput>({ action: 'run', permit: prompt.permit, access: 'once' }),
    display, { request: owner.current, retain: true });
  const inspect = (reference?: string) => output && perform(request => pluginAction<CatalogDetail | null>({
    action: 'inspect', receipt: output.receipt, request, ...(reference && { reference }),
  }), result => open(result ?? undefined), { request: owner.current, retain: true });
  const edit = () => { cancel(); expire(false); grant(undefined); display(undefined); open(undefined); };
  useEffect(() => {
    if (!output) return;
    const timer = window.setTimeout(() => { cancel(); expire(true); open(undefined); }, output.valid_ms);
    return () => window.clearTimeout(timer);
  }, [cancel, output]);
  const failed = expired || !!error;
  const picking = !prompt && !failed;
  const heading = picking ? label : t(output ? 'plugins.result' : 'plugins.catalog_consent');
  const Icon = picking || output ? (entry.table ? Columns2 : ListTree) : ShieldCheck;
  const unavailable = ['missing_evidence', 'stale', 'denied', 'identity', 'expired'].includes(error);
  return <ModalShell layer="top" size="md" fillHeight onClose={close}
    onEscape={picking || output ? close : edit} ariaLabel={heading}>
    <ModalHeader title={heading} subtitle={picking ? t('plugins.catalog_local') : label}
      icon={<span className="plugin-glyph plugin-hero"><Icon size={22} strokeWidth={1.6} aria-hidden /></span>}
      onClose={close} closeLabel={t('plugins.close')} />
    {picking ? <CatalogPicker current={current} scope={scope} selected={selected} change={change} search={search}
      navigate={navigate} busy={busy} preview={preview} close={close} /> : <>
      <div className="modal-body plugin-body catalog-review">
        {!output && runtime.state !== 'ready' && <Runtime runtime={runtime} />}
        {failed ? (expired || unavailable ? <span role="alert">{t('plugins.catalog_expired')}</span>
          : error !== runtimeFailure(runtime) && <PluginError error={error} />)
          : output ? <>
            <PluginResult output={output} pkg={entry.installed.package} open={inspect} />
            {output.type === 'text' && <div className="plugin-actions">{prompt?.selection?.map(row =>
              <button className="btn-fluent btn-secondary btn-compact" key={row.reference}
                aria-label={t('plugins.catalog_details') + ' · ' + row.name}
                onClick={() => inspect(row.reference)}>{row.name}<ChevronRight size={14} aria-hidden /></button>)}</div>}
          </> : busy ? <span role="status">{t('plugins.busy')}</span> : prompt && <Review prompt={prompt} scope={scope} />}
      </div>
      <div className="modal-footer plugin-confirm-footer">
        {output && !failed && <div className="modal-footer-start"><PluginCopy output={output} /></div>}
        <div className="modal-footer-actions">
          <button className="btn-fluent btn-secondary" onClick={edit}>{t('plugins.catalog_edit')}</button>
          {output || failed ? <button className="btn-fluent btn-primary" onClick={close}>{t('plugins.back')}</button>
            : busy ? <button className="btn-fluent btn-secondary" onClick={close}>{t('common.cancel')}</button>
            : <button className="btn-fluent btn-primary" disabled={runtime.state === 'unsupported'} onClick={run}>{t('plugins.run')}</button>}
        </div>
      </div>
      {detail && !failed && <LocalCatalogDetail item={detail} back={() => inspect()} />}
    </>}
  </ModalShell>;
}
