import { Check, MonitorSmartphone } from 'lucide-react';
import type { ReactNode } from 'react';
import { CountBadge } from '../../tauri/src/components/CountBadge';
import { PlatformIcon } from '../../tauri/src/components/icons/PlatformIcons';
import { PLATFORM_IDS, togglePlatformSet, type PlatformId } from '../../tauri/src/lib/platformFilter';
import { OFFICIAL_CATEGORIES } from '../../tauri/src/utils/appHelper';
import type { CatalogRow } from './commands';
import {
  BOARDS, WINDOWS, categoryOf, type Board, type Categories, type PlatformTotals, type Window,
} from './discover';
import { Dialog } from './components';
import { fill, platformLabel, shared, t } from './i18n';

const SORTS = ['default', 'date_desc', 'date_asc', 'stars_desc', 'stars_asc'] as const;
export type Sort = typeof SORTS[number];

export function sortName(sort: Sort, search: boolean) {
  switch (sort) {
    case 'default': return search ? t('相关度', 'Relevance') : t('目录顺序', 'Catalog order');
    case 'date_desc': return t('日期从新到旧', 'Newest first');
    case 'date_asc': return t('日期从旧到新', 'Oldest first');
    case 'stars_desc': return t('星标从多到少', 'Most stars');
    case 'stars_asc': return t('星标从少到多', 'Fewest stars');
  }
}

export function windowName(value: Window) {
  return shared('latest', ({ days7: 'filter_7d', days30: 'filter_30d', days90: 'filter_90d', released: 'filter_released' } as const)[value]);
}

export const boardName = (board: Board) => shared('trends', `board_${board}`);

export function categoryName(id: string) {
  if (!id) return t('全部分类', 'All categories');
  const known = OFFICIAL_CATEGORIES.find(name => name === id);
  return known ? shared('categories', `cat_${known}_name`) : t('未收录', 'Not in catalog');
}

/** A single choice. Picking it closes the dialog, so Back never lands on a stale panel. */
function Choice({ on, pick, children, icon, count, detail }: {
  on: boolean; pick: () => void; children: string; icon?: ReactNode; count?: number; detail?: string;
}) {
  return <button className="btn-fluent btn-ghost option" aria-pressed={on} onClick={() => { pick(); history.back(); }}>
    {icon}
    <span className="option-text">
      <span className="count-label"><span>{children}</span>{count !== undefined && <CountBadge value={count} active={on} />}</span>
      {detail && <span className="option-detail">{detail}</span>}
    </span>
    {on && <Check aria-hidden="true" />}
  </button>;
}

/** The numbers stay out until the list behind them has loaded. */
export function PlatformDialog({ selected, totals, change }: {
  selected: ReadonlySet<PlatformId>; totals?: PlatformTotals;
  change: (next: ReadonlySet<PlatformId>) => void;
}) {
  const all = selected.size === PLATFORM_IDS.length;
  return <Dialog title={shared('groups', 'platforms')} footer={
    <button className="btn-fluent btn-ghost" disabled={!selected.size} onClick={() => change(new Set())}>{t('清空选择', 'Clear selection')}</button>
  }>
    <button className="btn-fluent btn-ghost option" aria-pressed={all} aria-describedby="platform-total"
      aria-label={shared('nav', 'platforms_show_all')} onClick={() => change(new Set(PLATFORM_IDS))}>
      <MonitorSmartphone aria-hidden="true" />
      <span className="count-label"><span>{shared('nav', 'platforms_show_all')}</span><span id="platform-total">{totals && <CountBadge value={totals.total} active={all} />}</span></span>
      {all && <Check aria-hidden="true" />}
    </button>
    {PLATFORM_IDS.map(id => (
      <button key={id} className="btn-fluent btn-ghost option" role="checkbox" aria-describedby={'platform-' + id}
        aria-checked={selected.has(id)} aria-label={platformLabel(id)} onClick={() => change(togglePlatformSet(selected, id))}>
        <PlatformIcon platform={id} />
        <span className="count-label"><span>{platformLabel(id)}</span><span id={'platform-' + id}>{totals && <CountBadge value={totals.counts[id] ?? 0} active={selected.has(id)} />}</span></span>
        {selected.has(id) && <Check aria-hidden="true" />}
      </button>
    ))}
    <p className="caption option-hint">{t('数量按当前列表统计，跨平台应用会重复计入。', 'Counts cover the current list. Apps for several platforms count once for each.')}
      {!!totals?.unconfirmed && fill(t('另有 {{count}} 项平台未确认，选中任意平台时都会显示。', ' {{count}} more without confirmed platforms stay visible for any selection.'), { count: totals.unconfirmed })}</p>
  </Dialog>;
}

