import { useCallback, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type Ref } from 'react';
import { Check, ChevronDown, ListFilter, MonitorSmartphone, Search, X } from 'lucide-react';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import { PlatformIcon } from '../../tauri/src/components/icons/PlatformIcons';
import { PLATFORM_IDS, togglePlatformSet, type PlatformId } from '../../tauri/src/lib/platformFilter';
import { OFFICIAL_CATEGORIES, type OfficialCategory } from '../../tauri/src/utils/appHelper';
import type { Capabilities, StartupSnapshot } from './commands';
import { catalog, type BrowsePage } from './catalog';
import { AppList, Dialog, Loading, Notice, type OpenApp } from './components';
import { CatalogStatus } from './HomePage';
import type { useStartup } from './useStartup';
import { t, shared, platformLabel } from './i18n';

export type Filter = 'platform' | 'category';

interface Conditions {
  query: string;
  category: OfficialCategory | '';
  platforms: Set<PlatformId>;
}

export interface DiscoverState extends Omit<Conditions, 'platforms'> {
  platforms: PlatformId[];
  page: number;
  scrollTop: number;
}

function defaults(platform?: Capabilities['platform']): Conditions {
  return { query: '', category: '', platforms: new Set(platform ? [platform] : []) };
}

function categoryName(id: Conditions['category']) {
  return id ? shared('categories', `cat_${id}_name`) : t('全部分类', 'All categories');
}

interface Results extends BrowsePage {
  scope: Conditions;
  page: number;
}

function useResults(scope: Conditions, revision: StartupSnapshot['apps'], initialPage = 1) {
  const [result, setResult] = useState<Results>();
  const [request, setRequest] = useState({ scope, page: initialPage });
  const [loading, setLoading] = useState(false);
  const [failed, setFailed] = useState(false);
  const visible = result?.scope === scope ? result : undefined;
  const page = request.scope === scope ? request.page : 1;

  useEffect(() => {
    setFailed(false);
    if (!revision || !scope.platforms.size) { setLoading(false); return; }
    let current = true;
    setLoading(true);
    const timer = window.setTimeout(async () => {
      try {
        const next = await catalog.browse(scope.query.trim(), scope.category, [...scope.platforms], page);
        if (!current) return;
        setResult({ ...next, scope, page });
      } catch {
        if (current) setFailed(true);
      } finally {
        if (current) setLoading(false);
      }
    }, scope.query && page === 1 ? 150 : 0);
    return () => { current = false; window.clearTimeout(timer); };
  }, [scope, revision, request]);

  return {
    visible, loading, failed, page,
    restorePage: setRequest,
    retry: () => setRequest({ scope, page }),
    more: () => setRequest({ scope, page: (visible?.page ?? 0) + 1 }),
  };
}

