import type { ReactNode } from 'react';
import { Globe, History, Trash2, X } from 'lucide-react';
import { CountBadge } from '../../tauri/src/components/CountBadge';
import type { CatalogRow } from './commands';
import type { BoardError, OnlineError } from './discover';
import { Loading, Notice } from './components';
import { AccountEntry } from './Account';
import type { useOnlineSearch, usePlatforms, useSearchHistory, useTrends } from './useDiscover';
import { formatCheckedAt } from './format';
import { fill, shared, t } from './i18n';

export function SearchHistory({ history, choose }: {
  history: ReturnType<typeof useSearchHistory>; choose: (query: string) => void;
}) {
  return <>
    {history.failed && <Notice>{t('搜索历史未能保存', 'Couldn\'t save search history')}</Notice>}
    {!!history.items.length && <section className="search-history" aria-label={shared('titlebar', 'search_history')}>
      <div className="managed-heading">
        <h3>{shared('titlebar', 'search_history')}</h3>
        <button className="btn-fluent btn-ghost" onClick={history.clear}><Trash2 aria-hidden="true" />{shared('titlebar', 'clear_all')}</button>
      </div>
      <ul>{history.items.map(query => (
        <li key={query}>
          <button className="btn-fluent btn-ghost option" onClick={() => choose(query)}><History aria-hidden="true" /><span>{query}</span></button>
          <button className="btn-fluent btn-ghost btn-icon-only" onClick={() => history.remove(query)}
            aria-label={shared('titlebar', 'delete_history_item') + t('：', ': ') + query}><X aria-hidden="true" /></button>
        </li>
      ))}</ul>
    </section>}
  </>;
}

function onlineReason(error: OnlineError) {
  return error === 'rate_limited' ? t('GitHub 搜索次数已达上限，请稍后再试。', 'GitHub search limit reached. Try again later.')
    : error === 'network' ? t('网络连接失败。', 'Network connection failed.')
    : t('在线搜索暂不可用。', 'Online search is unavailable.');
}

export function OnlineResults({ web, rows, offline, filtered, ask, children }: {
  web: ReturnType<typeof useOnlineSearch>; rows: CatalogRow[]; offline: boolean; filtered: boolean;
  ask: (force?: boolean) => void; children: ReactNode;
}) {
  const { visible } = web;
  if (!visible) return <section className="online-results" aria-label={shared('search', 'online_results')}>
    <p className="caption">{shared('search', 'online_prompt')}</p>
    <button className="btn-fluent btn-fill more" onClick={() => ask()}><Globe aria-hidden="true" />{shared('search', 'search_online_btn')}</button>
  </section>;
  const { items, page, busy, failed, stale, cached_at, error, duplicates, has_more } = visible;
  const reason = failed ?? error;
  return <section className="online-results" aria-label={shared('search', 'online_results')}>
    <h3>{shared('search', 'online_results')}{page > 0 && <CountBadge value={rows.length} />}</h3>
    {filtered && !!items.length && <p className="caption">{t('在线结果不受分类筛选影响。', 'The category filter does not apply to online results.')}</p>}
    {stale && !failed && <Notice offline={offline} retry={offline ? undefined : () => ask(true)}>
      {reason && !offline && onlineReason(reason)}
      {cached_at ? fill(t('显示 {{time}} 的缓存结果', 'Showing results cached {{time}}'), { time: formatCheckedAt(cached_at) })
        : t('显示缓存结果', 'Showing cached results')}
    </Notice>}
    {!!rows.length && children}
    {page > 0 && !rows.length && !busy && !failed && <p className="empty" role="status">{items.length
      ? t('已加载的在线结果不在所选平台内。', 'Loaded online results don\'t match the selected platforms.')
      : duplicates ? t('在线结果都已在本地结果中列出。', 'The local results already list every online match.')
      : shared('search', 'no_online_results')}</p>}
    {failed && <Notice retry={() => page ? web.more() : ask()}>{page ? t('后续结果加载失败，已保留当前列表。', 'Couldn\'t load more. The current list is kept. ') : ''}{onlineReason(failed)}</Notice>}
    {reason === 'rate_limited' && <AccountEntry project />}
    {busy ? <Loading>{shared('search', 'online_searching')}</Loading>
      : !failed && has_more && <button className="btn-fluent btn-fill more" onClick={web.more}>{t('加载更多在线结果', 'Load more online results')}</button>}
  </section>;
}

function boardReason(error: BoardError) {
  const key = error === 'rate-limited' ? 'error_rate_limited' : `error_${error}` as const;
  return shared('trends', key);
}

/** Freshness, failure and empty state of the board, kept apart from its rows. */
export function TrendStatus({ trends, offline }: { trends: ReturnType<typeof useTrends>; offline: boolean }) {
  const { board, loading, failure, missing, enriching } = trends;
  const at = board?.cached_at ? formatCheckedAt(board.cached_at) : undefined;
  // A failed refresh explains itself above the list it could not replace.
  const reason = failure ?? (board?.stale ? board.error_kind ?? 'unavailable' : undefined);
  return <>
    {reason && !loading && <Notice retry={trends.refresh} offline={offline}>
      {offline ? t('当前离线。', 'Offline. ') : boardReason(reason) + t('', ' ')}
      {board && (at ? fill(t('显示 {{time}} 的榜单。', 'Showing the board from {{time}}.'), { time: at }) : shared('trends', 'stale_notice'))}
    </Notice>}
    {!reason && at && !loading && <p className="caption board-time">{fill(t('榜单取自 {{time}}', 'Board from {{time}}'), { time: at })}</p>}
    {loading && <Loading>{board ? t('正在刷新榜单…', 'Refreshing the board…') : t('正在读取榜单…', 'Loading the board…')}</Loading>}
    {board && !board.items.length && !loading && !reason && <p className="empty" role="status">{shared('trends', 'empty_title')}</p>}
    {!!missing.length && !enriching && <Notice retry={offline ? undefined : trends.fillMissing}>
      {fill(t('{{count}} 个仓库的信息加载失败', 'Couldn\'t load details for {{count}} repositories'), { count: missing.length })}
    </Notice>}
  </>;
}

export function UnknownPlatforms({ facts }: { facts: ReturnType<typeof usePlatforms> }) {
  return facts.failed.length ? <Notice retry={facts.retry}>
    {fill(t('{{count}} 个项目的平台未能确认', 'Couldn\'t confirm platforms for {{count}} projects'), { count: facts.failed.length })}
  </Notice> : null;
}
