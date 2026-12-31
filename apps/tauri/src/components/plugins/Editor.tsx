import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ChevronDown, ChevronUp, Info, RefreshCw, Shield, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { pluginAction, type Choice, type Installed, type Snapshot } from '../../services/api/plugins';
import { SettingsIconButton, SettingsRow } from '../SettingsRow';
import { ToggleSwitch } from '../ToggleSwitch';
import { Disclosure, fixedLabel, PluginError, Runtime, runtimeFailure, ServiceRisk, serviceNames, title, useRequest } from './shared';
import { forget, type Library } from './useLibrary';

type Field = Installed['package']['manifest']['settings'][number];
/** Saves one setting. Resolves to false when the saved value did not change. */
type Commit = (id: string, value: string) => Promise<boolean>;

const SAVED_NOTE_MS = 1800;

function choices(rows: Choice[]) {
  return rows.map(v => typeof v === 'string' ? { label: v, value: v } : v);
}

/** Says briefly that a change was saved. Settings apply at once, so there is no button to confirm them. */
export function SavedNote({ shown }: { shown: boolean }) {
  const { t } = useTranslation();
  return <small className="plugin-saved" role="status">{shown && t('plugins.saved')}</small>;
}

/** Saves on blur or Enter and drops the text on Escape. Text that could not be saved stays in the field. */
function TextInput({ label, value, disabled, commit, discard }: {
  label: string; value: string; disabled: boolean; commit: (value: string) => Promise<boolean>; discard: () => void;
}) {
  const [draft, setDraft] = useState<string>();
  // Closing the dialog blurs the field before it is drawn again, so the text is read from here.
  const typed = useRef<string>(undefined);
  const sending = useRef<{ text: string }>(undefined);
  function type(text?: string) {
    typed.current = text;
    setDraft(text);
  }
  function drop() {
    type();
    discard();
  }
  function save() {
    const text = typed.current;
    if (text === undefined || text === sending.current?.text) return;
    if (text === value && !sending.current) { drop(); return; }
    const sent = sending.current = { text };
    void commit(text).then(done => {
      if (sending.current === sent) sending.current = undefined;
      if (done && typed.current === text) type();
    });
  }
  function press(event: React.KeyboardEvent) {
    if (event.nativeEvent.isComposing) return;
    if (event.key === 'Enter') save();
    else if (event.key === 'Escape' && typed.current !== undefined) drop();
  }
  return <input className="settings-input" spellCheck={false} aria-label={label} value={draft ?? value} disabled={disabled}
    onChange={e => type(e.target.value)} onBlur={save} onKeyDown={press} />;
}

function FieldRow({ field, selected, value, commit, discard, loaded, busy, canRun, load }: {
  field: Field; selected: Installed; value: string; commit: Commit; discard: () => void;
  loaded?: Choice[]; busy: boolean; canRun: boolean; load: () => void;
}) {
  const { t, i18n } = useTranslation();
  const { id, kind, required } = field;
  const label = title(field, i18n.language);
  const update = (next: string) => commit(id, next);
  const dynamic = kind === 'dynamic';
  const values = choices(dynamic ? loaded ?? [] : field.options);
  const matched = values.some(v => v.value === value);
  const missing = dynamic && !!value && !matched && (loaded || selected.needs_configuration?.includes(id));
  const note = loaded?.length === 0 ? t('plugins.no_options') : missing ? t('plugins.unavailable_option')
    : !value && required ? t('plugins.required') : '';
  return <SettingsRow title={label} hint={kind === 'text' ? t('plugins.no_secret') : undefined}
    status={note && <span className="settings-row-note">{note}</span>}>
    {kind === 'boolean' ? <ToggleSwitch label={label} checked={value === 'true'} disabled={busy}
      onChange={next => void update(String(next))} />
      : kind === 'text' ? <TextInput label={label} value={value} disabled={busy} commit={update} discard={discard} />
        : <span className="plugin-select">
          <select aria-label={label} value={value} title={value} disabled={busy || !values.length}
            onChange={e => void update(e.target.value)}>
            {!matched && <option value={value} disabled>{value || t('plugins.choose')}</option>}
            {values.map(v => <option key={v.value} value={v.value}>
              {!dynamic ? fixedLabel(field, v.value, i18n.language) : v.label === v.value ? v.label : v.label + ' · ' + v.value}</option>)}
          </select>
          <ChevronDown size={14} strokeWidth={1.5} aria-hidden />
        </span>}
    {dynamic && selected.package.manifest.api === 2 && !required && value &&
      <SettingsIconButton label={t('plugins.clear_choice')} disabled={busy} onClick={() => void update('')}><X aria-hidden /></SettingsIconButton>}
    {dynamic && <button type="button" className="btn-fluent btn-fill" disabled={busy || !canRun} onClick={load}>
      <RefreshCw size={14} strokeWidth={1.5} aria-hidden />{t('plugins.options')}</button>}
  </SettingsRow>;
}