/** Boards list projects outside the catalog, so they count their own rows and add a group for those. */
export function CategoryDialog({ value, board, totals, rows, change }: {
  value: string; board: boolean; totals?: Categories; rows?: CatalogRow[]; change: (id: string) => void;
}) {
  const count = (id: string) => board ? rows?.filter(row => !id || categoryOf(row) === id).length
    : totals && (id ? totals.groups.find(group => group.id === id)?.count ?? 0 : totals.total);
  const top = (id: string) => totals?.groups.find(group => group.id === id)?.top.map(app => app.name).join(t('、', ', '));
  return <Dialog title={shared('items', 'categories')}>
    {['', ...OFFICIAL_CATEGORIES, ...board ? ['uncataloged'] : []].map(id => (
      <Choice key={id} on={value === id} pick={() => change(id)} count={count(id)} detail={board ? undefined : top(id)}>{categoryName(id)}</Choice>
    ))}
    {board && <p className="caption option-hint">{t('榜单来源不提供分类，这里按应用目录的收录分类筛选。', 'Boards have no categories of their own. Projects are grouped by their catalog category.')}</p>}
  </Dialog>;
}

export function SortDialog({ value, latest, search, change }: {
  value: Sort; latest: boolean; search: boolean; change: (sort: Sort) => void;
}) {
  return <Dialog title={t('排序', 'Sort')}>
    {SORTS.filter(sort => !latest || sort !== 'default').map(sort => (
      <Choice key={sort} on={value === sort} pick={() => change(sort)}>{sortName(sort, search)}</Choice>
    ))}
    <p className="caption option-hint">{latest
      ? t('入库时间档按收录日期，最近更新按发布日期。同日按星标排序，日期未知的排在最后。', 'Periods use the date added and Recently Updated uses the release date. Ties go by stars, and unknown dates come last.')
      : t('日期指最近一次发布，日期未知的排在最后。', 'Dates refer to the latest release. Unknown dates come last.')}</p>
  </Dialog>;
}

export function WindowDialog({ value, change }: { value: Window; change: (value: Window) => void }) {
  const detail: Record<Window, string> = {
    days7: t('7 天内收录', 'Added in the past 7 days'),
    days30: t('7 到 30 天前收录', 'Added 7 to 30 days ago'),
    days90: t('30 到 90 天前收录', 'Added 30 to 90 days ago'),
    released: t('7 天内发布新版本', 'Released in the past 7 days'),
  };
  return <Dialog title={t('时间', 'Period')}>
    {WINDOWS.map(id => <Choice key={id} on={value === id} pick={() => change(id)} detail={detail[id]}>{windowName(id)}</Choice>)}
  </Dialog>;
}

export function BoardDialog({ value, change }: { value?: Board; change: (board: Board) => void }) {
  return <Dialog title={shared('trends', 'title')}>
    {BOARDS.map(id => (
      <Choice key={id} on={value === id} pick={() => change(id)} detail={shared('trends', `board_${id}_desc`)}>{boardName(id)}</Choice>
    ))}
  </Dialog>;
}

const LANGUAGES = [
  'TypeScript', 'JavaScript', 'Python', 'Rust', 'Go', 'Java', 'Kotlin', 'Swift', 'Dart',
  'C', 'C++', 'C#', 'PHP', 'Ruby', 'Shell', 'Zig', 'Lua', 'Vue',
];

export function LanguageDialog({ value, change }: { value: string; change: (language: string) => void }) {
  return <Dialog title={t('语言', 'Language')}>
    {['', ...LANGUAGES].map(name => (
      <Choice key={name} on={value === name} pick={() => change(name)}>{name || t('全部语言', 'All languages')}</Choice>
    ))}
  </Dialog>;
}