export function DiscoverPage({ ref, initial, platform, searching, showSearch, startup, open, hidden, overlay, showFilter }: {
  ref: Ref<() => DiscoverState>; initial?: DiscoverState;
  platform?: Capabilities['platform']; searching: boolean; showSearch: () => void;
  startup: ReturnType<typeof useStartup>; open: OpenApp; hidden: boolean;
  overlay?: Filter | 'help' | 'install' | 'manage' | 'account'; showFilter: (filter: Filter) => void;
}) {
  const list = useRef<HTMLElement>(null);
  const runtime = useMemo(() => defaults(platform), [platform]);
  const [selection, setScope] = useState<Conditions | undefined>(() => initial
    ? { query: searching ? initial.query : '', category: initial.category, platforms: new Set(initial.platforms) }
    : undefined);
  const scope = selection ?? runtime;
  const { query, category, platforms } = scope;
  const { visible, failed, loading, retry, more, page, restorePage } = useResults(scope, startup.snapshot?.apps, initial?.page);
  const restore = useRef({ scope, scrollTop: initial?.scrollTop ?? 0 });
  const previousSearch = useRef(searching);
  const search = useRef<HTMLInputElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    if (previousSearch.current === searching) return;
    previousSearch.current = searching;
    if (searching) {
      search.current?.focus();
    } else {
      // Exiting search clears only the keyword. Explicit platform changes, including [], remain.
      const restored = { ...scope, query: '' };
      const sameFilters = initial && initial.category === category && initial.platforms.length === platforms.size
        && initial.platforms.every(id => platforms.has(id));
      restore.current = { scope: restored, scrollTop: sameFilters ? initial.scrollTop : 0 };
      restorePage({ scope: restored, page: sameFilters ? initial.page : 1 });
      if (!sameFilters && list.current) list.current.scrollTop = 0;
      setScope(restored);
      trigger.current?.focus({ preventScroll: true });
    }
  }, [searching, scope, initial, category, platforms, restorePage]);
  useLayoutEffect(() => {
    if (hidden || !visible || !list.current || restore.current.scope !== scope || !restore.current.scrollTop) return;
    list.current.scrollTop = restore.current.scrollTop;
    restore.current.scrollTop = 0;
  }, [hidden, visible, scope, searching]);
  const currentPage = visible?.page ?? page;
  const saved = useCallback(() => ({
    query, category, platforms: [...platforms], page: currentPage,
    scrollTop: restore.current.scope === scope && restore.current.scrollTop
      ? restore.current.scrollTop : list.current?.scrollTop ?? 0,
  }), [scope, query, category, platforms, currentPage]);
  useImperativeHandle(ref, () => saved, [saved]);
  useLayoutEffect(() => {
    if (!platform || hidden) return;
    // A restored filter dialog may contain newer selections than the underlying entry.
    function remember() {
      if (history.state?.tab === 'discover') history.replaceState({ ...history.state, discover: saved() }, '');
    }
    // Do not issue a history write for every keypress.
    const timer = window.setTimeout(remember, 250);
    window.addEventListener('pagehide', remember);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener('pagehide', remember);
    };
  }, [platform, hidden, overlay, saved]);
  const all = platforms.size === PLATFORM_IDS.length;
  const platformNames = [...platforms].map(platformLabel).join(t('、', ', '));
  const platformName = all ? shared('nav', 'platforms_show_all') : platformNames || t('未选择平台', 'No platforms');
  const empty = !platforms.size;
  if (!platform) return <main aria-label={t('发现', 'Discover')} hidden={hidden}>
    <CatalogStatus startup={startup} />
  </main>;
  const cleared = !query && !category && platforms.size === 1 && platforms.has(platform);
  const reset = () => setScope(undefined);
  return <>
    <main ref={list} aria-label={t('发现', 'Discover')} inert={!!overlay} hidden={hidden}>
      <PageHeader title={t('发现', 'Discover')} count={empty ? 0 : visible?.total} actions={<>
        {!cleared && <button className="btn-fluent btn-ghost" onClick={reset}>{t('清除条件', 'Reset filters')}</button>}
        <button ref={trigger} className="btn-fluent btn-ghost btn-icon-only"
          aria-label={searching ? t('退出搜索', 'Close search') : t('搜索应用', 'Search apps')}
          aria-expanded={searching} onClick={searching ? () => history.back() : showSearch}>
          {searching ? <X aria-hidden="true" /> : <Search aria-hidden="true" />}
        </button>
      </>} />
      {searching && <form className="search" role="search" onSubmit={event => {
        event.preventDefault();
        event.currentTarget.querySelector('input')?.blur();
      }}>
        <Search size={18} strokeWidth={1.5} aria-hidden="true" />
        <input ref={search} type="search" aria-label={t('搜索应用', 'Search apps')} placeholder={t('搜索应用', 'Search apps')} enterKeyHint="search" autoComplete="off"
          value={query} onChange={event => setScope({ ...scope, query: event.target.value })} />
        {query && <button type="button" className="btn-fluent btn-ghost btn-icon-only" aria-label={t('清空关键词', 'Clear search')}
          onClick={() => setScope({ ...scope, query: '' })}><X aria-hidden="true" /></button>}
      </form>}
      <div className="filters">
        <button className="btn-fluent btn-fill" aria-label={t('分类，当前为', 'Category, currently ') + categoryName(category)}
          aria-haspopup="dialog" onClick={() => showFilter('category')}>
          <ListFilter aria-hidden="true" />{categoryName(category)}<ChevronDown aria-hidden="true" />
        </button>
        <button className="btn-fluent btn-fill" aria-label={t('平台，当前为 ', 'Platforms, currently ') + platformName}
          aria-haspopup="dialog" onClick={() => showFilter('platform')}>
          <MonitorSmartphone aria-hidden="true" /><span>{platformName}</span><ChevronDown aria-hidden="true" />
        </button>
      </div>
      <CatalogStatus startup={startup} />
      {empty ? <p className="empty" role="status">{t('未选择平台，请选择平台或清除条件。', 'No platforms selected. Choose a platform or reset the filters.')}</p>
        : visible && (visible.items.length
          ? <AppList apps={visible.items} open={open} online={!startup.offline} />
          : <p className="empty" role="status">{t('没有匹配的应用，请调整搜索词或筛选条件。', 'No matching apps. Try a different search or change the filters.')}</p>)}
      {failed ? <Notice retry={retry}>{t('应用列表加载失败', 'Can\'t load apps')}</Notice>
        : loading ? <Loading>{t('正在查询…', 'Searching…')}</Loading>
        : visible?.has_more && <button className="btn-fluent btn-fill more" onClick={more}>{shared('categories', 'load_more')}</button>}
    </main>
    {overlay === 'platform' && <Dialog title={shared('groups', 'platforms')}>
      <button className="btn-fluent btn-ghost option" aria-pressed={all}
        onClick={() => setScope({ ...scope, platforms: new Set(PLATFORM_IDS) })}>
        <MonitorSmartphone aria-hidden="true" />{shared('nav', 'platforms_show_all')}{all && <Check aria-hidden="true" />}
      </button>
      {PLATFORM_IDS.map(id => (
        <button key={id} className="btn-fluent btn-ghost option" role="checkbox"
          aria-checked={platforms.has(id)} aria-label={platformLabel(id)}
          onClick={() => setScope({ ...scope, platforms: togglePlatformSet(platforms, id) })}>
          <PlatformIcon platform={id} />{platformLabel(id)}
          {platforms.has(id) && <Check aria-hidden="true" />}
        </button>
      ))}
    </Dialog>}
    {overlay === 'category' && <Dialog title={shared('items', 'categories')}>
      {(['', ...OFFICIAL_CATEGORIES] as const).map(id => (
        <button key={id} className="btn-fluent btn-ghost option" aria-pressed={category === id}
          onClick={() => { setScope({ ...scope, category: id }); history.back(); }}>
          {categoryName(id)}{category === id && <Check aria-hidden="true" />}
        </button>
      ))}
    </Dialog>}
  </>;
}
