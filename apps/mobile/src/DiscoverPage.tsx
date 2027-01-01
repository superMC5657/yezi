import {
  useCallback, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type Ref, type RefObject,
} from 'react';
import {
  ArrowDownUp, CalendarRange, ChevronDown, CodeXml, ListFilter, MonitorSmartphone, RefreshCw, Search, TrendingUp, X,
} from 'lucide-react';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import { SegmentedControl } from '../../tauri/src/components/SegmentedControl';
import { PLATFORM_IDS, type PlatformId } from '../../tauri/src/lib/platformFilter';
import { daysSince } from '../../tauri/src/lib/daysSince';
import { formatStars } from '../../tauri/src/utils/formatStars';
import type { Capabilities, CatalogRow } from './commands';
import {
  categoryOf, inPlatforms, platformTotals, unconfirmed, type Board, type LocalFilter, type TrendBoard, type TrendRow, type Window,
} from './discover';
import { AppList, forgeName, Loading, Notice, type OpenApp } from './components';
import { CatalogStatus } from './HomePage';
import {
  CategoryDialog, LanguageDialog, BoardDialog, PlatformDialog, SortDialog, WindowDialog,
  boardName, categoryName, sortName, windowName, type Sort,
} from './DiscoverDialogs';
import { cardReason, OnlineResults, SearchHistory, TrendStatus, UnknownPlatforms } from './DiscoverSections';
import {
  useCategories, useLocal, useOnlineSearch, usePlatformLookup, usePlatforms, useSearchHistory, useTrends,
} from './useDiscover';
import type { useStartup } from './useStartup';
import { fill, t, shared, platformLabel } from './i18n';

export const FILTERS = ['platform', 'category', 'sort', 'window', 'board', 'language'] as const;
export type Filter = typeof FILTERS[number];
const VIEWS = ['catalog', 'latest', 'trends'] as const;
type View = typeof VIEWS[number];
/** Search covers the current view and gives it back unchanged. */
type Mode = View | 'search';

/** What each mode can be narrowed by, in the order its chips appear. */
const CHIPS: Record<Mode, readonly Filter[]> = {
  catalog: ['category', 'platform', 'sort'],
  latest: ['window', 'platform', 'sort'],
  trends: ['board', 'language', 'category', 'platform'],
  search: ['category', 'platform', 'sort'],
};

interface Position {
  key: string;
  page: number;
  scrollTop: number;
}

interface Conditions {
  view: View;
  query: string;
  categories: Partial<Record<Mode, string>>;
  /** Unset follows the runtime platform. An explicit empty list matches nothing. */
  platforms?: PlatformId[];
  sorts: Partial<Record<Mode, Sort>>;
  window: Window;
  board?: Board;
  language: string;
}

export interface DiscoverState extends Partial<Conditions> {
  positions?: Partial<Record<Mode, Position>>;
  onlinePages?: number;
}

const INITIAL: Conditions = {
  view: 'catalog', query: '', categories: {}, sorts: {}, window: 'days30', language: '',
};

const defaultSort = (mode: Mode): Sort => mode === 'latest' ? 'date_desc' : 'default';

/** Search starts in the category it was opened from. Changing it there leaves the list below alone. */
const categoryIn = ({ categories, view }: Conditions, mode: Mode) =>
  categories[mode] ?? (mode === 'search' && view === 'catalog' ? categories.catalog : undefined) ?? '';

function localFilter(scope: Conditions, mode: Mode, platforms: PlatformId[]): LocalFilter | undefined {
  if (mode === 'trends') return;
  const [sort, direction] = (scope.sorts[mode] ?? defaultSort(mode)).split('_') as [LocalFilter['sort'], string?];
  return {
    query: mode === 'search' ? scope.query.trim() : '',
    category: categoryIn(scope, mode),
    platforms, sort, ascending: direction === 'asc',
    ...mode === 'latest' && { window: scope.window },
  };
}

function Chip({ label, value, icon, onClick }: { label: string; value: string; icon: ReactNode; onClick: () => void }) {
  return <button className="btn-fluent btn-fill" aria-haspopup="dialog" onClick={onClick}
    aria-label={label + t('，当前为 ', ', currently ') + value}>
    {icon}<span>{value}</span><ChevronDown aria-hidden="true" />
  </button>;
}

