import { fieldKey } from '../../lib/pluginFields';
import { useCallback, useEffect, useRef, useState } from 'react';
import { ShieldAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { observePlugins, pluginAction, type MarketNotice, type Named, type Offer, type Package, type Snapshot } from '../../services/api/plugins';
import { marketError } from './Market';
import './plugins.css';

export function useSnapshot() {
  const [snapshot, set] = useState<Snapshot>();
  const newest = useRef<Snapshot>(undefined);
  const [failed, fail] = useState(false);
  const latest = useRef(0);
  /** Returns the newest snapshot, or the last known one when reading fails. */
  const refresh = useCallback(async () => {
    const request = ++latest.current;
    try {
      const next = await pluginAction<Snapshot>({ action: 'snapshot' });
      if (!newest.current || next.revision >= newest.current.revision) set(newest.current = next);
      if (request === latest.current) fail(false);
    } catch {
      if (request === latest.current) fail(true);
    }
    return newest.current;
  }, []);
  useEffect(() => {
    let active = true;
    const listener = observePlugins(refresh).catch(() => undefined);
    void listener.then(() => { if (active) void refresh(); });
    return () => { active = false; void listener.then(stop => stop?.()); };
  }, [refresh]);
  return { snapshot, newest, failed, refresh };
}

// A new request gets a fresh owner even when the plugin and command are unchanged.
export function useRequest() {
  const owner = useRef('');
  const cancellable = useRef(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<{ error: string; market?: boolean }>();
  const [runtimeError, setRuntimeError] = useState('');
  const cancel = useCallback(() => {
    const request = owner.current;
    owner.current = '';
    if (request && cancellable.current) void pluginAction({ action: 'cancel', request }).catch(() => {});
    setBusy(false);
    setFailure(undefined);
    setRuntimeError('');
  }, []);
  useEffect(() => {
    const changed = () => { if (cancellable.current) cancel(); };
    window.addEventListener('yezi:oauth-changed', changed);
    return () => { window.removeEventListener('yezi:oauth-changed', changed); cancel(); };
  }, [cancel]);

  function perform<T>(job: (request: string) => Promise<T>, done: (result: T) => void,
    options: { request?: string; retain?: boolean; cancellable?: boolean; runtime?: boolean; market?: boolean } = {}) {
    if (busy || options.request === '') return;
    const request = options.request ?? crypto.randomUUID();
    cancellable.current = options.cancellable ?? true;
    owner.current = request;
    setBusy(true);
    setFailure(undefined);
    setRuntimeError('');
    void job(request).then(value => {
      if (owner.current === request) done(value);
    }).catch(reason => {
      if (owner.current !== request) return;
      const error = typeof reason === 'string' ? reason : 'error';
      if (options.runtime) setRuntimeError(error);
      else setFailure({ error, market: options.market });
    }).finally(() => {
      if (owner.current === request) {
        if (!options.retain) owner.current = '';
        setBusy(false);
      }
    });
  }
  return { busy, error: failure?.error ?? '', market: failure?.market, runtimeError, cancel, perform, owner,
    canCancel: busy && cancellable.current };
}

export function PluginError({ error, market = false }: { error: string; market?: boolean }) {
  const { t } = useTranslation();
  const key = marketError(error, market);
  if (key) return <div role="alert">{t(`plugins.${key}`)}</div>;
  const specific: Record<string, string> = {
    bundle: t('plugins.bundle_error'), busy: t('plugins.queue_busy'),
    unsupported_api: t('plugins.missing_api'), unsupported_capability: t('plugins.missing_capability'),
    models_unavailable: t('plugins.models_unavailable'),
    invalid_endpoint: t('plugins.invalid_endpoint'), replace_key: t('plugins.replace_key'),
    invalid_key: t('plugins.invalid_key'), storage: t('plugins.provider_storage'),
    provider_required: t('plugins.provider_required'),
    configuration_required: t('plugins.configuration_required'), service_unavailable: t('plugins.service_unavailable'),
    invalid_input: t('plugins.invalid_input'), invalid_output: t('plugins.invalid_output'), rate_limited: t('plugins.rate_limited'), gateway_auth: t('plugins.gateway_auth'),
    gateway_timeout: t('plugins.gateway_timeout'), limit: t('plugins.limit'),
  };
  const help = Object.prototype.hasOwnProperty.call(specific, error) ? specific[error] : ['stale', 'expired', 'cancelled'].includes(error) ? t('plugins.expired')
    : ['denied', 'missing_evidence'].includes(error) ? t('plugins.unverified')
    : ['unsupported', 'download', 'integrity'].includes(error) ? t('plugins.runtime_error')
    : ['host', 'protocol', 'load', 'execution', 'timeout', 'paused'].includes(error) ? t('plugins.fault')
    : t('plugins.invalid');
  return <div role="alert">{help} · {error}</div>;
}

export function title(item: Named, locale: string) {
  return locale.startsWith('en') && item.title_en || item.title;
}
export function name(pkg: Package, locale: string) {
  return locale.startsWith('en') && pkg.manifest.name_en || pkg.manifest.name;
}

export function noticeName(notice: MarketNotice, locale: string) {
  return locale.startsWith('en') && notice.name_en || notice.name;
}
export function summaryOf({ offer, pkg }: { offer?: Offer; pkg?: Package }, locale: string) {
  const en = locale.startsWith('en');
  return en && offer?.summary_en || offer?.summary || en && pkg?.manifest.purpose_en || pkg?.manifest.purpose || '';
}

export function fixedLabel(field: Package['manifest']['settings'][number], value: string, locale: string) {
  const option = field.option_labels && Object.prototype.hasOwnProperty.call(field.option_labels, value) && field.option_labels[value];
  return option && ((locale.startsWith('en') && option.title_en) || option.title) || value;
}

export function serviceNames(pkg: Package) {
  const { network, services = [], endpoint, models_path } = pkg.manifest.permissions;
  const names = [...network, ...services.map(s => s.service + ' · ' + s.host)];
  if (endpoint) names.push('POST /' + endpoint);
  if (models_path) names.push('GET /' + models_path);
  return names.join(', ');
}

export function ServiceRisk({ pkg }: { pkg: Package }) {
  const { t } = useTranslation();
  const m = pkg.manifest;
  return <div className="plugin-service">
    {m.permissions.endpoint && <span>{t('plugins.endpoint_hint')}</span>}
    {serviceNames(pkg) && <span>{serviceNames(pkg)}</span>}
    {m.forwarding && <span>{t('plugins.forward')}</span>}
    {m.paid && <span>{t('plugins.paid')}</span>}
  </div>;
}

export function TrustNotice() {
  const { t } = useTranslation();
  return <div className="plugin-trust">
    <ShieldAlert size={16} strokeWidth={1.6} aria-hidden /><span>{t('plugins.trust_note')}</span>
  </div>;
}

export function commandLabels(c: Package['manifest']['commands'][number]) {
  const page = c.location === 'app.detail.actions' ? 'app_detail' : c.location === 'app.changelog.actions' ? 'changelog' : 'readme';
  return { page: `plugins.${page}`, result: `plugins.result_${c.result || 'legacy'}` } as const;
}

export function Disclosure({ pkg, command, settings, technical = false }: {
  pkg: Package; command?: string; settings?: Record<string, string>; technical?: boolean;
}) {
  const { t, i18n } = useTranslation();
  const m = pkg.manifest;
  const capabilities = pkg.capabilities ?? m.requires;
  const commands = m.commands.filter(c => !command || c.id === command);
  const none = t('plugins.none');
  const purpose = (i18n.language.startsWith('en') && m.purpose_en) || m.purpose || none;
  return <div className="plugin-disclosure">
    {!technical && <div className="plugin-package-label">
      <strong>{name(pkg, i18n.language)}</strong>
      <span className="status-tag">{t(`plugins.${pkg.source}`)}</span>
      <span>v{m.version}</span>
    </div>}
    {!technical && <p className="plugin-purpose" aria-label={t('plugins.purpose')}>{purpose}</p>}
    <dl className="plugin-facts" aria-label={t('plugins.permission_summary')}>
      {technical && <><dt>{t('plugins.purpose')}</dt><dd>{purpose}</dd></>}
      {m.provides?.includes('ai.chat') ? <><dt>{t('plugins.chat_provider')}</dt><dd>ai.chat</dd></> : <><dt>{t('plugins.commands')}</dt><dd>{commands.map(c => {
        const { page, result } = commandLabels(c);
        const selected = c.input?.kind === 'catalog.selection' ? c.input : null;
        return <div key={c.id} className="plugin-command-info">
          <span>{title(c, i18n.language)} · {t(page)} → {t(result)}</span>
          {selected && <>
            <span>{t(selected.min === selected.max ? 'plugins.catalog_fixed' : 'plugins.catalog_range', { min: selected.min, max: selected.max })}</span>
            <span>{t('plugins.catalog_summary')} · {[t('plugins.catalog_base'), ...selected.fields.map(field => t(`plugins.${fieldKey(field)}`))].join(' · ')}</span>
          </>}
        </div>;
      })}</dd></>}
      {m.permissions.content.length > 0 && <><dt>{t('plugins.access')}</dt>
        <dd>{m.permissions.content.map(k => t(`plugins.${k}`)).join(', ')}</dd></>}
      {!technical && <><dt>{t('plugins.network')}</dt><dd>{m.permissions.endpoint || serviceNames(pkg) || m.paid || m.forwarding
        ? <ServiceRisk pkg={pkg} /> : m.requires.includes('ai.chat') ? t('plugins.chat_transfer') : none}</dd></>}
      {settings && m.settings.length > 0 && <><dt>{t('plugins.settings')}</dt>
        <dd>{m.settings.map(s => <div key={s.id}>{title(s, i18n.language)} · {fixedLabel(s, settings[s.id] ?? s.default, i18n.language) || t('plugins.choose')}</div>)}</dd></>}
    </dl>
    <dl className="plugin-facts plugin-metadata" aria-label={t('plugins.plugin_details')}>
      <dt>{t('plugins.publisher')}</dt><dd>{m.publisher || none}</dd>
      <dt>{t('plugins.plugin_id')}</dt><dd>{m.id} · API v{m.api}</dd>
      {capabilities.length > 0 && <><dt>{t('plugins.capabilities')}</dt><dd>{capabilities.join(', ')}</dd></>}
      <dt>SHA-256</dt><dd className="plugin-digest">{pkg.digest}</dd>
    </dl>
  </div>;
}

export const mib = (size: number) => (size / 1048576).toFixed(1) + ' MiB';

export function Paused({ reason }: { reason: string }) {
  const { t } = useTranslation();
  if (reason === 'Bundle') return <span className="plugin-paused">{t('plugins.bundle_error')}</span>;
  const key = reason === 'InvalidPackage' ? 'invalid_package' : reason.toLowerCase();
  return <span className="plugin-paused">{t('plugins.paused')} · {t(`plugins.pause_${key}`, { defaultValue: reason })}</span>;
}

export function runtimeFailure(r: Snapshot['runtime']) {
  return r.state === 'failed' ? r.error || 'download' : undefined;
}

export function Runtime({ runtime: r, compact = false, error }: {
  runtime: Snapshot['runtime']; compact?: boolean; error?: string;
}) {
  const { t } = useTranslation();
  const progress = r.state === 'preparing' && <div className="plugin-progress">
    <progress aria-label={t('plugins.preparing')} value={r.downloaded} max={r.bytes} />
    {mib(r.downloaded)} / {mib(r.bytes)}
  </div>;
  const failure = error || runtimeFailure(r);
  const alert = failure && <div role="alert">{t(`plugins.runtime_${failure}`, { defaultValue: t('plugins.runtime_failed') })} · {failure}</div>;
  if (compact) return error ? alert : progress;
  if (r.state === 'unsupported') return <div className="plugin-note">{t('plugins.unsupported')} · {r.target}</div>;
  const target = r.target === 'windows-x86_64' ? 'Windows x64' : r.target;
  return <div className="plugin-note">
    <div>Bun {r.version} · {target}
      {r.disk > 0 && <> · {t('plugins.disk')} {mib(r.disk)}</>}
      {r.state !== 'ready' && !progress && r.bytes > 0 && <> · {t('plugins.download')} {mib(r.bytes)}</>}
    </div>
    {progress || <div>{t(r.state === 'ready' ? 'plugins.shared' : 'plugins.runtime')}</div>}
    {alert}
  </div>;
}
