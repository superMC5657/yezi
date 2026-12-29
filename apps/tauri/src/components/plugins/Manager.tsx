import { useLayoutEffect, useRef, useState } from 'react';
import { ChevronDown, ChevronUp, CodeXml, Cpu, FolderOpen, Package, Plus, Puzzle, Settings2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { choosePlugin, pluginAction, type Action, type Installed, type Preview, type Snapshot } from '../../services/api/plugins';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';
import { SettingsIconButton, SettingsRow } from '../SettingsRow';
import { ToggleSwitch } from '../ToggleSwitch';
import { Disclosure, mib, name, Paused, PluginError, Runtime, runtimeFailure, title, useRequest, useSnapshot } from './shared';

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

type Page = { preview: Preview } | { id: string } | { tools: true } | undefined;

function Manager({ close }: { close: () => void }) {
  const { t, i18n } = useTranslation();
  const { snapshot, refresh, failed } = useSnapshot();
  const job = useRequest();
  const [page, set] = useState<Page>();
  const [expanded, expand] = useState(false);
  const [enable, setEnable] = useState(false);
  const [options, setOptions] = useState<{ generation: string; items: Record<string, string[]> }>();
  const preview = page && 'preview' in page ? page.preview : null;
  const id = page && 'id' in page ? page.id : '';
  const selected = snapshot?.plugins[id];
  function back() {
    job.cancel();
    setOptions(undefined);
    setEnable(false);
    set(undefined);
  }
  function submit(action: Action) {
    job.perform(() => pluginAction(action), () => { back(); void refresh(); }, { cancellable: false, runtime: action.action === 'clean' });
  }
  function pick(development: boolean) {
    job.perform(() => choosePlugin(development), p => { if (p) set({ preview: p }); }, { cancellable: false });
  }
  function loadOptions(key: string) {
    if (!selected) return;
    const generation = selected.generation;
    job.perform(request => pluginAction<string[]>({ action: 'options', id, key, request, locale: i18n.language }),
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
  const install = <button disabled={job.busy} className={empty ? 'btn-fluent btn-primary' : btn} onClick={() => pick(false)}>
    <Plus aria-hidden />{t('plugins.preview')}</button>;
  return <ModalShell layer="top" size="md" fillHeight onClose={onClose} ariaLabel={heading}>
    <ModalHeader title={heading} closeLabel={t('plugins.close')} onClose={close} closeDisabled={committing}
      actions={page ? <button className={ghost} disabled={committing} onClick={back}>{t('plugins.back')}</button>
        : snapshot?.development && <button className={ghost} disabled={job.busy} onClick={() => set({ tools: true })}>
          <CodeXml aria-hidden />{t('plugins.tools')}</button>} />
    <div className="modal-body plugin-body plugin-manager" aria-busy={job.busy}>
      {snapshot?.storage_error && <span role="alert">{t('plugins.storage_error')}</span>}
      {failed && <button className={btn} onClick={refresh}>{t('plugins.retry')}</button>}
      {selected && runtime && runtime.state !== 'ready' && <Runtime runtime={runtime} />}
      {job.error && !(selected && runtime && job.error === runtimeFailure(runtime)) && <PluginError error={job.error} />}
      {(job.busy || (!snapshot && !failed)) && <div className="plugin-actions">
        <span role="status">{t('plugins.busy')}</span>
        {job.canCancel && <button className={btn} onClick={job.cancel}>{t('common.cancel')}</button>}
      </div>}
      {snapshot && !page && <>
        <div className={empty ? 'plugin-empty' : 'plugin-list-heading'}>
          {empty ? <>
            <span className="plugin-glyph"><Puzzle size={28} strokeWidth={1.5} aria-hidden /></span>
            <h4>{t('plugins.empty')}</h4>
            <span>{t('plugins.empty_hint')}</span>
          </> : <strong>{t('plugins.installed')}</strong>}
          {install}
          {snapshot.bundled.map(item => <button className={ghost} key={item} disabled={job.busy}
            onClick={() => job.perform(() => pluginAction<Preview>({ action: 'bundled', name: item }), p => set({ preview: p }), { cancellable: false })}>
            {t('plugins.bundled')} · {item}</button>)}
        </div>
        {!empty && <div>{entries.map(([key, p]) => {
          const label = name(p.package, i18n.language);
          return <div className="plugin-row" key={key}>
            <span className="plugin-glyph"><Package size={19} strokeWidth={1.5} aria-hidden /></span>
            <div className="plugin-identity"><div title={label}>{label}</div>
              <small>{p.package.manifest.version} · {t(`plugins.${p.package.source}`)}</small>
              {p.paused && <Paused reason={p.paused} />}
            </div>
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
                  onClick={() => { back(); set({ id: key }); }}><Settings2 aria-hidden /></SettingsIconButton>
              </>}
          </div>;
        })}</div>}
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
        <span className="plugin-trust">{t('plugins.trust_note')}</span>
        {!preview.current && <label><input type="checkbox" checked={enable}
          onChange={e => setEnable(e.target.checked)} />{t('plugins.enable_install')}</label>}
        <div className="plugin-actions">
          <button className="btn-fluent btn-primary" disabled={job.busy}
            onClick={() => submit({ action: 'install', token: preview.token, enable })}>
            {preview.current ? t('plugins.trust_update') : t('plugins.trust')}</button>
          {!job.busy && <button className={btn} onClick={back}>{t('common.cancel')}</button>}
        </div>
      </>}
      {selected?.purge_pending && !job.busy && <button className={btn}
        onClick={() => submit({ action: 'remove', id, purge: true })}>{t('plugins.retry_purge')}</button>}
      {selected && !selected.purge_pending && <Editor key={selected.generation} {...{ id, selected, submit, loadOptions }} busy={job.busy}
        options={options?.generation === selected.generation ? options.items : {}}
        canRun={selected.enabled && !selected.paused && runtime?.state !== 'unsupported'} />}
    </div>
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

function Editor({ id, selected, options, submit, loadOptions, busy, canRun }: {
  id: string; selected: Installed; options: Record<string, string[]>; submit: (action: Action) => void;
  loadOptions: (key: string) => void; busy: boolean; canRun: boolean;
}) {
  const { t, i18n } = useTranslation();
  const [settings, set] = useState(selected.settings);
  const [confirm, show] = useState<'remove' | 'rollback'>();
  const [purge, clear] = useState(false);
  return <>
    <Disclosure pkg={selected.package} settings={selected.settings} />
    {selected.package.manifest.settings.length > 0 && <>
      <span>{t('plugins.no_secret')}</span>
      {selected.package.manifest.settings.map(s => {
        const value = settings[s.id] ?? '';
        const update = (next: string) => set({ ...settings, [s.id]: next });
        const values = s.kind === 'dynamic' ? options[s.id] ?? [] : s.options;
        return <div key={s.id} className="plugin-actions"><label>{title(s, i18n.language)}
          {s.kind === 'text' ? <input value={value} onChange={e => update(e.target.value)} />
            : <select value={value} onChange={e => update(e.target.value)}>
              {!values.includes(value) && <option value={value}>{value}</option>}
              {values.map(v => <option key={v} value={v}>{v}</option>)}
            </select>}</label>
          {s.kind === 'dynamic' && <button className={btn} disabled={busy || !canRun}
            onClick={() => loadOptions(s.id)}>{t('plugins.options')}</button>}</div>;
      })}
    </>}
    {selected.grants.map((g, i) => <span key={i}>{g.account} · {g.command} · {t(`plugins.${g.kind}`)} · {t(`plugins.${g.duration}`)}</span>)}
    <div className="plugin-actions">
      {selected.package.manifest.settings.length > 0 &&
        <button className={primary} disabled={busy} onClick={() => submit({ action: 'configure', id, settings })}>{t('common.save')}</button>}
      <button className={btn} disabled={busy} onClick={() => submit({ action: 'revoke', id })}>{t('plugins.revoke')}</button>
      {selected.previous && <button className={btn} disabled={busy} onClick={() => show('rollback')}>{t('plugins.rollback')}</button>}
      <button className={btn} disabled={busy} onClick={() => show('remove')}>{t('plugins.remove')}</button>
    </div>
    {confirm && <>
      {confirm === 'remove' ? <><span>{t('plugins.remove_note')}</span>
        <label><input type="checkbox" checked={purge} onChange={e => clear(e.target.checked)} />{t('plugins.purge')}</label></>
        : selected.previous && <Disclosure pkg={selected.previous} />}
      <div className="plugin-actions">
        <button className={btn} disabled={busy} onClick={() => submit(confirm === 'remove' ? { action: 'remove', id, purge } : { action: 'rollback', id })}>{t('plugins.confirm')}</button>
        {!busy && <button className={btn} onClick={() => show(undefined)}>{t('common.cancel')}</button>}
      </div>
    </>}
  </>;
}