function Empty({ text, children }: { text: string; children?: ReactNode }) {
  return <div className="empty">
    <p role="status">{text}</p>
    {children && <div className="empty-actions">{children}</div>}
  </div>;
}

function gained(period: TrendBoard['growth_period'], count: number) {
  return fill(shared('trends', `stars_gained_${period}`), { count: formatStars(count) });
}

function platformNote(app: CatalogRow, looking: boolean) {
  if (app.platform_state === 'unknown') return looking ? t('正在确认平台', 'Checking platforms') : t('平台未确认', 'Platforms unconfirmed');
  return app.platforms?.length ? app.platforms.map(platformLabel).join(t('、', ', ')) : t('无安装包', 'No packages');
}

/** Only the recently updated list is about releases. The other periods say when they were added. */
function releasedText(app: CatalogRow) {
  const days = daysSince(app.released_at ?? undefined);
  return days === null ? '' : days ? fill(shared('latest', 'released_days_ago'), { count: days }) : shared('latest', 'released_today');
}

export function DiscoverPage({ ref, initial, platform, account, searching, searchButton, startup, open, hidden, overlay, showFilter }: {
  ref: Ref<() => DiscoverState>; initial?: DiscoverState;
  platform?: Capabilities['platform']; searching: boolean;
  /** Counts account changes. Remote rows read before the last one are dropped. */
  account: number;
  /** Opens and closes search from the title bar. Focus goes back to it. */
  searchButton: RefObject<HTMLButtonElement | null>;
  startup: ReturnType<typeof useStartup>; open: OpenApp; hidden: boolean;
  overlay?: string; showFilter: (filter: Filter) => void;
}) {
  const list = useRef<HTMLElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const [scope, setScope] = useState<Conditions>(() => ({
    ...INITIAL, ...initial, query: searching ? initial?.query ?? '' : '',
  }));
  const positions = useRef(initial?.positions ?? {});
  const mode: Mode = searching ? 'search' : scope.view;
  const selected = useMemo(() => new Set(scope.platforms ?? (platform ? [platform] : [])), [scope.platforms, platform]);
  const platforms = useMemo(() => PLATFORM_IDS.filter(id => selected.has(id)), [selected]);
  const revision = startup.snapshot?.apps;
  const online = !startup.offline;
  const category = categoryIn(scope, mode);

  const filter = platform && localFilter(scope, mode, platforms);
  // Empty until the runtime platform is known, so no position is taken for a guess.
  const here = !platform ? '' : mode === 'trends'
    ? JSON.stringify([scope.board, scope.language, category, platforms]) : JSON.stringify(filter);
  const saved = positions.current[mode];
  const facts = usePlatforms(startup.catalogRevision + ':' + account);
  const local = useLocal(filter, facts.found, revision, saved && saved.key === here ? saved.page : 1);
  const query = searching ? scope.query.trim() : '';
  const web = useOnlineSearch({
    query, active: searching && !!platform, restorePages: initial?.onlinePages ?? 0,
    catalog: startup.catalogRevision, account,
  });
  const choose = useCallback((board: Board) => setScope(value => ({ ...value, board: value.board ?? board })), []);
  const trends = useTrends({
    board: scope.board, language: scope.language, active: mode === 'trends' && !hidden && !!platform,
    offline: !online, catalog: startup.catalogRevision, account, choose,
  });
  const history = useSearchHistory(searching && !!platform);

  // Look up platforms only for repositories whose card has arrived.
  const remote = mode === 'trends' ? trends.rows : mode === 'search' ? web.visible?.items : undefined;
  const source = useMemo(() => remote ?? [], [remote]);
  const localRows = local.totals?.items;
  const listed = useMemo(() => [...localRows ?? [], ...source].filter(row => !(row as TrendRow).needs_card), [localRows, source]);
  const lookup = usePlatformLookup(facts, listed, online && !hidden && !!platform, !online);
  const merged = source.map(facts.merge);
  const ranked = merged.filter(row => mode !== 'trends' || !category || categoryOf(row) === category);
  const shown = ranked.filter(row => inPlatforms(row, selected));
  const totals = useCategories(platforms, facts.found, overlay === 'category' && mode !== 'trends' && !query, revision);

  // Positions are per view and only valid for the filters they were taken with.
  const pending = useRef<{ key: string; scrollTop: number }>(undefined);
  const ready = mode === 'trends' ? !!trends.rows : !!local.visible && web.visible?.busy !== 'first';
  const entered = useRef<string>(undefined);
  useLayoutEffect(() => {
    const entry = mode + here;
    if (entered.current === entry) return;
    const first = entered.current === undefined;
    entered.current = entry;
    const target = positions.current[mode];
    pending.current = { key: here, scrollTop: target?.key === here ? target.scrollTop : 0 };
    if (!first && list.current) list.current.scrollTop = 0;
  }, [mode, here]);
  useLayoutEffect(() => {
    if (hidden || !ready || !list.current || pending.current?.key !== here) return;
    if (pending.current.scrollTop) list.current.scrollTop = pending.current.scrollTop;
    pending.current = undefined;
  }, [hidden, ready, here]);
  const page = local.page;
  const remember = useCallback(() => {
    if (!here) return positions.current;
    positions.current = { ...positions.current, [mode]: {
      key: here, page, scrollTop: pending.current?.scrollTop ?? list.current?.scrollTop ?? 0,
    } };
    return positions.current;
  }, [mode, here, page]);
  const change = (next: Partial<Conditions>) => {
    remember();
    setScope(value => ({ ...value, ...next }));
  };

  const previousSearch = useRef(searching);
  useLayoutEffect(() => {
    if (previousSearch.current === searching) return;
    previousSearch.current = searching;
    if (searching) input.current?.focus();
    else {
      // Closing search drops only its own conditions. Explicit platform changes, including none, remain.
      setScope(value => ({
        ...value, query: '', categories: { ...value.categories, search: undefined }, sorts: { ...value.sorts, search: undefined },
      }));
      searchButton.current?.focus({ preventScroll: true });
    }
  }, [searching, searchButton]);

  const onlinePages = web.visible?.page ?? 0;
  const state = useCallback((): DiscoverState => ({ ...scope, positions: remember(), onlinePages }), [scope, remember, onlinePages]);
  useImperativeHandle(ref, () => state, [state]);
  useLayoutEffect(() => {
    if (!platform || hidden) return;
    // A restored filter dialog may contain newer selections than the underlying entry.
    function store() {
      const entry = window.history.state;
      if (entry?.tab === 'discover') window.history.replaceState({ ...entry, discover: state() }, '');
    }
    // Do not issue a history write for every keypress.
    const timer = window.setTimeout(store, 250);
    window.addEventListener('pagehide', store);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener('pagehide', store);
    };
  }, [platform, hidden, overlay, state]);

  if (!platform) return <main aria-label={t('发现', 'Discover')} hidden={hidden}>
    <CatalogStatus startup={startup} />
  </main>;

  const sort = scope.sorts[mode] ?? defaultSort(mode);
  const setSort = (next: Sort) => change({ sorts: { ...scope.sorts, [mode]: next } });
  const setCategory = (id: string) => ({ categories: { ...scope.categories, [mode]: id } });
  const followsRuntime = platforms.length === 1 && selected.has(platform);
  const cleared = followsRuntime && !scope.query && !category && sort === defaultSort(mode)
    && !(CHIPS[mode].includes('language') && scope.language);
  // Only the filters of this view are reset. The view itself and its board or period stay.
  const reset = () => change({
    platforms: undefined, query: '', ...setCategory(''), sorts: { ...scope.sorts, [mode]: undefined },
    ...CHIPS[mode].includes('language') && { language: '' },
  });
  const everywhere = platforms.length === PLATFORM_IDS.length;
  const platformName = everywhere ? shared('nav', 'platforms_show_all')
    : platforms.map(platformLabel).join(t('、', ', ')) || t('未选择平台', 'No platforms');
  const empty = !platforms.length;
  const visit = (app: CatalogRow) => {
    if (searching) history.record(scope.query);
    open(app);
  };
  const askOnline = (force = false) => {
    history.record(scope.query);
    web.start(force);
  };
  const nothing = <p className="empty" role="status">{t('未选择平台，请选择平台或清除条件。', 'No platforms selected. Choose a platform or reset the filters.')}</p>;
  // Offered when only the platform filter left the list empty.
  const allPlatforms = !everywhere && <button className="btn-fluent btn-fill" onClick={() => change({ platforms: [...PLATFORM_IDS] })}>
    {t('显示全部平台', 'Show all platforms')}
  </button>;
  const count = mode === 'trends' ? trends.rows && shown.length
    : empty ? 0 : local.visible?.total;
  const chips: Record<Filter, { label: string; value: string; icon: ReactNode }> = {
    window: { label: t('时间', 'Period'), value: windowName(scope.window), icon: <CalendarRange aria-hidden="true" /> },
    board: { label: t('榜单', 'Board'), value: scope.board ? boardName(scope.board) : t('正在读取', 'Loading'), icon: <TrendingUp aria-hidden="true" /> },
    language: { label: t('语言', 'Language'), value: scope.language || t('全部语言', 'All languages'), icon: <CodeXml aria-hidden="true" /> },
    category: { label: t('分类', 'Category'), value: categoryName(category), icon: <ListFilter aria-hidden="true" /> },
    platform: { label: t('平台', 'Platforms'), value: platformName, icon: <MonitorSmartphone aria-hidden="true" /> },
    sort: { label: t('排序', 'Sort'), value: sortName(sort, searching), icon: <ArrowDownUp aria-hidden="true" /> },
  };
  const platformsOf = (row: CatalogRow) => platformNote(row, online && !lookup.failed.includes(row.id));
  const note = (...parts: unknown[]) => parts.filter(Boolean).join(' · ');
  const trendNote = (row: TrendRow) => note(
    !!row.stars_gained && trends.board && gained(trends.board.growth_period, row.stars_gained),
    !!row.stars && '★ ' + formatStars(row.stars),
    !row.needs_card && platformsOf(row),
    row.needs_card && !row.card_error && trends.enriching ? t('正在读取仓库信息', 'Loading repository details')
      : (row.needs_card || row.card_error || (row.card_expired && !online)) && cardReason(row.card_error, !row.needs_card),
  );
  const localNote = (row: CatalogRow) => note(
    mode === 'latest' ? scope.window === 'released' && releasedText(row)
      : row.alternative && fill(shared('search', 'alternative_to'), { target: row.alternative }),
    unconfirmed(row) && platformsOf(row),
  );

  return <>
    <main ref={list} aria-label={t('发现', 'Discover')} inert={!!overlay} hidden={hidden}>
      <PageHeader title={t('发现', 'Discover')} count={count} actions={<>
        {!cleared && <button className="btn-fluent btn-ghost" onClick={reset}>{t('清除条件', 'Reset filters')}</button>}
        {mode === 'trends' && <button className="btn-fluent btn-ghost btn-icon-only" aria-label={t('刷新榜单', 'Refresh board')}
          aria-busy={trends.loading} disabled={trends.loading} onClick={trends.refresh}>
          <RefreshCw className={trends.loading ? 'icon-spin' : undefined} aria-hidden="true" />
        </button>}
      </>} />
      {searching ? <form className="search" role="search" onSubmit={event => {
        event.preventDefault();
        history.record(scope.query);
        input.current?.blur();
      }}>
        <Search size={18} strokeWidth={1.5} aria-hidden="true" />
        <input ref={input} type="search" aria-label={t('搜索应用', 'Search apps')} enterKeyHint="search" autoComplete="off"
          placeholder={t('应用、别名、仓库或链接', 'App, alias, repository or link')}
          value={scope.query} onChange={event => change({ query: event.target.value })} />
        {scope.query && <button type="button" className="btn-fluent btn-ghost btn-icon-only" aria-label={t('清空关键词', 'Clear search')}
          onClick={() => { change({ query: '' }); input.current?.focus(); }}><X aria-hidden="true" /></button>}
      </form> : <SegmentedControl className="discover-views" ariaLabel={t('浏览方式', 'Browse by')} value={scope.view}
        onChange={view => change({ view })} options={[
          { value: 'catalog', label: shared('items', 'categories') },
          { value: 'latest', label: shared('latest', 'title') },
          { value: 'trends', label: t('趋势', 'Trending') },
        ]} />}
      <div className="filters">
        {CHIPS[mode].map(filter => <Chip key={filter} {...chips[filter]} onClick={() => showFilter(filter)} />)}
      </div>
      {(mode !== 'trends' || startup.readFailed) && <CatalogStatus startup={startup} />}
      {searching && !query && <SearchHistory history={history} choose={value => {
        change({ query: value });
        history.record(value);
      }} />}
      {mode === 'trends' ? <>
        <TrendStatus trends={trends} offline={!online} />
        {trends.rows && !!trends.rows.length && (empty ? nothing : shown.length
          ? <AppList apps={shown} open={visit} online={online} label={scope.board && boardName(scope.board)}
            note={app => trendNote(app as TrendRow)} />
          : <Empty text={t('当前筛选下没有上榜项目。', 'No ranked projects match these filters.')}>
            {!!ranked.length && allPlatforms}
          </Empty>)}
      </> : <>
        {empty ? nothing : local.visible && (local.visible.items.length
          ? <AppList apps={local.visible.items.map(facts.merge)} open={visit} online={online} note={localNote} />
          : mode === 'latest' && local.visible.matched === 0
            ? <Empty text={shared('latest', scope.window === 'released' ? 'empty_title_released' : scope.window === 'days90' ? 'empty_desc_90d' : 'empty_desc')}>
              {scope.window === 'days7' && <button className="btn-fluent btn-fill" onClick={() => change({ window: 'days30' })}>{shared('latest', 'switch_to_30d')}</button>}
              {(scope.window === 'days7' || scope.window === 'days30')
                ? <button className="btn-fluent btn-fill" onClick={() => change({ window: 'days90' })}>{shared('latest', 'switch_to_90d')}</button>
                : <button className="btn-fluent btn-fill" onClick={() => change({ view: 'catalog' })}>{shared('latest', 'explore_categories')}</button>}
            </Empty>
            : <Empty text={mode === 'search' && query
              ? shared('search', 'no_local_results')
              : t('没有匹配的应用，请调整搜索词或筛选条件。', 'No matching apps. Try a different search or change the filters.')}>
              {!!local.visible.matched && allPlatforms}
            </Empty>)}
        {local.failed ? <Notice retry={local.retry}>{t('应用列表加载失败', 'Can\'t load apps')}</Notice>
          : local.loading ? <Loading>{t('正在查询…', 'Searching…')}</Loading>
          : !empty && local.visible?.has_more && <button className="btn-fluent btn-fill more" onClick={local.more}>{shared('categories', 'load_more')}</button>}
        {!!query && !empty && (web.visible || !local.loading) && <OnlineResults web={web} rows={shown} offline={!online} ask={askOnline}
          category={!!category} narrowed={!!category || !everywhere}>
          <AppList apps={shown} open={visit} online={online} label={shared('search', 'online_results')} note={app => note(
            forgeName(app), !!app.stars && '★ ' + formatStars(app.stars), platformsOf(app),
          )} />
        </OnlineResults>}
      </>}
      {!empty && <UnknownPlatforms lookup={lookup} />}
    </main>
    {overlay === 'platform' && <PlatformDialog selected={selected}
      totals={(mode === 'trends' ? trends.rows : local.totals) && platformTotals(local.totals, ranked)}
      change={next => change({ platforms: PLATFORM_IDS.filter(id => next.has(id)) })} />}
    {overlay === 'category' && <CategoryDialog value={category} board={mode === 'trends'} totals={totals}
      rows={trends.rows && merged.filter(row => inPlatforms(row, selected))} change={id => change(setCategory(id))} />}
    {overlay === 'sort' && <SortDialog value={sort} latest={mode === 'latest'} search={mode === 'search'} change={setSort} />}
    {overlay === 'window' && <WindowDialog value={scope.window} change={value => change({ window: value })} />}
    {overlay === 'board' && <BoardDialog value={scope.board} change={board => change({ board })} />}
    {overlay === 'language' && <LanguageDialog value={scope.language} change={language => change({ language })} />}
  </>;
}
