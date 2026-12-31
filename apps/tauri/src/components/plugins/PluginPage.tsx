import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import { CodeXml, Plus, Puzzle, ShieldAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { Snapshot } from '../../services/api/plugins';
import { CountLabel } from '../CountBadge';
import { EmptyState } from '../EmptyState';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';
import { PageHeader } from '../PageHeader';
import { SearchBox } from '../SearchBox';
import { SegmentedControl } from '../SegmentedControl';
import { SettingsIconButton } from '../SettingsRow';
import { PluginDetail } from './Detail';
import { Discovery, type Filter } from './Discovery';
import { entryOf, providesChat } from './entry';
import { MarketStatus, Transfers } from './Market';
import { PluginRow } from './PluginRow';
import { ReviewDialog } from './ReviewDialog';
import { RuntimePanel } from './RuntimePanel';
import { PluginError, title } from './shared';
import { ToolsDialog } from './ToolsDialog';
import { useLibrary } from './useLibrary';
import { usePluginSearch } from './usePluginSearch';

type Tab = keyof Snapshot['shelves'];
const btn = 'btn-fluent btn-secondary btn-compact';

/** Plugins as a page of the main window: three tabs, and a detail page that returns to where it was opened. */
export function PluginPage() {
  const { t } = useTranslation();
  const [tab, setTab] = useState<Tab>('builtin');
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<Filter>('all');
  const [selected, select] = useState('');
  const [tools, showTools] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const origin = useRef<{ id: string; top: number }>(undefined);
  const scroller = () => root.current?.closest('.content-area');

  const open = useCallback((id: string) => {
    if (!origin.current) origin.current = { id, top: scroller()?.scrollTop ?? 0 };
    select(id);
  }, []);
  const library = useLibrary(open);
  const { snapshot, settle } = library;
  const found = usePluginSearch(snapshot, tab === 'builtin' ? '' : query);
  function navigate(id: string) {
    settle();
    open(id);
  }
  function back() {
    settle();
    select('');
  }
  useLayoutEffect(() => {
    const area = scroller();
    if (selected) {
      if (area) area.scrollTop = 0;
      return;
    }
    const from = origin.current;
    origin.current = undefined;
    if (!from) return;
    if (area) area.scrollTop = from.top;
    const opener = [...root.current?.querySelectorAll<HTMLElement>('[data-plugin]') ?? []].find(el => el.dataset.plugin === from.id);
    opener?.focus({ preventScroll: true });
  }, [selected]);
  const known = !!snapshot && !!selected && !!entryOf(snapshot, selected).pkg;
  useLayoutEffect(() => { if (selected && snapshot && !known) select(''); }, [known, selected, snapshot]);

  function connect() {
    if (snapshot?.connect) navigate(snapshot.connect);
  }
  function go(next: Tab) {
    settle();
    setQuery('');
    setTab(next);
  }
  const pageError = library.errorOf('');
  const alerts = <>
    {snapshot?.bundle_error && <span className="plugin-paused" role="alert">{t('plugins.bundle_error')}</span>}
    {snapshot?.storage_error && <span className="plugin-paused" role="alert">{t('plugins.storage_error')}</span>}
    {library.failed && <div className="plugin-actions"><span role="alert">{t('plugins.market_search_error')}</span>
      <button className={btn} onClick={library.refresh}>{t('plugins.retry')}</button></div>}
    {pageError && <PluginError {...pageError} />}
    {snapshot && Object.keys(snapshot.market.downloads).length > 0 &&
      <Transfers market={snapshot.market} cancel={library.cancelDownload} />}
  </>;
  return <div className="plugin-page" ref={root}>
    {snapshot && known ? <>
      {alerts}
      <PluginDetail id={selected} snapshot={snapshot} library={library} back={back} connect={connect} />
    </> : <>
      <PageHeader title={t('plugins.title')} actions={snapshot && <>
        <Tabs snapshot={snapshot} tab={tab} go={go} />
        {snapshot.development && <SettingsIconButton label={t('plugins.tools')} onClick={() => showTools(true)}>
          <CodeXml aria-hidden /></SettingsIconButton>}
      </>} />
      {alerts}
      {snapshot && <Library {...{ snapshot, library, found, tab, query, filter, setFilter, connect, go }} open={navigate} search={setQuery}
        diagnose={() => showTools(true)} />}
      {!snapshot && !library.failed && <span className="plugin-note" role="status">{t('plugins.busy')}</span>}
    </>}
    {tools && snapshot && <ToolsDialog snapshot={snapshot} busy={library.busy}
      load={() => { showTools(false); library.pick(true); }} close={() => showTools(false)} />}
    <ReviewDialog library={library} />
  </div>;
}

function Tabs({ snapshot: { shelves, updates }, tab, go }: { snapshot: Snapshot; tab: Tab; go: (tab: Tab) => void }) {
  const { t } = useTranslation();
  const dot = (shelf: Tab) => shelves[shelf].some(id => updates.includes(id))
    && <i className="plugin-dot" role="img" aria-label={t('plugins.has_updates')} title={t('plugins.has_updates')} />;
  return <SegmentedControl<Tab> size="compact" ariaLabel={t('plugins.title')} value={tab} onChange={go} options={[
    { value: 'builtin', label: <>{t('plugins.builtin')}{dot('builtin')}</> },
    { value: 'discover', label: t('plugins.discover') },
    { value: 'installed', label: <>
      <CountLabel label={t('plugins.installed')} count={shelves.installed.length} active={tab === 'installed'} />{dot('installed')}</> },
  ]} />;
}

function Library({ snapshot, library, found: { result, loading }, tab, query, filter, setFilter, search, go, open, connect, diagnose }: {
  snapshot: Snapshot; library: ReturnType<typeof useLibrary>; found: ReturnType<typeof usePluginSearch>; tab: Tab; query: string;
  filter: Filter; setFilter: (filter: Filter) => void;
  search: (value: string) => void; go: (tab: Tab) => void; open: (id: string) => void; connect: () => void; diagnose: () => void;
}) {
  const { t } = useTranslation();
  const { shelves, market, runtime: { state } } = snapshot;
  const [samples, showSamples] = useState(false);
  const opened = market.state !== 'unconfigured';
  const searchable = tab !== 'builtin' && shelves[tab].length > 0;
  // A failed runtime stops every plugin, so it moves above the list and stays there while it is being repaired.
  const [raised, raise] = useState(state === 'failed');
  if (state !== 'preparing' && raised !== (state === 'failed')) raise(!raised);
  const rows = (ids: string[]) => <div className="card-grid card-grid-wide">{ids.map(id =>
    <PluginRow key={id} {...{ id, snapshot, library, open, connect }} />)}</div>;
  const install = (primary = false) => <button className={primary ? 'btn-fluent btn-primary' : btn} disabled={library.busy}
    onClick={() => snapshot.sample_files?.length ? showSamples(true) : library.pick(false)}><Plus aria-hidden />{t('plugins.preview')}</button>;
  const trust = <p className="plugin-foot"><ShieldAlert size={14} strokeWidth={1.6} aria-hidden />{t('plugins.trust_footer')}</p>;
  const runtime = <RuntimePanel key={String(raised)} raised={raised} library={library} runtime={snapshot.runtime}
    diagnostics={!snapshot.development && snapshot.diagnostics.length ? diagnose : undefined} />;
  const chat = shelves.builtin.filter(id => providesChat(entryOf(snapshot, id).pkg));
  const features = shelves.builtin.filter(id => !chat.includes(id));
  const found = result ? result.shelves[tab].filter(id => shelves[tab].includes(id)) : [];
  return <>
    {raised && tab !== 'discover' && runtime}
    {searchable && <div className="plugin-toolbar">
      <SearchBox query={query} onChange={search} placeholder={t('plugins.market_search')} clearLabel={t('plugins.market_clear')} />
      {install()}
    </div>}
    {tab === 'builtin' && <>
      {features.length > 0 && <section className="plugin-section"><h3>{t('plugins.group_features')}</h3>{rows(features)}</section>}
      {chat.length > 0 && <section className="plugin-section"><h3>{t('plugins.group_ai')}<small>{t('plugins.group_ai_hint')}</small></h3>{rows(chat)}</section>}
      {!raised && runtime}
    </>}
    {tab === 'discover' && <>
      <MarketStatus market={market} busy={library.busy} reload={library.refresh} />
      {!shelves.discover.length ? <EmptyState icon={<Puzzle size={40} strokeWidth={1.5} />}
        title={opened ? t('plugins.market_empty') : t('plugins.market_closed')}
        description={opened ? undefined : t('plugins.market_closed_hint')} action={install()} />
        : <><Results loading={loading} result={result}>{shown => <Discovery result={shown} {...{ library, open, filter, setFilter }} />}</Results>{trust}</>}
    </>}
    {tab === 'installed' && <>
      {!shelves.installed.length ? <EmptyState icon={<Puzzle size={40} strokeWidth={1.5} />} title={t('plugins.empty')}
        description={t('plugins.empty_hint')} action={opened
          ? <button className="btn-fluent btn-primary" onClick={() => go('discover')}>{t('plugins.go_discover')}</button> : install(true)} />
        : <><Results loading={loading} result={result}>{() => found.length ? rows(found)
          : <div className="plugin-empty" role="status">{t('plugins.market_empty')}</div>}</Results>{trust}</>}
      {!raised && runtime}
    </>}
    {samples && <Samples files={snapshot.sample_files ?? []} close={() => showSamples(false)}
      pick={id => { showSamples(false); library.pick(false, id); }} />}
  </>;
}

function Results({ loading, result, children }: { loading: boolean; result?: Snapshot; children: (result: Snapshot) => React.ReactNode }) {
  const { t } = useTranslation();
  if (result) return <>{children(result)}</>;
  return loading ? <span className="plugin-note" role="status">{t('plugins.busy')}</span>
    : <span className="plugin-paused" role="alert">{t('plugins.market_search_error')}</span>;
}

/** The Demo has no file picker, so it offers its own packages. */
function Samples({ files, pick, close }: { files: NonNullable<Snapshot['sample_files']>; pick: (id: string) => void; close: () => void }) {
  const { t, i18n } = useTranslation();
  return <ModalShell layer="top" size="sm" onClose={close} ariaLabel={t('plugins.preview')}>
    <ModalHeader title={t('plugins.preview')} subtitle="Demo" closeLabel={t('plugins.close')} onClose={close} />
    <div className="modal-body plugin-body">{files.map(file => <button type="button" className={btn} key={file.id}
      onClick={() => pick(file.id)}>{title(file, i18n.language)} · {file.id}.zip</button>)}</div>
  </ModalShell>;
}
