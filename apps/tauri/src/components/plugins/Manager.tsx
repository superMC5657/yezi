import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { choosePlugin, pluginAction, type Action, type Installed, type Preview } from '../../services/api/plugins';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';
import { SettingsRow } from '../SettingsRow';
import { Disclosure, name, PluginError, Runtime, title, useRequest, useSnapshot } from './shared';

const btn = 'btn-fluent btn-secondary btn-compact';
const primary = 'btn-fluent btn-fill btn-compact';

export function PluginsRow() {
  const { t } = useTranslation();
  const [open, set] = useState(false);
  return <SettingsRow title={t('plugins.title')}>
    <button className={btn} onClick={() => set(true)}>{t('plugins.manage')}</button>
    {open && <Manager close={() => set(false)} />}
  </SettingsRow>;
}

type Page = { preview: Preview } | { id: string } | { clean: true } | undefined;

function Manager({ close }: { close: () => void }) {
  const { t, i18n } = useTranslation();
  const { snapshot, refresh, failed } = useSnapshot();
  const job = useRequest();
  const [page, set] = useState<Page>();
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
    job.perform(() => pluginAction(action), () => { back(); void refresh(); }, { cancellable: false });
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
  return <ModalShell layer="top" size="md" fillHeight onClose={onClose} ariaLabel={t('plugins.title')}>
    <ModalHeader title={t('plugins.title')} closeLabel={t('plugins.close')} onClose={close} closeDisabled={committing}
      actions={page && <button className={btn} disabled={committing} onClick={back}>{t('plugins.back')}</button>} />
    <div className="modal-body plugin-body" aria-busy={job.busy}>
      {snapshot?.storage_error && <span role="alert">{t('plugins.storage_error')}</span>}
      {failed && <button className={btn} onClick={refresh}>{t('plugins.retry')}</button>}
      {runtime && <Runtime runtime={runtime} />}
      {job.error && <PluginError error={job.error} />}
      {job.busy && <div className="plugin-actions">
        <span role="status">{t('plugins.busy')}</span>
        {job.canCancel && <button className={btn} onClick={job.cancel}>{t('common.cancel')}</button>}
      </div>}
      {snapshot && !page && <>
        <div className="plugin-actions">
          <button disabled={job.busy} className={primary} onClick={() => pick(false)}>{t('plugins.preview')}</button>
          {snapshot.development && <button disabled={job.busy} className={btn} onClick={() => pick(true)}>{t('plugins.develop')}</button>}
          {snapshot.bundled.map(item => <button className={btn} key={item} disabled={job.busy}
            onClick={() => job.perform(() => pluginAction<Preview>({ action: 'bundled', name: item }), p => set({ preview: p }), { cancellable: false })}>
            {t('plugins.bundled')} · {item}</button>)}
        </div>
        {Object.keys(snapshot.plugins).length === 0 && <span>{t('plugins.empty')}</span>}
        {Object.entries(snapshot.plugins).map(([key, p]) =>
          p.purge_pending ? <SettingsRow key={key} title={name(p.package, i18n.language)}>
            <button className={btn} disabled={job.busy} onClick={() => submit({ action: 'remove', id: key, purge: true })}>
              {t('plugins.retry_purge')}</button>
          </SettingsRow> : <SettingsRow key={key} title={name(p.package, i18n.language)}
            status={<span>{t(`plugins.${p.package.source}`)} · {p.package.manifest.version} {p.paused}</span>}>
            <button className={btn} disabled={job.busy} onClick={() => submit({ action: 'enable', id: key, enabled: !p.enabled || !!p.paused })}>
              {p.paused ? t('plugins.resume') : p.enabled ? t('plugins.disable') : t('plugins.enable')}</button>
            <button className={btn} disabled={job.busy} onClick={() => { back(); set({ id: key }); }}>{t('plugins.settings')}</button>
          </SettingsRow>)}
        <div className="plugin-actions">
          <button className={btn} disabled={job.busy || runtime?.state === 'unsupported'}
            onClick={() => job.perform(request => pluginAction({ action: 'repair', request }), refresh)}>{t('plugins.repair')}</button>
          <button className={btn} disabled={job.busy || !runtime?.disk} onClick={() => set({ clean: true })}>{t('plugins.clean')}</button>
        </div>
        {!!snapshot.diagnostics.length && <details><summary>{t('plugins.diagnostics')}</summary>
          {snapshot.diagnostics.map((d, i) => <div key={i}>{d.id} · {d.version} · {d.phase} · {d.elapsed_ms} ms {d.error}</div>)}
        </details>}
      </>}
      {page && 'clean' in page && <>
        <strong>{t('plugins.clean_note')}</strong>
        <button className={btn} disabled={job.busy} onClick={() => submit({ action: 'clean' })}>{t('plugins.clean')}</button>
      </>}
      {preview && <>
        {preview.current && <><strong>{t('plugins.current')}</strong>
          <Disclosure pkg={preview.current.package} settings={preview.current.settings} /></>}
        <strong>{t('plugins.selected')}</strong>
        <Disclosure pkg={preview.package} settings={preview.settings} />
        <span>{t('plugins.trust_note')}</span>
        {!preview.current && <label><input type="checkbox" checked={enable}
          onChange={e => setEnable(e.target.checked)} />{t('plugins.enable_install')}</label>}
        <button className={primary} disabled={job.busy}
          onClick={() => submit({ action: 'install', token: preview.token, enable })}>
          {preview.current ? t('plugins.trust_update') : t('plugins.trust')}</button>
      </>}
      {selected?.purge_pending && !job.busy && <button className={btn}
        onClick={() => submit({ action: 'remove', id, purge: true })}>{t('plugins.retry_purge')}</button>}
      {selected && !selected.purge_pending && <Editor key={selected.generation} {...{ id, selected, submit, loadOptions }} busy={job.busy}
        options={options?.generation === selected.generation ? options.items : {}}
        canRun={selected.enabled && !selected.paused && runtime?.state !== 'unsupported'} />}
    </div>
  </ModalShell>;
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
      <button className={primary} disabled={busy} onClick={() => submit({ action: 'configure', id, settings })}>{t('common.save')}</button>
    </>}
    {selected.grants.map((g, i) => <span key={i}>{g.account} · {g.command} · {t(`plugins.${g.kind}`)} · {t(`plugins.${g.duration}`)}</span>)}
    <div className="plugin-actions">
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
