import { useRef, useState } from 'react';
import { useDocumentEffect } from './useDocumentEffect';
import { ChevronDown, ChevronUp, FileJson, RefreshCw, X } from 'lucide-react';
import { SettingsIconButton, SettingsRow } from '../../tauri/src/components/SettingsRow';
import { catalogSourcesApi as api, type CatalogList, type SyncReport } from './catalogSourcesApi';
import { shared, t } from './i18n';
import { commands } from './commands';
import type { useStartup } from './useStartup';

type Startup = ReturnType<typeof useStartup>;
type Row = { id: number; value: string; document: boolean };
type ErrorCode = 'load' | 'save' | 'pick' | 'stale' | 'duplicate';

const isDocument = (value: string) => value.startsWith('document:');

function errorText(error: ErrorCode) {
  switch (error) {
    case 'load': return shared('settings', 'catalog_load_failed');
    case 'save': return shared('settings', 'catalog_save_failed');
    case 'duplicate': return shared('settings', 'catalog_duplicate');
    case 'stale': return t('额外源已更改，请核对后重试。', 'The sources changed. Check the list and try again.');
    case 'pick': return t('无法读取文档，请重新选择。', 'Document unavailable. Pick it again.');
  }
}

function Result({ report, sources, documents }: { report: SyncReport; sources: string[]; documents: boolean }) {
  const failures = report.failures.map(({ index, reason }) => {
    const label = index === 0 ? shared('settings', 'catalog_failure_primary')
      : shared('settings', 'catalog_failure_row').replace('{{index}}', String(index));
    const message = reason === 'address' && isDocument(sources[index - 1] ?? '')
      ? documents
        ? t('无法读取文档。请重新选择文件以恢复授权。', 'Document unavailable. Pick the file again to renew access.')
        : t('此设备无法读取本地文档', 'Documents unavailable on this device')
      : shared('settings', `catalog_failure_${reason}`);
    return <div key={index} role="alert">{label} · {message}</div>;
  });
  return <div className="settings-row-note" role="status">
    {report.documents_only && t('离线，仅同步本地文档。', 'Offline. Only local documents were checked. ')}
    {report.all_failed ? shared('settings', 'catalog_sync_failed')
      : shared('settings', failures.length ? 'catalog_partial' : 'catalog_synced')
        .replace('{{failed}}', String(failures.length)).replace('{{count}}', String(report.count))}
    {failures}
    {report.graduated.length > 0 && shared('settings', 'catalog_graduated').replace('{{apps}}', report.graduated.join(t('、', ', ')))}
  </div>;
}

function row(value: string, id: number): Row {
  return { id, value, document: isDocument(value) };
}