/**
 * Settings of one installed package, saved as soon as they change. The API address and its key are
 * the exception: they belong together and are saved by the connect button. Mount it with the package
 * digest as the key, because every save starts a new generation.
 */
export function useSettingsForm({ id, selected, snapshot, library }: {
  id: string; selected: Installed; snapshot: Snapshot; library: Library;
}) {
  const { t, i18n } = useTranslation();
  // Shown until the snapshot catches up, so a control never jumps back while its value is being saved.
  const [pending, setPending] = useState<Record<string, string>>({});
  const [address, setAddress] = useState<string>();
  const [apiKey, setKey] = useState('');
  const [options, setOptions] = useState<Record<string, Choice[]>>({});
  const reading = useRequest();
  const probe = useRequest();
  const [models, setModels] = useState<Choice[]>();
  // A model picked from the list replaces whatever was typed, including text that could not be saved.
  const [picked, pick] = useState(0);
  const [saved, setSaved] = useState(false);
  const fade = useRef<number>(undefined);
  useEffect(() => () => window.clearTimeout(fade.current), []);
  // A new form no longer holds the text that an earlier one could not save.
  useLayoutEffect(() => forget(id), [id]);
  const { runtime } = snapshot;
  const blocked = !!snapshot.market.installed[id]?.blocked;
  const busy = library.busy || reading.busy || blocked;
  const m = selected.package.manifest;
  const model = m.permissions.models_path && m.settings.find(field => field.id === 'model');
  const connected = m.permissions.endpoint ? m.settings.find(field => field.id === 'endpoint') : undefined;
  const fields = (selected.provider_choice ? [selected.provider_choice, ...m.settings] : m.settings)
    .filter(field => field !== model && field !== connected);
  const active = selected.enabled && !selected.paused;
  const canProbe = active && !blocked;
  const inspection = m.settings.some(s => s.kind === 'dynamic');
  const valueOf = (key: string) => pending[key] ?? selected.settings[key] ?? '';
  const endpoint = address ?? valueOf('endpoint');
  const relink = endpoint !== valueOf('endpoint') || !!apiKey;

  async function store(key: string, value: string, secret?: string) {
    const done = await library.save(id, key, value, secret);
    if (!done) return false;
    setSaved(true);
    window.clearTimeout(fade.current);
    fade.current = window.setTimeout(() => setSaved(false), SAVED_NOTE_MS);
    return true;
  }
  const commit: Commit = async (key, value) => {
    setPending(old => ({ ...old, [key]: value }));
    const done = await store(key, value);
    setPending(old => {
      if (old[key] !== value) return old;
      const next = { ...old };
      delete next[key];
      return next;
    });
    return done;
  };
  function invalidateModels() {
    probe.cancel();
    setModels(undefined);
  }
  function load(key: string) {
    reading.perform(request => pluginAction<Choice[]>({ action: 'options', id, key, request, locale: i18n.language }),
      values => setOptions(old => ({ ...old, [key]: [...new Set(values)] })));
  }
  async function link() {
    if (busy || probe.busy || !endpoint.trim()) return;
    invalidateModels();
    if (relink) {
      if (!await store('endpoint', endpoint.trim(), apiKey || undefined)) return;
      setAddress(undefined);
      setKey('');
    }
    if (canProbe) probe.perform(async request => {
      const latest = await library.saved(id);
      return pluginAction<Choice[]>({ action: 'probe_models', id, request, generation: latest?.generation ?? '',
        endpoint: latest?.settings.endpoint ?? '' });
    }, setModels);
  }
  /** Enter connects. Escape restores what is saved in this field. */
  function press(event: React.KeyboardEvent, edited: boolean, restore: () => void) {
    if (event.nativeEvent.isComposing) return;
    if (event.key === 'Enter') void link();
    if (event.key !== 'Escape' || !edited) return;
    invalidateModels();
    restore();
    forget(id, 'endpoint');
  }
  const rows = <>
    {fields.map(field =>
      <FieldRow key={field.id} {...{ field, selected, commit, busy }} value={valueOf(field.id)} discard={() => forget(id, field.id)}
        canRun={active && runtime.state !== 'unsupported'} loaded={options[field.id]} load={() => load(field.id)} />)}
    {connected && <>
      <SettingsRow title={title(connected, i18n.language)} hint={t('plugins.endpoint_hint')}
        status={!endpoint && <span className="settings-row-note">{t('plugins.required')}</span>}>
        <input className="settings-input" spellCheck={false} aria-label={title(connected, i18n.language)} value={endpoint}
          disabled={busy} onKeyDown={event => press(event, address !== undefined, () => setAddress(undefined))}
          onChange={event => { invalidateModels(); setAddress(event.target.value); }} />
      </SettingsRow>
      <SettingsRow title={t('plugins.api_key')} hint={t(selected.has_api_key ? 'plugins.key_saved' : 'plugins.key_optional')}>
        <input type="password" className="settings-input" autoComplete="new-password" spellCheck={false}
          placeholder={selected.has_api_key ? '••••••••' : undefined}
          aria-label={t('plugins.api_key')} value={apiKey} disabled={busy}
          onKeyDown={event => press(event, !!apiKey, () => setKey(''))}
          onChange={event => { invalidateModels(); setKey(event.target.value); }} />
        {selected.has_api_key && <SettingsIconButton label={t('plugins.clear_key')} disabled={busy} onClick={() => {
          invalidateModels();
          setKey('');
          void store('endpoint', valueOf('endpoint'), '');
        }}><X aria-hidden /></SettingsIconButton>}
      </SettingsRow>
    </>}
    {model && <>
      <SettingsRow title={t('plugins.provider_connection')} hint={t('plugins.probe_hint')}
        status={probe.error && probe.error !== 'cancelled' ? <PluginError error={probe.error} /> : <span className="settings-row-note" role="status">
          {!canProbe ? t('plugins.probe_enable') : probe.busy ? t('plugins.testing_models')
            : models ? t(models.length ? 'plugins.models_loaded' : 'plugins.models_empty')
              : probe.error ? t('plugins.probe_interrupted') : null}
        </span>}>
        {probe.busy
          ? <button type="button" className="btn-fluent btn-secondary" onClick={invalidateModels}>{t('common.cancel')}</button>
          : relink || !valueOf('model')
            ? <button type="button" className="btn-fluent btn-primary" disabled={busy || !endpoint.trim() || !relink && !canProbe}
              onClick={link}>{t('plugins.link')}</button>
            : <button type="button" className="btn-fluent btn-fill" disabled={busy || !canProbe} onClick={link}>
              <RefreshCw size={14} aria-hidden />{t('plugins.fetch_models')}</button>}
      </SettingsRow>
      {!!models?.length && <SettingsRow title={t('plugins.available_models')}>
        <span className="plugin-select">
          <select aria-label={t('plugins.available_models')} disabled={busy}
            value={choices(models).some(v => v.value === valueOf('model')) ? valueOf('model') : ''}
            onChange={event => { pick(n => n + 1); void commit('model', event.target.value); }}>
            <option disabled value="">{t('plugins.choose')}</option>
            {choices(models).map(v => <option key={v.value} value={v.value}>{v.value}</option>)}
          </select>
          <ChevronDown size={14} strokeWidth={1.5} aria-hidden />
        </span>
      </SettingsRow>}
      <SettingsRow title={title(model, i18n.language)} hint={t('plugins.manual_model')}>
        <TextInput key={picked} label={title(model, i18n.language)} value={valueOf('model')} disabled={busy} commit={value => commit('model', value)}
          discard={() => forget(id, 'model')} />
      </SettingsRow>
    </>}
  </>;
  const unsaved = library.unsaved(id);
  const feedback = <>
    {inspection && runtime.state !== 'ready' && <Runtime runtime={runtime} />}
    {unsaved && <PluginError error={unsaved} />}
    {reading.error && !['cancelled', runtimeFailure(runtime)].includes(reading.error) && <PluginError error={reading.error} />}
    {reading.busy && <div className="plugin-actions">
      <span role="status">{t('plugins.busy')}</span>
      <button className="btn-fluent btn-secondary btn-compact" onClick={reading.cancel}>{t('common.cancel')}</button>
    </div>}
  </>;
  return { rows: fields.length || model ? rows : null, feedback, inspection, saved };
}

/** Settings opened from app details. Closing returns to the text the user was reading. */
export function Editor({ id, selected, snapshot, library, close }: {
  id: string; selected: Installed; snapshot: Snapshot; library: Library; close: () => void;
}) {
  const { t } = useTranslation();
  const form = useSettingsForm({ id, selected, snapshot, library });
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
        <h4 className="plugin-section-title">{t('plugins.preferences')}<SavedNote shown={form.saved} /></h4>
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
        <button className="btn-fluent btn-primary" disabled={library.busy} onClick={() => library.finish(id, close)}>{t('plugins.done')}</button>
      </div>
    </div>
  </>;
}
