import { useLayoutEffect, useRef, useState } from 'react';
import { ArrowLeft, ChevronDown, ChevronUp, CodeXml, Cpu, FolderOpen } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { choosePlugin, pluginAction, type Action, type Choice, type Offer, type Preview, type Setup, type Snapshot } from '../../services/api/plugins';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';
import { PluginLibrary, type Shelf } from './PluginLibrary';
import { PluginGlyph } from './Discovery';
import { Transfers, MarketReason } from './Market';
import { InstallReview } from './UpgradeReview';
import { Editor } from './Editor';
import { SettingsRow } from '../SettingsRow';
import { mib, name, title, PluginError, Runtime, runtimeFailure, useRequest, useSnapshot } from './shared';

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

type Page = { samples: true } | { preview: Preview; request?: string } | { id: string } | { tools: true } | undefined;

export function Manager({ close, initialId }: { close: () => void; initialId?: string }) {
  const { t, i18n } = useTranslation();
  const { snapshot, refresh, failed } = useSnapshot();
  const job = useRequest();
  const [page, set] = useState<Page>(initialId ? { id: initialId } : undefined);
  const [shelf, setShelf] = useState<Shelf>('discover');
  const [query, setQuery] = useState('');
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
  const withdrawn = page && 'preview' in page && page.request && !job.busy && !snapshot?.market.reviews.includes(page.request);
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
        setShelf('installed');
        setQuery('');
        if (result) setPendingSetup(result);
      }
      void refresh();
    }, { cancellable: false, runtime: action.action === 'clean', market: preview?.package.source === 'market' });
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
  const heading = t(tools ? (snapshot?.development ? 'plugins.tools' : 'plugins.diagnostics') : preview?.current ? 'plugins.review_update' : preview ? 'plugins.install_title' : id ? 'plugins.editor_title' : 'plugins.manager');
  function review(offer: Offer) {
    const { source, digest, manifest: { id } } = offer.package;
    if (source === 'market') {
      job.perform(async request => {
        const preview = await pluginAction<Preview>({ action: 'download', id, digest, request });
        await refresh();
        return { preview, request };
      }, next => set(next), { retain: true, market: true });
    } else {
      job.perform(() => pluginAction<Preview>({ action: 'bundled', name: id }),
        p => set({ preview: p }), { cancellable: false });
    }
  }
  function edit(id: string) {
    back();
    set({ id });
  }
  const notices = snapshot?.market.installed[id];
  const transfers = !!snapshot && !page && Object.keys(snapshot.market.downloads).length > 0;
  const feedback = <>
      {notices && <MarketReason reason={notices.reason} />}
      {transfers && <Transfers market={snapshot.market} cancel={request => {
        if (job.owner.current === request) job.cancel();
        else void pluginAction({ action: 'cancel', request }).catch(() => {});
      }} />}
      {snapshot?.bundle_error && !page && <span role="alert">{t('plugins.bundle_error')}</span>}
      {snapshot?.storage_error && <span role="alert">{t('plugins.storage_error')}</span>}
      {failed && <button className={btn} onClick={refresh}>{t('plugins.retry')}</button>}
      {selected && runtime && runtime.state !== 'ready' && <Runtime runtime={runtime} />}
      {job.error && !(selected && runtime && job.error === runtimeFailure(runtime)) && <PluginError error={job.error} market={job.market} />}
      {!transfers && (job.busy || (!snapshot && !failed)) && <div className="plugin-actions">
        <span role="status">{t('plugins.busy')}</span>
        {job.canCancel && <button className={btn} onClick={job.cancel}>{t('common.cancel')}</button>}
      </div>}
  </>;
  const pkg = selected?.package;
  const display = pkg && name(pkg, i18n.language);
  return <ModalShell layer="top" size="md" fillHeight={!page || !!preview?.current} onClose={onClose} ariaLabel={heading}>
    <ModalHeader title={display ? <span className="plugin-heading-name" title={display}>{display}</span> : heading}
      icon={pkg && <PluginGlyph hero icon={snapshot?.discovery.find(o => o.package.manifest.id === id)?.icon} />}
      subtitle={pkg && [pkg.manifest.publisher, 'v' + pkg.manifest.version, t(`plugins.${pkg.source}`)].filter(Boolean).join('  ·  ')}
      closeLabel={t('plugins.close')} onClose={close} closeDisabled={committing}
      actions={page ? <button className={ghost} disabled={committing} onClick={back}><ArrowLeft aria-hidden />{t('plugins.back')}</button>
        : snapshot?.development && <button className={ghost} disabled={job.busy} onClick={() => set({ tools: true })}>
          <CodeXml aria-hidden />{t('plugins.tools')}</button>} />
    {selected && !selected.purge_pending
      ? <Editor key={selected.generation} {...{ id, selected, submit, loadOptions, back }} feedback={feedback} busy={job.busy}
          options={options?.generation === selected.generation ? options.items : {}}
          blocked={!!notices?.blocked} rollbackError={snapshot?.market.rollback[id]}
          canRun={selected.enabled && !selected.paused && runtime?.state !== 'unsupported'} />
      : <div className="modal-body plugin-body plugin-manager" aria-busy={job.busy}>
      {feedback}
      {page && 'samples' in page && <><strong>{t('plugins.preview')} · Demo</strong>
        {snapshot?.sample_files?.map(example => <button type="button" className={btn} disabled={job.busy}
          key={example.id} onClick={() => pick(false, example.id)}>
          {title(example, i18n.language)} · {example.id}.zip</button>)}</>}
      {snapshot && !page && <PluginLibrary snapshot={snapshot} reload={refresh} shelf={shelf} query={query}
        navigate={next => { setPendingSetup(undefined); setShelf(next); }} search={setQuery}
        busy={job.busy} preview={review} edit={edit} submit={submit} pick={() => pick(false)} />}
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
      {preview && <InstallReview preview={preview} />}
      {selected?.purge_pending && !job.busy && <button className={btn}
        onClick={() => submit({ action: 'remove', id, purge: true })}>{t('plugins.retry_purge')}</button>}
    </div>}
    {withdrawn && <div className="modal-footer plugin-confirm-footer">
      <span className="plugin-note modal-footer-start" role="status">{t('plugins.expired')}</span>
      <button className="btn-fluent btn-secondary" onClick={back}>{t('plugins.back')}</button>
    </div>}
    {preview && !withdrawn && <div className="modal-footer plugin-confirm-footer">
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
