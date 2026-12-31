import { useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type Ref } from 'react';
import { Check, ChevronDown, ListFilter, MonitorSmartphone, Search, X } from 'lucide-react';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import { PlatformIcon } from '../../tauri/src/components/icons/PlatformIcons';
import { PLATFORM_IDS, PLATFORM_META, togglePlatformSet, type PlatformId } from '../../tauri/src/lib/platformFilter';
import { OFFICIAL_CATEGORIES, type OfficialCategory } from '../../tauri/src/utils/appHelper';
import { categories } from '../../../assets/locales/zh-CN.json';
import type { StartupSnapshot } from './commands';
import { catalog, type BrowsePage } from './catalog';
import { AppList, Dialog, Loading, Notice, type OpenApp } from './components';
import { CatalogStatus } from './HomePage';
import type { useStartup } from './useStartup';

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

const defaults: Conditions = { query: '', category: '', platforms: new Set(['android']) };

function categoryName(id: Conditions['category']) {
  return id ? categories[`cat_${id}_name`] : '全部分类';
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
    retry: () => setRequest({ scope, page }),
    more: () => setRequest({ scope, page: (visible?.page ?? 0) + 1 }),
  };
}

export function DiscoverPage({ ref, initial, startup, open, hidden, overlay, showFilter }: {
  ref: Ref<() => DiscoverState>; initial?: DiscoverState;
  startup: ReturnType<typeof useStartup>; open: OpenApp; hidden: boolean;
  overlay?: Filter | 'help' | 'install' | 'manage'; showFilter: (filter: Filter) => void;
}) {
  const list = useRef<HTMLElement>(null);
  const [scope, setScope] = useState<Conditions>(() => initial
    ? { query: initial.query, category: initial.category, platforms: new Set(initial.platforms) }
    : defaults);
  const { query, category, platforms } = scope;
  const { visible, failed, loading, retry, more, page } = useResults(scope, startup.snapshot?.apps, initial?.page);
  const restore = useRef({ scope, scrollTop: initial?.scrollTop ?? 0 });
  useLayoutEffect(() => {
    if (hidden || !visible || !list.current || restore.current.scope !== scope || !restore.current.scrollTop) return;
    list.current.scrollTop = restore.current.scrollTop;
    restore.current.scrollTop = 0;
  }, [hidden, visible, scope]);
  useImperativeHandle(ref, () => () => ({
    query, category, platforms: [...platforms], page: visible?.page ?? page,
    scrollTop: list.current?.scrollTop ?? 0,
  }));
  const all = platforms.size === PLATFORM_IDS.length;
  const platformNames = [...platforms].map(id => PLATFORM_META[id].label).join('、');
  const platformName = all ? '全部平台' : platformNames || '未选择平台';
  const empty = !platforms.size;
  const cleared = !query && !category && platforms.size === 1 && platforms.has('android');
  const reset = () => setScope({ ...defaults });
  return <>
    <main ref={list} aria-label="发现" inert={!!overlay} hidden={hidden}>
      <PageHeader title="发现" count={empty ? 0 : visible?.total} actions={!cleared && (
        <button className="btn-fluent btn-ghost" onClick={reset}>清除条件</button>
      )} />
      <form className="search" role="search" onSubmit={event => {
        event.preventDefault();
        event.currentTarget.querySelector('input')?.blur();
      }}>
        <Search size={18} strokeWidth={1.5} aria-hidden="true" />
        <input type="search" aria-label="搜索应用" placeholder="搜索应用" enterKeyHint="search" autoComplete="off"
          value={query} onChange={event => setScope({ ...scope, query: event.target.value })} />
        {query && <button type="button" className="btn-fluent btn-ghost btn-icon-only" aria-label="清空关键词"
          onClick={() => setScope({ ...scope, query: '' })}><X aria-hidden="true" /></button>}
      </form>
      <div className="filters">
        <button className="btn-fluent btn-fill" aria-label={'分类，当前为' + categoryName(category)}
          aria-haspopup="dialog" onClick={() => showFilter('category')}>
          <ListFilter aria-hidden="true" />{categoryName(category)}<ChevronDown aria-hidden="true" />
        </button>
        <button className="btn-fluent btn-fill" aria-label={'平台，当前为 ' + platformName}
          aria-haspopup="dialog" onClick={() => showFilter('platform')}>
          <MonitorSmartphone aria-hidden="true" /><span>{platformName}</span><ChevronDown aria-hidden="true" />
        </button>
      </div>
      <CatalogStatus startup={startup} />
      {empty ? <p className="empty" role="status">未选择平台，请选择平台或清除条件。</p>
        : visible && (visible.items.length
          ? <AppList apps={visible.items} open={open} online={!startup.offline} />
          : <p className="empty" role="status">没有匹配的应用，请调整搜索词或筛选条件。</p>)}
      {failed ? <Notice retry={retry}>应用列表加载失败</Notice>
        : loading ? <Loading>正在查询…</Loading>
        : visible?.has_more && <button className="btn-fluent btn-fill more" onClick={more}>加载更多</button>}
    </main>
    {overlay === 'platform' && <Dialog title="平台">
      <button className="btn-fluent btn-ghost option" aria-pressed={all}
        onClick={() => setScope({ ...scope, platforms: new Set(PLATFORM_IDS) })}>
        <MonitorSmartphone aria-hidden="true" />全部平台{all && <Check aria-hidden="true" />}
      </button>
      {PLATFORM_IDS.map(id => (
        <button key={id} className="btn-fluent btn-ghost option" role="checkbox"
          aria-checked={platforms.has(id)} aria-label={PLATFORM_META[id].label}
          onClick={() => setScope({ ...scope, platforms: togglePlatformSet(platforms, id) })}>
          <PlatformIcon platform={id} />{PLATFORM_META[id].label}
          {platforms.has(id) && <Check aria-hidden="true" />}
        </button>
      ))}
    </Dialog>}
    {overlay === 'category' && <Dialog title="分类">
      {(['', ...OFFICIAL_CATEGORIES] as const).map(id => (
        <button key={id} className="btn-fluent btn-ghost option" aria-pressed={category === id}
          onClick={() => { setScope({ ...scope, category: id }); history.back(); }}>
          {categoryName(id)}{category === id && <Check aria-hidden="true" />}
        </button>
      ))}
    </Dialog>}
  </>;
}
