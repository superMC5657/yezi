import { useCallback, useContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Account } from './useAccount';
import { useDocumentEffect } from './useDocumentEffect';
import { ChevronDown, ChevronUp, RefreshCw, RotateCcw, X, Zap } from 'lucide-react';
import { SettingsIconButton, SettingsRow } from '../../tauri/src/components/SettingsRow';
import { CMD, tauriInvoke } from './commands';
import { shared, t } from './i18n';
import './network.css';

interface Quota {
  host: string;
  resource: 'core' | 'search' | 'graphql';
  rate_limit_remaining: number | null;
  rate_limit_limit: number | null;
  rate_limit_reset: number | null;
}

interface Network {
  active_mirror: string;
  generation: string;
  proxy?: 'direct' | 'system' | 'unavailable';
  quotas: Quota[] | null;
}

interface Test {
  generation: string;
  success: boolean;
  latency_ms: number;
}

const change = 'yezi://network-changed';

function Quotas({ rows }: { rows: Quota[] }) {
  const isGithub = (row: Quota) => ['github.com', 'api.github.com'].includes(row.host);
  const resources = { core: 'REST Core', search: 'REST Search', graphql: 'GraphQL' };
  const unknown = t('未知', 'Unknown');
  function line(label: string, row?: Quota) {
    const reset = row?.rate_limit_reset;
    const when = reset ? new Date(reset * 1000) : undefined;
    const valid = when && Number.isFinite(when.getTime());
    return <div key={label} className="quota-line">
      <span>{label}</span>
      <span>{shared('settings', 'quota_remaining')
        .replace('{{remaining}}', row?.rate_limit_remaining?.toString() ?? unknown)
        .replace('{{limit}}', row?.rate_limit_limit?.toString() ?? unknown)}</span>
      <span>{t('重置', 'Reset')} {valid ? when.toLocaleString(t('zh-CN', 'en-US')) : unknown}</span>
    </div>;
  }
  return <>
    {Object.entries(resources).map(([resource, label]) => line('GitHub · ' + label,
      rows.find(row => isGithub(row) && row.resource === resource)))}
    {rows.filter(row => !isGithub(row)).map(row => line(
      row.resource === 'core' ? row.host : row.host + ' · ' + resources[row.resource], row))}
  </>;
}

