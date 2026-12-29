import { useLayoutEffect, useRef, useState } from 'react';
import { ArrowLeft, ChevronDown, ChevronUp, CodeXml, Cpu, FolderOpen, Plus, Puzzle, Settings2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { choosePlugin, pluginAction, type Action, type Choice, type Package, type Preview, type Setup, type Snapshot } from '../../services/api/plugins';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';
import { CountLabel } from '../CountBadge';
import { SegmentedControl } from '../SegmentedControl';
import { Discovery, PluginGlyph } from './Discovery';
import { Editor } from './Editor';
import { SettingsIconButton, SettingsRow } from '../SettingsRow';
import { ToggleSwitch } from '../ToggleSwitch';
import { Disclosure, mib, name, title, Paused, PluginError, Runtime, runtimeFailure, TrustNotice, useRequest, useSnapshot } from './shared';

const btn = 'btn-fluent btn-secondary btn-compact';
const ghost = 'btn-fluent btn-ghost btn-compact';
const primary = 'btn-fluent btn-primary btn-compact';

export function PluginsRow() {
  const { t } = useTranslation();
  const [open, set] = useState(false);
  return <SettingsRow title={t('plugins.title')}>
    <button className={btn} onClick={() => set(true)}>{t('plugins.manage')}</button>
    {open && <Manager close={() => set(false)} />}
  </SettingsRow>;
}

type Page = { samples: true } | { preview: Preview } | { id: string } | { tools: true } | undefined;

export function Manager({ close, initialId }: { close: () => void; initialId?: string }) {
  const { t, i18n } = useTranslation();
  const { snapshot, refresh, failed } = useSnapshot();
  const job = useRequest();
  const [page, set] = useState<Page>(initialId ? { id: initialId } : undefined);
  const [showInstalled, setShowInstalled] = useState(false);
  const [pendingSetup, setPendingSetup] = useState<Setup>();
  useLayoutEffect(() => {
    if (!pendingSetup || !snapshot || snapshot.revision < pendingSetup.revision) return;
    const p = snapshot.plugins[pendingSetup.id];
    if (p?.generation === pendingSetup.generation && p.enabled && p.needs_configuration?.length) set({ id: pendingSetup.id });
    setPendingSetup(undefined);
  }, [pendingSetup, snapshot]);
  const [expanded, expand] = useState(false);
  const [enable, setEnable] = useState(false);
  const [options, setOptions] = useState<{ generation: string; items: Record<string, Choice[]> }>();
  const preview = page && 'preview' in page ? page.preview : null;
  const id = page && 'id' in page ? page.id : '';
  const selected = snapshot?.plugins[id];
  function back() {
    job.cancel();
    setPendingSetup(undefined);
    if (initialId) { close(); return; }
    setOptions(undefined);
    setEnable(false);
    set(undefined);
  }
  function submit(action: Action) {
    job.perform(() => pluginAction<Setup | null>(action), result => {
      back();
      if (!initialId && (action.action === 'install' || (action.action === 'enable' && action.enabled))) {
        setShowInstalled(true);
        if (result) setPendingSetup(result);
      }
      void refresh();
    }, { cancellable: false, runtime: action.action === 'clean' });
  }
  function pick(development: boolean, example?: string) {
    if (!development && !example && snapshot?.sample_files?.length) {
      set({ samples: true });
      return;
    }
    job.perform(() => choosePlugin(development, example), p => { if (p) set({ preview: p }); }, { cancellable: false });
  }
  function loadOptions(key: string) {
    if (!selected) return;
    const generation = selected.generation;
    job.perform(request => pluginAction<Choice[]>({ action: 'options', id, key, request, locale: i18n.language }),
      values => setOptions(old => ({ generation,
        items: { ...(old?.generation === generation ? old.items : {}), [key]: [...new Set(values)] },
      })));
  }
  const runtime = snapshot?.runtime;
  const committing = job.busy && !job.canCancel;
  const onClose = committing ? () => {} : page ? back : close;
  const tools = page && 'tools' in page;
  const heading = t(tools ? (snapshot?.development ? 'plugins.tools' : 'plugins.diagnostics') : preview ? 'plugins.install_title' : id ? 'plugins.editor_title' : 'plugins.manager');
  const entries = Object.entries(snapshot?.plugins ?? {});
  const empty = entries.length === 0;
  const offers = snapshot?.discovery ?? [];
  function offerFor(key: string, pkg: Package) {
    return offers.find(o => o.package.manifest.id === key && o.package.source === pkg.source);
  }
  const browsing = !showInstalled && offers.length > 0;
  function bundled(name: string) {
    job.perform(() => pluginAction<Preview>({ action: 'bundled', name }), p => set({ preview: p }), { cancellable: false });
  }
  function edit(id: string) {
    back();
    set({ id });
  }
  const install = <button disabled={job.busy} className={!offers.length && empty ? 'btn-fluent btn-primary' : btn} onClick={() => pick(false)}>
    <Plus aria-hidden />{t('plugins.preview')}</button>;
  const feedback = <>
      {snapshot?.bundle_error && !page && <span role="alert">{t('plugins.bundle_error')}</span>}
      {snapshot?.storage_error && <span role="alert">{t('plugins.storage_error')}</span>}
      {failed && <button className={btn} onClick={refresh}>{t('plugins.retry')}</button>}
      {selected && runtime && runtime.state !== 'ready' && <Runtime runtime={runtime} />}
      {job.error && !(selected && runtime && job.error === runtimeFailure(runtime)) && <PluginError error={job.error} />}
      {(job.busy || (!snapshot && !failed)) && <div className="plugin-actions">
        <span role="status">{t('plugins.busy')}</span>
        {job.canCancel && <button className={btn} onClick={job.cancel}>{t('common.cancel')}</button>}
      </div>}
  </>;
  const pkg = selected?.package;
  const display = pkg && name(pkg, i18n.language);
  return <ModalShell layer="top" size="md" fillHeight={!page || !!preview?.current} onClose={onClose} ariaLabel={heading}>
    <ModalHeader title={display ? <span className="plugin-heading-name" title={display}>{display}</span> : heading}
      icon={pkg && <PluginGlyph hero icon={offerFor(id, pkg)?.icon} />}
      subtitle={pkg && [pkg.manifest.publisher, 'v' + pkg.manifest.version, t(`plugins.${pkg.source}`)].filter(Boolean).join('  ·  ')}
      closeLabel={t('plugins.close')} onClose={close} closeDisabled={committing}
      actions={page ? <button className={ghost} disabled={committing} onClick={back}><ArrowLeft aria-hidden />{t('plugins.back')}</button>
        : snapshot?.development && <button className={ghost} disabled={job.busy} onClick={() => set({ tools: true })}>
          <CodeXml aria-hidden />{t('plugins.tools')}</button>} />
    {selected && !selected.purge_pending
      ? <Editor key={selected.generation} {...{ id, selected, submit, loadOptions, back }} feedback={feedback} busy={job.busy}
          options={options?.generation === selected.generation ? options.items : {}}
          canRun={selected.enabled && !selected.paused && runtime?.state !== 'unsupported'} />
      : <div className="modal-body plugin-body plugin-manager" aria-busy={job.busy}>
      {feedback}
      {page && 'samples' in page && <><strong>{t('plugins.preview')} · Demo</strong>
        {snapshot?.sample_files?.map(example => <button type="button" className={btn} disabled={job.busy}
          key={example.id} onClick={() => pick(false, example.id)}>
          {title(example, i18n.language)} · {example.id}.zip</button>)}</>}
      {snapshot && !page && <>
        {!!offers.length && <div className="plugin-shelf-heading">
          <SegmentedControl size="compact" ariaLabel={t('plugins.title')} value={showInstalled ? 'installed' : 'discover'}
            onChange={v => { setPendingSetup(undefined); setShowInstalled(v === 'installed'); }} options={[
              { value: 'discover', label: t('plugins.discover') },
              { value: 'installed', label: <CountLabel label={t('plugins.installed')} count={entries.length} active={showInstalled} /> },
            ]} />
          {install}
        </div>}
        {browsing ? <Discovery offers={offers} busy={job.busy} preview={bundled} manage={edit} /> : <>
        {empty ? <div className="plugin-empty">
          <span className="plugin-glyph"><Puzzle size={28} strokeWidth={1.5} aria-hidden /></span>
          <h4>{t('plugins.empty')}</h4>
          <span>{t('plugins.empty_hint')}</span>
          {offers.length ? <button className="btn-fluent btn-primary" onClick={() => setShowInstalled(false)}>{t('plugins.discover')}</button> : install}
        </div> : !offers.length && <div className="plugin-list-heading"><strong>{t('plugins.installed')}</strong>{install}</div>}
        {!empty && <div>{entries.map(([key, p]) => {
          const label = name(p.package, i18n.language);
          const offer = offerFor(key, p.package);
          return <div className="plugin-row" key={key}>
            <PluginGlyph icon={offer?.icon} />
            <div className="plugin-identity"><div title={label}>{label}</div>
              <small>{p.package.manifest.version} · {t(`plugins.${p.package.source}`)}</small>
              {p.enabled && !!p.needs_configuration?.length && <span className="plugin-paused">{t('plugins.needs_setup')}</span>}
              {p.paused && <Paused reason={p.paused} />}
            </div>
            {offer?.action === 'update' && <button className={btn} disabled={job.busy}
              onClick={() => bundled(key)}>{t('plugins.update')} · v{offer.package.manifest.version}</button>}
            {p.purge_pending
              ? <button className={btn} disabled={job.busy} onClick={() => submit({ action: 'remove', id: key, purge: true })}>
                  {t('plugins.retry_purge')}</button>
              : <>
                {p.paused
                  ? <button className={btn} disabled={job.busy} onClick={() => submit({ action: 'enable', id: key, enabled: true })}>
                      {t('plugins.resume')}</button>
                  : <ToggleSwitch label={label} checked={p.enabled} disabled={job.busy}
                      onChange={enabled => submit({ action: 'enable', id: key, enabled })} />}
                <SettingsIconButton disabled={job.busy} label={t('plugins.settings') + ' · ' + label}
                  onClick={() => edit(key)}><Settings2 aria-hidden /></SettingsIconButton>
              </>}
          </div>;
        })}</div>}
        </>}
      </>}
      {snapshot && tools && <>
        {snapshot.development && <>
          <span className="plugin-note">{t('plugins.develop_hint')}</span>
          <div className="plugin-actions"><button disabled={job.busy} className={btn} onClick={() => pick(true)}>
            <FolderOpen aria-hidden />{t('plugins.develop')}</button></div>
          <strong>{t('plugins.diagnostics')}</strong>
        </>}
        {!snapshot.diagnostics.length && <span className="plugin-note">{t('plugins.no_diagnostics')}</span>}
        {snapshot.diagnostics.map((d, i) => <div className="plugin-note" key={i}>
          {d.id} · {d.version} · {d.phase} · {d.elapsed_ms} ms{d.error && ' · ' + d.error}</div>)}
      </>}
      {preview && <>
        {preview.current && <><strong>{t('plugins.current')}</strong>
          <Disclosure pkg={preview.current.package} settings={preview.current.settings} /></>}
        {preview.current && <strong>{t('plugins.selected')}</strong>}
        <Disclosure pkg={preview.package} settings={preview.settings} />
        <TrustNotice />
      </>}
      {selected?.purge_pending && !job.busy && <button className={btn}
        onClick={() => submit({ action: 'remove', id, purge: true })}>{t('plugins.retry_purge')}</button>}
    </div>}
    {preview && <div className="modal-footer plugin-confirm-footer">
      {!preview.current && <label className="modal-footer-start">
        <input type="checkbox" checked={enable} disabled={job.busy}
          onChange={e => setEnable(e.target.checked)} />{t('plugins.enable_install')}</label>}
      <div className="modal-footer-actions">
        {!job.busy && <button className="btn-fluent btn-secondary" onClick={back}>{t('common.cancel')}</button>}
        <button className="btn-fluent btn-primary" disabled={job.busy}
          onClick={() => submit({ action: 'install', token: preview.token, enable })}>
          {preview.current ? t('plugins.trust_update') : t('plugins.trust')}</button>
      </div>
    </div>}
    {!page && snapshot && runtime && <RuntimeFooter runtime={runtime} error={job.runtimeError} expanded={expanded} expand={expand} busy={job.busy}
      diagnostics={!snapshot.development && snapshot.diagnostics.length ? () => set({ tools: true }) : undefined}
      clean={() => submit({ action: 'clean' })}
      repair={() => job.perform(request => pluginAction({ action: 'repair', request }), refresh, { runtime: true })} />}
  </ModalShell>;
}

type RuntimeActionsProps = {
  runtime: Snapshot['runtime']; diagnostics?: () => void; clean: () => void; repair: () => void;
};

function RuntimeFooter({ expanded, expand, busy, error, ...actions }: RuntimeActionsProps & {
  expanded: boolean; expand: (value: boolean) => void; busy: boolean; error: string;
}) {
  const { t } = useTranslation();
  const { runtime } = actions;
  return <div className="modal-footer plugin-runtime">
    <button className="plugin-runtime-toggle" aria-expanded={expanded} onClick={() => expand(!expanded)}>
      <Cpu size={16} strokeWidth={1.5} aria-hidden />
      <span>{t('plugins.environment')}</span>
      <small data-state={runtime.state}><i className="status-dot" aria-hidden />{t(`plugins.${runtime.state}`)}</small>
      {expanded ? <ChevronUp size={14} aria-hidden /> : <ChevronDown size={14} aria-hidden />}
    </button>
    <Runtime runtime={runtime} compact={!expanded} error={error} />
    {expanded && !busy && runtime.state !== 'preparing' && runtime.state !== 'unsupported' &&
      <RuntimeActions key={runtime.state} {...actions} />}
  </div>;
}

// A confirmation belongs to this set of available actions. A new job or navigation unmounts it.
function RuntimeActions({ runtime, diagnostics, clean, repair }: RuntimeActionsProps) {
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
        <button className={cleaning ? 'btn-fluent btn-danger btn-compact' : primary} onClick={cleaning ? clean : repair}>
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
