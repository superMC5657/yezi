import { useLayoutEffect, useState, type ReactNode } from 'react';
import { ChevronDown, ChevronUp, Info, RefreshCw, RotateCcw, Shield, Trash2, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { pluginAction, type Action, type Choice, type Installed } from '../../services/api/plugins';
import { SettingsIconButton, SettingsRow } from '../SettingsRow';
import { ToggleSwitch } from '../ToggleSwitch';
import { Disclosure, fixedLabel, PluginError, ServiceRisk, serviceNames, title, useRequest } from './shared';

const ghost = 'btn-fluent btn-ghost btn-compact';
type Settings = Installed['settings'];
type Field = Installed['package']['manifest']['settings'][number];

function choices(rows: Choice[]) {
  return rows.map(v => typeof v === 'string' ? { label: v, value: v } : v);
}

function FieldRow({ field, selected, settings, set, loaded, busy, canRun, load }: {
  field: Field; selected: Installed; settings: Settings; set: (s: Settings) => void;
  loaded?: Choice[]; busy: boolean; canRun: boolean; load: () => void;
}) {
  const { t, i18n } = useTranslation();
  const { id, kind, required } = field;
  const label = title(field, i18n.language);
  const value = settings[id] ?? '';
  const update = (next: string) => set({ ...settings, [id]: next });
  const dynamic = kind === 'dynamic';
  const values = choices(dynamic ? loaded ?? [] : field.options);
  const matched = values.some(v => v.value === value);
  const missing = dynamic && !!value && !matched && (loaded || selected.needs_configuration?.includes(id));
  const note = loaded?.length === 0 ? t('plugins.no_options') : missing ? t('plugins.unavailable_option')
    : !value && required ? t('plugins.required') : '';
  return <SettingsRow title={label} hint={id === 'endpoint' && selected.package.manifest.permissions.endpoint
    ? t('plugins.endpoint_hint') : kind === 'text' ? t('plugins.no_secret') : undefined}
    status={note && <span className="settings-row-note">{note}</span>}>
    {kind === 'boolean' ? <ToggleSwitch label={label} checked={value === 'true'} disabled={busy}
      onChange={next => update(String(next))} />
      : kind === 'text' ? <input className="settings-input" aria-label={label} value={value} disabled={busy}
        onChange={e => update(e.target.value)} />
        : <span className="plugin-select">
          <select aria-label={label} value={value} title={value} disabled={busy || !values.length}
            onChange={e => update(e.target.value)}>
            {!matched && <option value={value} disabled>{value || t('plugins.choose')}</option>}
            {values.map(v => <option key={v.value} value={v.value}>
              {!dynamic ? fixedLabel(field, v.value, i18n.language) : v.label === v.value ? v.label : v.label + ' · ' + v.value}</option>)}
          </select>
          <ChevronDown size={14} strokeWidth={1.5} aria-hidden />
        </span>}
    {dynamic && selected.package.manifest.api === 2 && !required && value &&
      <SettingsIconButton label={t('plugins.clear_choice')} disabled={busy} onClick={() => {
        const next = { ...settings };
        delete next[id];
        set(next);
      }}><X aria-hidden /></SettingsIconButton>}
    {dynamic && <button type="button" className="btn-fluent btn-fill" disabled={busy || !canRun} onClick={load}>
      <RefreshCw size={14} strokeWidth={1.5} aria-hidden />{t('plugins.options')}</button>}
  </SettingsRow>;
}

export function Editor({ id, selected, options, submit, loadOptions, busy, canRun, feedback, back, blocked, rollbackError }: {
  id: string; selected: Installed; options: Record<string, Choice[]>; submit: (action: Action) => void;
  loadOptions: (key: string) => void; busy: boolean; canRun: boolean; feedback: ReactNode; back: () => void; blocked?: boolean; rollbackError?: string;
}) {
  const { t, i18n } = useTranslation();
  const [settings, set] = useState(selected.settings);
  const [apiKey, setKey] = useState('');
  const probe = useRequest();
  const [models, setModels] = useState<Choice[]>();
  function invalidateModels() {
    probe.cancel();
    setModels(undefined);
  }
  function changeSettings(next: Settings) {
    if (next.endpoint !== settings.endpoint) invalidateModels();
    set(next);
  }
  const [clearKey, setClearKey] = useState(false);
  const [confirm, show] = useState<'remove' | 'rollback'>();
  useLayoutEffect(() => {
    if (rollbackError && confirm === 'rollback') show(undefined);
  }, [confirm, rollbackError]);
  const [purge, clear] = useState(false);
  const [expanded, expand] = useState(false);
  const pkg = selected.package;
  const m = pkg.manifest;
  const model = m.permissions.models_path && m.settings.find(field => field.id === 'model');
  const fields = (selected.provider_choice ? [selected.provider_choice, ...m.settings] : m.settings)
    .filter(field => field !== model);
  const credential = clearKey ? '' : apiKey || undefined;
  const canProbe = selected.enabled && !selected.paused && !blocked;
  function testConnection() {
    setModels(undefined);
    probe.perform(request => pluginAction<Choice[]>({
      action: 'probe_models', id, generation: selected.generation, request,
      endpoint: settings.endpoint, apiKey: credential,
    }), setModels);
  }
  const invalid = m.api === 2 && m.settings.some(f => {
    const value = settings[f.id];
    if (f.required && !value?.trim()) return true;
    return f.kind === 'dynamic' && value && options[f.id] && !choices(options[f.id]).some(v => v.value === value);
  });
  const scope = m.permissions.content.map(k => t(`plugins.${k}`)).join('  ·  ') || t(m.provides?.includes('ai.chat') ? 'plugins.chat_provider' : 'plugins.selection');
  const inspection = m.api === 2 && m.settings.some(s => s.kind === 'dynamic');
  const hasService = serviceNames(pkg) || m.forwarding || m.paid || inspection;
  function save() {
    if (!m.permissions.endpoint) return submit({ action: 'configure', id, settings });
    probe.cancel();
    submit({ action: 'configure_endpoint', id, settings, generation: selected.generation, apiKey: credential });
  }
  return <>
    <div className="modal-body plugin-body plugin-editor" aria-busy={busy}>
      {feedback}
      {selected.provider_missing &&
        <span className="plugin-note">{t('plugins.provider_required')}</span>}
      {rollbackError && <span className="plugin-paused" role="status">
        {t(rollbackError === 'revoked' ? 'plugins.market_previous_revoked' : 'plugins.market_previous_unavailable')}
      </span>}
      {fields.length > 0 && <section className="settings-section">
        <h4 className="plugin-section-title">{t('plugins.preferences')}</h4>
        <div className="settings-group">{fields.map(field =>
          <FieldRow key={field.id} {...{ field, selected, settings, set: changeSettings, busy, canRun }}
            loaded={options[field.id]} load={() => loadOptions(field.id)} />)}
          {m.permissions.endpoint && <>
            <SettingsRow title={t('plugins.api_key')} hint={t(selected.has_api_key ? 'plugins.key_saved' : 'plugins.key_optional')}>
              <input type="password" className="settings-input" autoComplete="new-password" spellCheck={false}
                aria-label={t('plugins.api_key')} value={apiKey} disabled={busy || clearKey}
                onChange={event => { invalidateModels(); setKey(event.target.value); }} />
            </SettingsRow>
            {selected.has_api_key && <SettingsRow title={t('plugins.clear_key')}>
              <ToggleSwitch label={t('plugins.clear_key')} checked={clearKey} disabled={busy}
                onChange={next => { invalidateModels(); setClearKey(next); setKey(''); }} />
            </SettingsRow>}
          </>}
          {model && <>
            <SettingsRow title={t('plugins.provider_connection')} hint={t('plugins.probe_hint')}
              status={probe.error ? <PluginError error={probe.error} /> : <span className="settings-row-note" role="status">
                {!canProbe ? t('plugins.probe_enable') : probe.busy ? t('plugins.testing_models')
                  : models ? t(models.length ? 'plugins.models_loaded' : 'plugins.models_empty') : null}
              </span>}>
              {probe.busy
                ? <button type="button" className="btn-fluent btn-secondary" onClick={invalidateModels}>{t('common.cancel')}</button>
                : <button type="button" className="btn-fluent btn-fill" disabled={busy || !canProbe || !settings.endpoint?.trim()}
                  onClick={testConnection}><RefreshCw size={14} aria-hidden />{t('plugins.probe_models')}</button>}
            </SettingsRow>
            {!!models?.length && <SettingsRow title={t('plugins.available_models')}>
              <span className="plugin-select">
                <select aria-label={t('plugins.available_models')} disabled={busy}
                  value={choices(models).some(v => v.value === settings.model) ? settings.model : ''}
                  onChange={event => set({ ...settings, model: event.target.value })}>
                  <option disabled value="">{t('plugins.choose')}</option>
                  {choices(models).map(v => <option key={v.value} value={v.value}>{v.value}</option>)}
                </select>
                <ChevronDown size={14} strokeWidth={1.5} aria-hidden />
              </span>
            </SettingsRow>}
            <SettingsRow title={title(model, i18n.language)} hint={t('plugins.manual_model')}>
              <input className="settings-input" spellCheck={false} aria-label={title(model, i18n.language)}
                value={settings.model ?? ''} disabled={busy} onChange={e => set({ ...settings, model: e.target.value })} />
            </SettingsRow>
          </>}
        </div>
      </section>}
      <section className="plugin-access">
        <div className="plugin-access-line">
          <Shield size={16} strokeWidth={1.6} aria-hidden />
          <span>{t('plugins.permission_summary')}</span>
          <span className="plugin-scope">{scope}</span>
          {!selected.grants.length && <span className="plugin-note">{t('plugins.no_grants')}</span>}
        </div>
        {hasService && <div className="plugin-note"><ServiceRisk pkg={pkg} />
          {inspection && t('plugins.inspection')}</div>}
        {m.requires.includes('ai.chat') && <div className="plugin-note">{t('plugins.chat_transfer')}</div>}
        {selected.grants.length > 0 && <div className="plugin-grants">
          <div>{selected.grants.map((g, i) => <div key={i}>
            {g.account} · {g.command} · {t(`plugins.${g.kind}`)} · {t(`plugins.${g.duration}`)}</div>)}</div>
          <button className={ghost} disabled={busy} onClick={() => submit({ action: 'revoke', id })}>{t('plugins.revoke')}</button>
        </div>}
      </section>
      <div>
        <button type="button" className="plugin-details" aria-expanded={expanded}
          onClick={() => expand(!expanded)}>
          <Info size={16} strokeWidth={1.6} aria-hidden />{t('plugins.plugin_details')}
          {expanded ? <ChevronUp size={15} aria-hidden /> : <ChevronDown size={15} aria-hidden />}
        </button>
        {expanded && <Disclosure pkg={pkg} technical />}
      </div>
      {confirm === 'remove' ? <div className="plugin-confirm">
        <strong>{t('plugins.remove_note')}</strong>
        <label><input type="checkbox" checked={purge} onChange={e => clear(e.target.checked)} />{t('plugins.purge')}</label>
      </div> : confirm === 'rollback' && selected.previous && <Disclosure pkg={selected.previous} />}
    </div>
    <div className="modal-footer plugin-editor-footer">
      {confirm ? <>
        {!busy && <button autoFocus className="btn-fluent btn-secondary" onClick={() => show(undefined)}>{t('common.cancel')}</button>}
        <button className="btn-fluent btn-danger" disabled={busy}
          onClick={() => submit(confirm === 'remove' ? { action: 'remove', id, purge } : { action: 'rollback', id })}>{t('plugins.confirm')}</button>
      </> : <>
        <div className="modal-footer-start">
          <button className={ghost} disabled={busy} onClick={() => show('remove')}><Trash2 aria-hidden />{t('plugins.remove')}</button>
          {selected.previous && !rollbackError && <button className={ghost} disabled={busy} onClick={() => show('rollback')}>
            <RotateCcw aria-hidden />{t('plugins.rollback')}</button>}
        </div>
        {fields.length > 0 && <div className="modal-footer-actions">
          {!busy && <button className="btn-fluent btn-secondary" onClick={back}>{t('common.cancel')}</button>}
          <button className="btn-fluent btn-primary" disabled={busy || invalid || blocked}
            onClick={save}>{t('common.save')}</button>
        </div>}
      </>}
    </div>
  </>;
}
