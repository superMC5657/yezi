import { useState } from 'react';
import { ChevronDown, ChevronUp, Info, RefreshCw, Shield, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { pluginAction, type Choice, type Installed, type Snapshot } from '../../services/api/plugins';
import { SettingsIconButton, SettingsRow } from '../SettingsRow';
import { ToggleSwitch } from '../ToggleSwitch';
import { Disclosure, fixedLabel, PluginError, Runtime, runtimeFailure, ServiceRisk, serviceNames, title, useRequest } from './shared';
import type { Library } from './useLibrary';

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

/** Draft settings of one installed generation. Mount it with the generation as the key. */
export function useSettingsForm({ id, selected, snapshot, library, saved }: {
  id: string; selected: Installed; snapshot: Snapshot; library: Library; saved: () => void;
}) {
  const { t, i18n } = useTranslation();
  const [settings, set] = useState(selected.settings);
  const [apiKey, setKey] = useState('');
  const [options, setOptions] = useState<Record<string, Choice[]>>({});
  const reading = useRequest();
  const probe = useRequest();
  const [models, setModels] = useState<Choice[]>();
  const [clearKey, setClearKey] = useState(false);
  const { runtime } = snapshot;
  const blocked = !!snapshot.market.installed[id]?.blocked;
  const busy = library.busy || reading.busy;
  function invalidateModels() {
    probe.cancel();
    setModels(undefined);
  }
  function changeSettings(next: Settings) {
    if (next.endpoint !== settings.endpoint) invalidateModels();
    set(next);
  }
  const pkg = selected.package;
  const m = pkg.manifest;
  const model = m.permissions.models_path && m.settings.find(field => field.id === 'model');
  const fields = (selected.provider_choice ? [selected.provider_choice, ...m.settings] : m.settings)
    .filter(field => field !== model);
  const credential = clearKey ? '' : apiKey || undefined;
  const active = selected.enabled && !selected.paused;
  const canProbe = active && !blocked;
  const inspection = m.settings.some(s => s.kind === 'dynamic');
  function load(key: string) {
    reading.perform(request => pluginAction<Choice[]>({ action: 'options', id, key, request, locale: i18n.language }),
      values => setOptions(old => ({ ...old, [key]: [...new Set(values)] })));
  }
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
  function save() {
    if (!m.permissions.endpoint) return library.submit({ action: 'configure', id, settings }, saved);
    probe.cancel();
    library.submit({ action: 'configure_endpoint', id, settings, generation: selected.generation, apiKey: credential }, saved);
  }
  const rows = <>
    {fields.map(field =>
      <FieldRow key={field.id} {...{ field, selected, settings, set: changeSettings, busy }}
        canRun={active && runtime.state !== 'unsupported'} loaded={options[field.id]} load={() => load(field.id)} />)}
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
  </>;
  const feedback = <>
    {inspection && runtime.state !== 'ready' && <Runtime runtime={runtime} />}
    {reading.error && reading.error !== runtimeFailure(runtime) && <PluginError error={reading.error} />}
    {reading.busy && <div className="plugin-actions">
      <span role="status">{t('plugins.busy')}</span>
      <button className="btn-fluent btn-secondary btn-compact" onClick={reading.cancel}>{t('common.cancel')}</button>
    </div>}
  </>;
  return { rows: fields.length || model ? rows : null, feedback, save, inspection,
    dirty: settings !== selected.settings || !!apiKey || clearKey, canSave: !busy && !invalid && !blocked };
}

/** Settings opened from app details. Saving or closing returns to the text the user was reading. */
export function Editor({ id, selected, snapshot, library, close }: {
  id: string; selected: Installed; snapshot: Snapshot; library: Library; close: () => void;
}) {
  const { t } = useTranslation();
  const form = useSettingsForm({ id, selected, snapshot, library, saved: close });
  const [expanded, expand] = useState(false);
  const pkg = selected.package;
  const m = pkg.manifest;
  const failure = library.errorOf(id);
  const scope = m.permissions.content.map(k => t(`plugins.${k}`)).join('  ·  ') || t(m.provides?.includes('ai.chat') ? 'plugins.chat_provider' : 'plugins.selection');
  return <>
    <div className="modal-body plugin-body plugin-editor" aria-busy={library.busy}>
      {form.feedback}
      {failure && <PluginError {...failure} />}
      {selected.provider_missing && <span className="plugin-note">{t('plugins.provider_required')}</span>}
      {form.rows && <section className="settings-section">
        <h4 className="plugin-section-title">{t('plugins.preferences')}</h4>
        <div className="settings-group">{form.rows}</div>
      </section>}
      <section className="plugin-access">
        <div className="plugin-access-line">
          <Shield size={16} strokeWidth={1.6} aria-hidden />
          <span>{t('plugins.permission_summary')}</span>
          <span className="plugin-scope">{scope}</span>
          {!selected.grants.length && <span className="plugin-note">{t('plugins.no_grants')}</span>}
        </div>
        {(serviceNames(pkg) || m.forwarding || m.paid || form.inspection) && <div className="plugin-note"><ServiceRisk pkg={pkg} />
          {form.inspection && t('plugins.inspection')}</div>}
        {m.requires.includes('ai.chat') && <div className="plugin-note">{t('plugins.chat_transfer')}</div>}
      </section>
      <div>
        <button type="button" className="plugin-details" aria-expanded={expanded} onClick={() => expand(!expanded)}>
          <Info size={16} strokeWidth={1.6} aria-hidden />{t('plugins.plugin_details')}
          {expanded ? <ChevronUp size={15} aria-hidden /> : <ChevronDown size={15} aria-hidden />}
        </button>
        {expanded && <Disclosure pkg={pkg} technical />}
      </div>
    </div>
    <div className="modal-footer plugin-editor-footer">
      <div className="modal-footer-actions">
        {!library.busy && <button className="btn-fluent btn-secondary" onClick={close}>{t('common.cancel')}</button>}
        {form.rows && <button className="btn-fluent btn-primary" disabled={!form.canSave} onClick={form.save}>{t('common.save')}</button>}
      </div>
    </div>
  </>;
}
