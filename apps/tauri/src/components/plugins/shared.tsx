import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { observePlugins, pluginAction, type Named, type Package, type Snapshot } from '../../services/api/plugins';
import './plugins.css';

export function useSnapshot() {
  const [snapshot, set] = useState<Snapshot>();
  const [failed, fail] = useState(false);
  const latest = useRef(0);
  const refresh = useCallback(async () => {
    const request = ++latest.current;
    try {
      const next = await pluginAction<Snapshot>({ action: 'snapshot' });
      set(current => !current || next.revision >= current.revision ? next : current);
      if (request === latest.current) fail(false);
    } catch {
      if (request === latest.current) fail(true);
    }
  }, []);
  useEffect(() => {
    let active = true;
    const listener = observePlugins(refresh).catch(() => undefined);
    void listener.then(() => { if (active) void refresh(); });
    return () => { active = false; void listener.then(stop => stop?.()); };
  }, [refresh]);
  return { snapshot, failed, refresh };
}

// A new request gets a fresh owner even when the plugin and command are unchanged.
export function useRequest() {
  const owner = useRef('');
  const cancellable = useRef(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [runtimeError, setRuntimeError] = useState('');
  const cancel = useCallback(() => {
    const request = owner.current;
    owner.current = '';
    if (request && cancellable.current) void pluginAction({ action: 'cancel', request }).catch(() => {});
    setBusy(false);
    setError('');
    setRuntimeError('');
  }, []);
  useEffect(() => {
    const changed = () => { if (cancellable.current) cancel(); };
    window.addEventListener('yezi:oauth-changed', changed);
    return () => { window.removeEventListener('yezi:oauth-changed', changed); cancel(); };
  }, [cancel]);

  function perform<T>(job: (request: string) => Promise<T>, done: (result: T) => void,
    options: { request?: string; retain?: boolean; cancellable?: boolean; runtime?: boolean } = {}) {
    if (busy || options.request === '') return;
    const request = options.request ?? crypto.randomUUID();
    cancellable.current = options.cancellable ?? true;
    owner.current = request;
    setBusy(true);
    setError('');
    setRuntimeError('');
    void job(request).then(value => {
      if (owner.current === request) done(value);
    }).catch(reason => {
      if (owner.current !== request) return;
      const report = options.runtime ? setRuntimeError : setError;
      report(typeof reason === 'string' ? reason : 'error');
    }).finally(() => {
      if (owner.current === request) {
        if (!options.retain) owner.current = '';
        setBusy(false);
      }
    });
  }
  return { busy, error, runtimeError, cancel, perform, owner, canCancel: busy && cancellable.current };
}

export function PluginError({ error }: { error: string }) {
  const { t } = useTranslation();
  const help = ['stale', 'expired', 'cancelled'].includes(error) ? t('plugins.expired')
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

export function Disclosure({ pkg, settings }: { pkg: Package; settings?: Record<string, string> }) {
  const { t, i18n } = useTranslation();
  const m = pkg.manifest;
  const none = t('plugins.none');
  return <div className="plugin-disclosure">
    <strong>{name(pkg, i18n.language)} · {m.version} · {t(`plugins.${pkg.source}`)}</strong>
    <div>{m.id} · {t('plugins.publisher')} · {m.publisher || none}</div>
    <div>{t('plugins.commands')} · {m.commands.map(c => title(c, i18n.language)).join(', ')}</div>
    <div>{t('plugins.access')} · {m.permissions.content.map(k => t(`plugins.${k}`)).join(', ')}</div>
    <div>{t('plugins.purpose')} · {m.purpose || none}</div>
    <div>{t('plugins.network')} · {m.permissions.network.join(', ') || none}</div>
    {m.forwarding && <strong>{t('plugins.forward')}</strong>}
    {m.paid && <strong>{t('plugins.paid')}</strong>}
    {m.settings.map(s => <div key={s.id}>{title(s, i18n.language)} · {settings?.[s.id] ?? s.default} {s.options.join(' / ')}</div>)}
    <small>SHA-256 · {pkg.digest}</small>
  </div>;
}

export const mib = (size: number) => (size / 1048576).toFixed(1) + ' MiB';

export function Paused({ reason }: { reason: string }) {
  const { t } = useTranslation();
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