export function CatalogSources({ startup }: { startup: Startup }) {
  const [open, setOpen] = useState(false);
  const [list, setList] = useState<CatalogList>();
  const [draft, setDraft] = useState<Row[]>();
  const [confirm, setConfirm] = useState(false);
  const [error, setError] = useState<ErrorCode>();
  const [saving, setSaving] = useState(false);
  const [picking, setPicking] = useState(false);
  const [offlineSaved, setOfflineSaved] = useState(false);
  const readId = useRef(0);
  const nextId = useRef(-1);
  const activeRevision = useRef<number>(undefined);
  const action = useRef(0);
  const ready = !!startup.snapshot;
  const documents = !!startup.snapshot?.capabilities?.documents;
  const busy = saving || picking || startup.refresh === 'pending';
  const sources = list?.sources;
  const rows = draft ?? sources?.map(row) ?? [];
  const values = rows.map(item => item.value.trim());
  const invalid = values.includes('') ? shared('settings', 'catalog_blank')
    : new Set(values).size !== values.length ? shared('settings', 'catalog_duplicate')
    : rows.some(item => !item.document && !/^https?:\/\//i.test(item.value.trim()))
      ? documents
        ? t('请填写 HTTP 或 HTTPS 地址。本地清单请使用文档选择器。', 'Enter an HTTP or HTTPS URL, or pick a local document.')
        : t('请填写 HTTP 或 HTTPS 地址。', 'Enter an HTTP or HTTPS URL.')
      : '';
  const dirty = !!sources && (sources.length !== values.length || sources.some((value, index) => values[index] !== value));
  const local = documents && sources?.some(isDocument);

  function replace(next: CatalogList) {
    activeRevision.current = next.revision;
    setList(next);
    setDraft(undefined);
    setError(undefined);
    setConfirm(false);
  }

  async function load() {
    const id = ++readId.current;
    try {
      const next = await api.list();
      if (id !== readId.current || next.revision === activeRevision.current) return;
      replace(next);
    } catch {
      if (id === readId.current) {
        activeRevision.current = undefined;
        setList(undefined);
        setError('load');
      }
    }
  }

  useDocumentEffect(() => {
    if (!ready) return () => {};
    function imported() {
      action.current++;
      setPicking(false);
      setSaving(false);
      setOfflineSaved(false);
      edit();
      void load();
    }
    setPicking(false);
    setSaving(false);
    const unsubscribe = commands.listenCatalog(load);
    void load();
    window.addEventListener('yezi://settings-changed', imported);
    return () => {
      readId.current++;
      action.current++;
      unsubscribe();
      window.removeEventListener('yezi://settings-changed', imported);
    };
  }, [ready, documents]);

  function edit(next?: Row[]) {
    setError(undefined);
    setOfflineSaved(false);
    setConfirm(false);
    setDraft(next);
  }

  async function actionFailed(id: number, reason: unknown, fallback: 'save' | 'pick') {
    if (id !== action.current) return;
    if (reason !== 'sources_changed') {
      setError(reason === 'document_unavailable' ? 'pick' : fallback);
      return;
    }
    await load();
    if (id === action.current && activeRevision.current !== undefined) setError('stale');
  }

  async function pick(original?: Row) {
    if (!documents || busy) return;
    const id = ++action.current;
    setPicking(true);
    setError(undefined);
    try {
      const key = await api.pick();
      if (!key || id !== action.current || activeRevision.current !== list?.revision) return;
      const replacement = row(key, nextId.current--);
      if (original) {
        if (original.value === key && !draft) {
          await startup.sync();
        } else {
          edit(rows.map(item => item.id === original.id ? replacement : item));
        }
      } else if (values.includes(key)) {
        setError('duplicate');
      } else {
        edit([...rows, replacement]);
      }
    } catch (reason) {
      await actionFailed(id, reason, 'pick');
    } finally {
      if (id === action.current) setPicking(false);
    }
  }

  async function save() {
    if (!list || busy || (sources && (!dirty || invalid))) return;
    if (sources && !confirm && values.some(value => !sources.includes(value))) {
      setConfirm(true);
      return;
    }
    const id = ++action.current;
    setSaving(true);
    setError(undefined);
    try {
      const saved = await api.save(list.revision, values, confirm);
      if (id !== action.current) return;
      readId.current++;
      replace(saved);
      setOfflineSaved(!startup.afterSave(saved.revision, documents && !!saved.sources?.some(isDocument)));
    } catch (reason) {
      await actionFailed(id, reason, 'save');
    } finally {
      if (id === action.current) setSaving(false);
    }
  }

  const Chevron = open ? ChevronUp : ChevronDown;
  const syncLabel = shared('settings', startup.refresh === 'pending' ? 'catalog_syncing' : 'catalog_sync_now');
  return <SettingsRow title={shared('settings', 'catalog_sync_title')} count={rows.length}
    status={startup.refresh === 'pending' ? <span className="settings-row-note" role="status">{syncLabel}</span>
      : !open && startup.refresh === 'failed' && <span className="settings-row-note">{shared('settings', 'catalog_sync_failed')}</span>}
    details={open && <>
      {error && <div role="alert">{errorText(error)}</div>}
      {!list && error === 'load' && <button className="btn-fluent btn-fill" onClick={load}>{shared('categories', 'retry')}</button>}
      {list && <span className="settings-row-note">
        {list.primary === 'disabled' ? t('主清单已关闭', 'Primary catalog disabled')
          : list.primary === 'custom' ? t('自定义主清单', 'Custom primary catalog')
            : t('官方源 · 内置种子可离线浏览', 'Official source · Bundled catalog available offline')}
      </span>}
      {sources === null && <>
        <span role="alert">{shared('settings', 'catalog_corrupt')}</span>
        <button className="btn-fluent btn-fill" disabled={busy} onClick={save}>{shared('settings', 'catalog_recover')}</button>
      </>}
      {sources && <>
        {rows.map((item, index) => {
          const number = String(index + 1);
          const label = shared('settings', 'catalog_address').replace('{{index}}', number);
          return <div className="settings-input-group" key={item.id}>
            {item.document ? documents
              ? <button className="btn-fluent btn-ghost document-choice" disabled={busy}
                  aria-label={t(`重新选择文档 ${number}`, `Replace document ${number}`)} onClick={() => pick(item)}>
                  <FileJson aria-hidden="true" /><span>{t('本地文档', 'Document')} {number}</span>
                </button>
              : <span className="settings-row-note">{t('此设备无法读取本地文档', 'Documents unavailable on this device')}</span>
              : <input className="settings-input" inputMode="url" autoCapitalize="off" autoComplete="off"
              spellCheck={false} aria-label={label} placeholder="https://…/catalog.json" disabled={busy}
              autoFocus={item.id < 0 && !item.value} value={item.value} onChange={event => {
                edit(rows.map(other => item.id === other.id ? { ...other, value: event.target.value } : other));
              }} />}
            <SettingsIconButton label={shared('settings', 'catalog_remove_source').replace('{{index}}', number)}
              disabled={busy} onClick={() => edit(rows.filter(other => other.id !== item.id))}><X aria-hidden="true" /></SettingsIconButton>
          </div>;
        })}
        {invalid && <div role="alert">{invalid}</div>}
        <div className="settings-actions">
          <button className="btn-fluent btn-fill" disabled={busy} onClick={() => edit([...rows, row('', nextId.current--)])}>
            {shared('settings', 'catalog_add_source')}
          </button>
          {documents && <button className="btn-fluent btn-fill" disabled={busy} onClick={() => pick()}>
            {t('选择文档', 'Pick document')}
          </button>}
        </div>
        {confirm && <div role="status">{shared('settings', 'catalog_warn_custom')}</div>}
        {draft && <div className="settings-row-actions">
          <button className="btn-fluent btn-ghost" disabled={busy} onClick={() => edit()}>{shared('common', 'cancel')}</button>
          <button className="btn-fluent btn-primary" disabled={busy || !dirty || !!invalid} onClick={save}>
            {shared('settings', saving ? 'catalog_saving' : confirm ? 'catalog_confirm_save' : 'catalog_save_btn')}
          </button>
        </div>}
        {!draft && startup.offline && !local && <span className="settings-row-note" role="status">
          {offlineSaved && shared('settings', 'catalog_saved')}{t('联网后可同步远程清单。', 'Connect to sync remote catalogs.')}
        </span>}
        {!draft && (!startup.offline || local) && !busy && (startup.report && startup.report.source_revision === list?.revision
          ? <Result report={startup.report} sources={sources} documents={documents} />
          : startup.refresh === 'failed' && <div role="alert">{shared('settings', 'catalog_sync_failed')}</div>)}
      </>}
    </>}>
    <SettingsIconButton label={syncLabel} disabled={!sources || busy || dirty || (startup.offline && !local)}
      onClick={() => { setOpen(true); void startup.sync(); }}>
      <RefreshCw aria-hidden="true" className={startup.refresh === 'pending' ? 'icon-spin' : ''} />
    </SettingsIconButton>
    <SettingsIconButton label={shared('common', open ? 'collapse' : 'expand') + t('', ' ') + shared('settings', 'catalog_sync_title')}
      aria-expanded={open} onClick={() => setOpen(!open)}><Chevron aria-hidden="true" /></SettingsIconButton>
  </SettingsRow>;
}