export function NetworkSettings({ systemProxy, onReady }: { systemProxy: boolean; onReady?: (ready: boolean) => void }) {
  const [data, setData] = useState<Network>();
  const [failed, setFailed] = useState(false);
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState<string>();
  const [saving, setSaving] = useState(false);
  const [feedback, setFeedback] = useState<'invalid' | 'save' | 'test' | 'saved' | number>();
  const [testing, setTesting] = useState(false);
  const measurement = useRef(0);
  const editGeneration = useRef(0);
  const read = useRef(0);
  const current = useRef<Network>(undefined);
  const committed = useRef(0);
  const generation = useContext(Account)?.snapshot?.generation;
  const owner = useRef(generation);

  const cancelTest = useCallback(() => {
    measurement.current++;
    setTesting(false);
    setFeedback(last => typeof last === 'number' || last === 'test' ? undefined : last);
  }, []);

  const load = useCallback(async (recheck = false) => {
    const request = ++read.current;
    const revision = committed.current;
    try {
      const response = await tauriInvoke<Network>(CMD.networkSettings, 5_000, recheck ? { recheck } : undefined);
      if (request !== read.current) return;
      if (!response) throw Error('unavailable');
      const previous = current.current;
      const result = revision !== committed.current && previous
        ? { ...response, active_mirror: previous.active_mirror } : response;
      if (previous?.generation !== result.generation || previous?.active_mirror !== result.active_mirror) cancelTest();
      current.current = result;
      setData(result);
      setFailed(false);
    } catch {
      if (request === read.current) {
        cancelTest();
        setFailed(true);
      }
    }
  }, [cancelTest]);

  useDocumentEffect(() => {
    const changed = () => void load();
    function reconnect() {
      cancelTest();
      void load();
    }
    const resume = () => { if (!document.hidden) void load(); };
    function imported() {
      editGeneration.current++;
      setDraft(undefined);
      setFeedback(undefined);
      setSaving(false);
      reconnect();
    }
    window.addEventListener('yezi://settings-changed', imported);
    window.addEventListener(change, changed);
    window.addEventListener('online', reconnect);
    window.addEventListener('offline', reconnect);
    document.addEventListener('visibilitychange', resume);
    setSaving(false);
    reconnect();
    return () => {
      read.current++;
      editGeneration.current++;
      measurement.current++;
      window.removeEventListener('yezi://settings-changed', imported);
      window.removeEventListener(change, changed);
      window.removeEventListener('online', reconnect);
      window.removeEventListener('offline', reconnect);
      document.removeEventListener('visibilitychange', resume);
    };
  }, [load, cancelTest]);

  // Keep mirror edits intact while retiring the outgoing account's quota.
  useLayoutEffect(() => {
    if (owner.current === generation) return;
    owner.current = generation;
    if (current.current) {
      current.current = { ...current.current, quotas: null };
      setData(current.current);
    }
    void load();
  }, [generation, load]);

  useEffect(() => {
    if (feedback !== 'saved') return;
    const timer = window.setTimeout(() => setFeedback(undefined), 4000);
    return () => window.clearTimeout(timer);
  }, [feedback]);

  const ready = !!data || failed;
  useEffect(() => { onReady?.(ready); }, [onReady, ready]);

  const proxy = t('系统代理', 'System proxy');
  const retry = <SettingsIconButton label={t('重读网络设置', 'Reload network settings')} onClick={() => load(systemProxy)}>
    <RefreshCw aria-hidden="true" />
  </SettingsIconButton>;
  if (!data || failed) {
    return <SettingsRow title={shared('settings', 'proxy_title')} status={failed && <span className="settings-row-note" role="alert">
      {t('无法读取网络设置', 'Could not load network settings')}
    </span>}>{failed ? retry : <RotateCcw className="icon-spin" aria-hidden="true" />}</SettingsRow>;
  }

  const saved = data.active_mirror === 'direct' ? '' : data.active_mirror;
  const input = draft ?? saved;
  function edit(next: string) {
    cancelTest();
    setFeedback(undefined);
    setDraft(next === saved ? undefined : next);
  }

  async function save() {
    const generation = ++editGeneration.current;
    cancelTest();
    setSaving(true);
    setFeedback(undefined);
    try {
      const value = await tauriInvoke<string>(CMD.switchMirror, null, { mirrorId: input });
      if (generation !== editGeneration.current) return;
      committed.current++;
      current.current = { ...current.current!, active_mirror: value };
      setData(current.current);
      setDraft(undefined);
      setFeedback('saved');
    } catch (error) {
      if (generation === editGeneration.current) setFeedback(error === 'invalid_mirror' ? 'invalid' : 'save');
    } finally {
      if (generation === editGeneration.current) setSaving(false);
    }
  }

  async function test() {
    const id = ++measurement.current;
    setTesting(true);
    setFeedback(undefined);
    try {
      const response = await tauriInvoke<Test>(CMD.testProxy, 30_000, { proxyUrl: input });
      if (id !== measurement.current || response.generation !== current.current?.generation) return;
      setFeedback(response.success ? response.latency_ms : 'test');
    } catch (error) {
      if (id !== measurement.current || error === 'session_changed') return;
      setFeedback(error === 'invalid_mirror' ? 'invalid' : 'test');
    } finally {
      if (id === measurement.current) setTesting(false);
    }
  }

  const mirror = shared('settings', 'proxy_title');
  const direct = t('直连', 'Direct');
  const MirrorChevron = editing ? ChevronUp : ChevronDown;
  const quota = shared('settings', 'quota_title');
  const slow = typeof feedback === 'number' && feedback >= 400;
  const Chevron = open ? ChevronUp : ChevronDown;
  return <>
    {systemProxy && <SettingsRow title={proxy}>
      <span className="settings-row-note" role="status">
        {data.proxy === 'system' ? t('已启用', 'Enabled') : data.proxy === 'direct' ? t('未配置', 'None')
          : t('无法解析，已回退直连', 'Unavailable. Using a direct connection.')}
      </span>
      {data.proxy === 'unavailable' && <SettingsIconButton label={t('重读系统代理', 'Reload system proxy')} onClick={() => load(true)}>
        <RefreshCw aria-hidden="true" />
      </SettingsIconButton>}
    </SettingsRow>}
    <SettingsRow title={mirror} status={!editing && saved && <span className="settings-row-note">{saved}</span>}
      details={editing && <>
      <div className="settings-field mirror-field">
        <input type="text" inputMode="url" className="settings-input" aria-label={mirror} value={input}
          autoCorrect="off" autoCapitalize="off" autoComplete="off" spellCheck={false} disabled={saving}
          placeholder={systemProxy ? t('直连 · 跟随系统代理', 'Direct · System proxy') : direct}
          onChange={event => edit(event.target.value)} />
        {input && <SettingsIconButton label={t('不使用镜像', 'Clear download mirror')}
          disabled={saving} onClick={() => edit('')}><X aria-hidden="true" /></SettingsIconButton>}
        <SettingsIconButton label={shared('settings', testing ? 'testing_speed' : 'test_speed')}
          disabled={testing || saving} onClick={test}>
          {testing ? <RotateCcw className="icon-spin" /> : <Zap aria-hidden="true" />}
        </SettingsIconButton>
      </div>
      {typeof feedback === 'number' && <span role="status" className="settings-row-note"
        style={{ color: slow ? 'var(--status-warning)' : 'var(--status-success)' }}>
        {feedback} ms · {shared('settings', slow ? 'test_latency_slow' : 'test_latency_ok')}
      </span>}
      {feedback === 'saved' && <span className="settings-row-note" role="status">{shared('settings', 'proxy_saved')}</span>}
      {feedback === 'invalid' && <span className="settings-row-note" role="alert">
        {t('请输入不含凭据的 HTTPS 域名，或留空直连。', 'Use an HTTPS domain without credentials, or leave blank for direct downloads.')}
      </span>}
      {feedback === 'save' && <span className="settings-row-note" role="alert">
        {t('镜像未保存，请重试。', 'Could not save the mirror. Try again.')}
      </span>}
      {feedback === 'test' && <span className="settings-row-note" role="alert">{shared('settings', 'test_latency_timeout')}</span>}
      {draft !== undefined && <div className="settings-row-actions">
        <button type="button" className="btn-fluent btn-ghost" disabled={saving} onClick={() => edit(saved)}>
          {shared('common', 'cancel')}
        </button>
        <button type="button" className="btn-fluent btn-primary" disabled={saving || input.trim() === saved} onClick={save}>
          {shared('settings', 'save_proxy')}
        </button>
      </div>}
    </>}>
      {!editing && !saved && <span className="settings-row-note">{direct}</span>}
      <SettingsIconButton label={shared('common', editing ? 'collapse' : 'expand') + ' ' + mirror}
        aria-expanded={editing} disabled={saving} onClick={() => {
          if (editing) edit(saved);
          setEditing(!editing);
        }}><MirrorChevron aria-hidden="true" /></SettingsIconButton>
    </SettingsRow>
    <SettingsRow title={quota} details={open && (data.quotas ? <Quotas rows={data.quotas} />
      : <span role="alert" className="settings-row-note">{t('无法读取配额', 'Could not load quotas')}</span>)}>
      {open && !data.quotas && retry}
      <SettingsIconButton label={shared('common', open ? 'collapse' : 'expand') + ' ' + quota}
        aria-expanded={open} onClick={() => setOpen(!open)}><Chevron aria-hidden="true" /></SettingsIconButton>
    </SettingsRow>
  </>;
}
