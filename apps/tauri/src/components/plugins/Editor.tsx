import { useLayoutEffect, useState, type ReactNode } from 'react';
import { ChevronDown, ChevronUp, Info, RefreshCw, RotateCcw, Shield, Trash2, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { Action, Choice, Installed } from '../../services/api/plugins';
import { SettingsIconButton, SettingsRow } from '../SettingsRow';
import { ToggleSwitch } from '../ToggleSwitch';
import { Disclosure, fixedLabel, ServiceRisk, serviceNames, title } from './shared';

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
  return <SettingsRow title={label} hint={kind === 'text' ? t('plugins.no_secret') : undefined}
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
  const { t } = useTranslation();
  const [settings, set] = useState(selected.settings);
  const [confirm, show] = useState<'remove' | 'rollback'>();
  useLayoutEffect(() => {
    if (rollbackError && confirm === 'rollback') show(undefined);
  }, [confirm, rollbackError]);
  const [purge, clear] = useState(false);
  const [expanded, expand] = useState(false);
  const pkg = selected.package;
  const m = pkg.manifest;
  const invalid = m.api === 2 && m.settings.some(f => {
    const value = settings[f.id];
    if (f.required && !value?.trim()) return true;
    return f.kind === 'dynamic' && value && options[f.id] && !choices(options[f.id]).some(v => v.value === value);
  });
  const scope = m.permissions.content.map(k => t(`plugins.${k}`)).join('  ·  ') || t('plugins.selection');
  const inspection = m.api === 2 && m.settings.some(s => s.kind === 'dynamic');
  const hasService = serviceNames(pkg) || m.forwarding || m.paid || inspection;
  return <>
    <div className="modal-body plugin-body plugin-editor" aria-busy={busy}>
      {feedback}
      {rollbackError && <span className="plugin-paused" role="status">
        {t(rollbackError === 'revoked' ? 'plugins.market_previous_revoked' : 'plugins.market_previous_unavailable')}
      </span>}
      {m.settings.length > 0 && <section className="settings-section">
        <h4 className="plugin-section-title">{t('plugins.preferences')}</h4>
        <div className="settings-group">{m.settings.map(field =>
          <FieldRow key={field.id} {...{ field, selected, settings, set, busy, canRun }}
            loaded={options[field.id]} load={() => loadOptions(field.id)} />)}</div>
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
        {m.settings.length > 0 && <div className="modal-footer-actions">
          {!busy && <button className="btn-fluent btn-secondary" onClick={back}>{t('common.cancel')}</button>}
          <button className="btn-fluent btn-primary" disabled={busy || invalid || blocked}
            onClick={() => submit({ action: 'configure', id, settings })}>{t('common.save')}</button>
        </div>}
      </>}
    </div>
  </>;
}
