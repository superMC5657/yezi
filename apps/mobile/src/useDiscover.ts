import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { LITE_TARGET_CAP } from '../../tauri/src/lib/platformFilter';
import type { CatalogRow, StartupSnapshot } from './commands';
import {
  discover, fetchError, unconfirmed, type Board, type BrowsePage, type CardReply, type Categories, type FetchError,
  type FoundPlatforms, type HistoryChange, type LocalFilter, type OnlineMode, type OnlinePage, type PlatformRow,
  type TrendBoard, type TrendRow,
} from './discover';
import type { PlatformId } from '../../tauri/src/lib/platformFilter';

interface Token {
  key?: string;
  page: number;
  attempt: number;
  revision: StartupSnapshot['apps'];
  found: FoundPlatforms[];
}

/** The requests differ only in the platforms found meanwhile. */
const sameRequest = (a: Token, b: Token) =>
  a.key === b.key && a.page === b.page && a.attempt === b.attempt && a.revision === b.revision;

const beforePlatforms = (filter: LocalFilter) => JSON.stringify({ ...filter, platforms: [] });

/**
 * Local lists. A reply only lands while the filter that asked for it is still selected.
 * Platforms found later are sent along, and the list on screen stays until the core has applied them.
 */
export function useLocal(
  filter: LocalFilter | undefined, found: FoundPlatforms[], revision: StartupSnapshot['apps'], savedPage: number,
) {
  const key = filter && JSON.stringify(filter);
  const [result, setResult] = useState<BrowsePage & { key: string; base: string; page: number }>();
  const [request, setRequest] = useState<{ key?: string; page: number; attempt: number }>({ page: 1, attempt: 0 });
  const [settled, settle] = useState<{ token: Token; failed: boolean }>();
  const visible = key !== undefined && result?.key === key ? result : undefined;
  // Totals ignore the platform filter, so they stay while only that filter changes.
  const totals = filter && result?.base === beforePlatforms(filter) ? result : undefined;
  const page = request.key === key ? request.page : savedPage;
  const attempt = request.attempt;
  // One identity per query, so loading and failure never describe an earlier one.
  const token = useMemo((): Token => ({ key, page, attempt, revision, found }), [key, page, attempt, revision, found]);

  useEffect(() => {
    if (!token.revision || !token.key) return;
    const wanted = token.key;
    const scope: LocalFilter = JSON.parse(wanted);
    let current = true;
    const timer = window.setTimeout(() => {
      discover.browse({ ...scope, page: token.page, found: token.found }).then(next => {
        if (!current) return;
        setResult({ ...next, key: wanted, base: beforePlatforms(scope), page: token.page });
        settle({ token, failed: false });
      }, () => { if (current) settle({ token, failed: true }); });
    }, scope.query && token.page === 1 ? 150 : 0);
    return () => { current = false; window.clearTimeout(timer); };
  }, [token]);

  const active = !!revision && key !== undefined;
  const done = settled?.token === token;
  const quiet = !!settled && !settled.failed && sameRequest(settled.token, token);
  return {
    visible, totals, page: visible?.page ?? page,
    loading: active && !done && !quiet, failed: active && done && settled.failed,
    retry: () => setRequest({ key, page, attempt: attempt + 1 }),
    more: () => setRequest({ key, page: (visible?.page ?? 0) + 1, attempt }),
  };
}

/** Category totals for the open panel. */
export function useCategories(platforms: PlatformId[], found: FoundPlatforms[], open: boolean, revision: StartupSnapshot['apps']) {
  const key = platforms.join();
  const [result, setResult] = useState<{ key: string; data: Categories }>();
  useEffect(() => {
    if (!open || !revision) return;
    let current = true;
    discover.categories(key ? key.split(',') as PlatformId[] : [], found).then(
      data => { if (current) setResult({ key, data }); },
      () => { if (current) setResult(undefined); });
    return () => { current = false; };
  }, [key, found, open, revision]);
  return result?.key === key ? result.data : undefined;
}

/** Every edit runs after the previous one and replies with the whole list. Only the last reply counts. */
export function useSearchHistory(active: boolean) {
  const [items, setItems] = useState<string[]>([]);
  const [failed, setFailed] = useState(false);
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const latest = useRef(0);
  const change = useCallback((edit?: HistoryChange) => {
    const ticket = ++latest.current;
    queue.current = queue.current.then(() => discover.history(edit)).then(list => {
      if (ticket === latest.current) { setItems(list); setFailed(false); }
    }, () => { if (ticket === latest.current) setFailed(!!edit); });
  }, []);
  useEffect(() => { if (active) change(); }, [active, change]);
  return {
    items, failed,
    record: useCallback((query: string) => { if (query.trim()) change({ record: query.trim() }); }, [change]),
    remove: (query: string) => change({ remove: query }),
    clear: () => change('clear'),
  };
}

interface Online extends Omit<OnlinePage, 'revalidate'> {
  query: string;
  /** Catalog revision the rows were compared with. */
  catalog: number;
  busy?: 'first' | 'more';
  failed?: { page: number; error: FetchError };
}

/** Adds one page. The notice keeps the time of the oldest stale page and the first reason. */
function append(base: Online, next: OnlinePage): Online {
  const known = new Set(base.items.map(row => row.id));
  const times = [base, next].flatMap(page => page.stale && page.cached_at ? [page.cached_at] : []);
  return {
    ...base, page: next.page, has_more: next.has_more,
    items: [...base.items, ...next.items.filter(row => !known.has(row.id))],
    duplicates: base.duplicates + next.duplicates,
    stale: base.stale || next.stale,
    cached_at: times.length ? Math.min(...times) : null,
    error: base.error ?? next.error,
  };
}

/** Explicit online search. Pages append by repository ID, and a new query retires every older reply. */
export function useOnlineSearch({ query, active, restorePages, catalog, account }: {
  query: string; active: boolean; restorePages: number; catalog: number; account: number;
}) {
  const [state, setState] = useState<Online>();
  const run = useRef(0);
  const visible = active && state?.query === query ? state : undefined;
  useEffect(() => () => { run.current++; }, []);
  const blank = useMemo((): Online => ({
    query, catalog, page: 0, items: [], has_more: false, duplicates: 0, stale: false, cached_at: null, error: null,
  }), [query, catalog]);

  const load = useCallback(async (from: number, to: number, mode: OnlineMode) => {
    const ticket = ++run.current;
    const own = (prior?: Online) => prior?.query === query ? prior : blank;
    setState(prior => ({ ...own(prior), busy: from === 1 ? 'first' : 'more', failed: undefined }));
    for (let page = from, more = true; more; page++) {
      let next: OnlinePage;
      try {
        next = await discover.online(query, page, mode);
      } catch (error) {
        if (ticket !== run.current) return;
        setState(prior => mode !== 'stored' ? { ...own(prior), busy: undefined, failed: { page, error: fetchError(error) } }
          // The restored list ends where the cache does.
          : prior?.page ? { ...prior, busy: undefined } : undefined);
        return;
      }
      if (ticket !== run.current) return;
      more = page < to && next.has_more;
      const busy = more ? 'first' : undefined;
      setState(prior => ({ ...append(page === 1 ? blank : own(prior), next), busy }));
      if (!next.revalidate || more) continue;
      // The cached page is already on screen, so this request replaces it in silence.
      const first = (prior?: Online) => ticket === run.current && prior?.query === query && prior.page === 1;
      discover.online(query, 1, 'revalidate').then(
        fresh => setState(prior => first(prior) ? append(blank, fresh) : prior),
        error => setState(prior => prior && first(prior) ? { ...prior, stale: true, error: fetchError(error) } : prior));
    }
  }, [query, blank]);

  // A rebuilt page shows the pages it had loaded, as far as the cache still holds them.
  const restored = useRef(false);
  useEffect(() => {
    if (restored.current || !active) return;
    restored.current = true;
    if (query && restorePages) void load(1, restorePages, 'stored');
  }, [active, query, restorePages, load]);

  // The core has already removed private lists. Show only what it still returns.
  const reader = useRef(account);
  useLayoutEffect(() => {
    if (reader.current === account) return;
    reader.current = account;
    run.current++;
    setState(undefined);
    if (visible?.page) void load(1, visible.page, 'stored');
  }, [account, visible, load]);

  // After a sync some rows may have become catalog entries that the local results list.
  useEffect(() => {
    if (!visible?.page || visible.busy || visible.catalog === catalog) return;
    const compare = async () => {
      let next = blank;
      for (let page = 1; page <= visible.page; page++) next = append(next, await discover.online(query, page, 'stored'));
      // Rows the cache cannot rebuild stay on screen.
      return next.items.length + next.duplicates >= visible.items.length + visible.duplicates ? next : visible;
    };
    void compare().catch(() => visible).then(({ items, duplicates }) =>
      setState(prior => prior === visible ? { ...prior, catalog, items, duplicates } : prior));
  }, [visible, catalog, query, blank]);

  return {
    visible,
    start: (force = false) => { if (query) void load(1, 1, force ? 'force' : 'cached'); },
    more: () => { if (visible && !visible.busy) void load(visible.page + 1, visible.page + 1, 'cached'); },
    retry: () => { if (visible?.failed) void load(visible.failed.page, visible.failed.page, 'cached'); },
  };
}

interface LoadedBoard extends TrendBoard {
  key: string;
}

export function boardKey(board: Board | undefined, language: string) {
  return (board ?? '') + '|' + language.toLowerCase();
}

/** Runs when the value changes, never on mount. */
function useChange<T>(value: T, run: (value: T) => void) {
  const before = useRef(value);
  useEffect(() => {
    if (before.current === value) return;
    before.current = value;
    run(value);
  });
}

const without = <T,>(record: Record<string, T>, drop: (value: T) => boolean) =>
  Object.fromEntries(Object.entries(record).filter(([, value]) => !drop(value)));

// A large board would outlast the time limit of one call, which would lose the cards already fetched.
const CARD_BATCH = 10;

/** The row with what its card request returned. Rank facts always come from the board. */
function withCard(row: TrendRow, reply?: CardReply): TrendRow {
  if (!reply) return row;
  const { card, error } = reply;
  // A repository that is gone keeps its rank, but nothing known about it still holds.
  if (error === 'not-found') return { ...row, description: '', description_en: undefined,
    platforms: [], platform_state: 'unknown', needs_card: true, card_error: error };
  if (!card) return { ...row, card_error: error };
  return { ...row, ...card, stars: row.stars || card.stars, needs_card: false, card_expired: false, card_error: error };
}

/**
 * Boards are kept by board and language. Late replies and cards land under the key that asked,
 * so they never reorder the board on screen. Every return to a board or to the view asks the core again,
 * which decides whether the cached board is still fresh.
 */
export function useTrends({ board, language, active, offline, catalog, account, choose }: {
  board?: Board; language: string; active: boolean; offline: boolean; catalog: number; account: number;
  choose: (board: Board) => void;
}) {
  const [boards, setBoards] = useState<Record<string, LoadedBoard>>({});
  const [loading, setLoading] = useState<Record<string, boolean>>({});
  const [failures, setFailures] = useState<Record<string, FetchError | undefined>>({});
  const [cards, setCards] = useState<Record<string, CardReply>>({});
  const [enriching, setEnriching] = useState<Record<string, number>>({});
  const [visit, setVisit] = useState(0);
  const asked = useRef<{ key: string; visit: number }>(undefined);
  const tickets = useRef<Record<string, number>>({});
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);
  const key = boardKey(board, language);
  const loaded = boards[key];

  const fill = useCallback(async (target: string, of: Board, ids: string[], force: boolean) => {
    if (!ids.length) return;
    const running = (step: number) => setEnriching(value => ({ ...value, [target]: (value[target] ?? 0) + step }));
    running(1);
    for (let from = 0; from < ids.length; from += CARD_BATCH) {
      const batch = ids.slice(from, from + CARD_BATCH);
      const replies = await discover.cards(of, batch, force)
        .catch(error => batch.map((): CardReply => ({ error: fetchError(error) })));
      if (!alive.current) return;
      setCards(value => {
        const next = { ...value };
        batch.forEach((id, i) => {
          const reply = replies[i] ?? { error: 'unavailable' };
          // A failed refresh keeps the card already on screen.
          next[id] = { card: value[id]?.card, ...reply };
        });
        return next;
      });
    }
    running(-1);
  }, []);

  const load = useCallback(async (force: boolean, quiet: boolean) => {
    const ticket = (tickets.current[key] ?? 0) + 1;
    tickets.current[key] = ticket;
    const current = () => alive.current && tickets.current[key] === ticket;
    if (!quiet) {
      setLoading(value => ({ ...value, [key]: true }));
      setFailures(value => ({ ...value, [key]: undefined }));
    }
    let target = key;
    let failure: FetchError | undefined;
    try {
      const reply = await discover.board(board, language, force);
      if (!current()) return;
      target = boardKey(reply.board, language);
      if (reply.status === 'error') failure = reply.error_kind ?? 'unavailable';
      else {
        setBoards(value => ({ ...value, [target]: { ...reply, key: target } }));
        // The board already carries every card saved since. Only a card it still lacks keeps its reason.
        const due = new Map(reply.items.map(row => [row.id, row.needs_card || row.card_expired]));
        setCards(value => Object.fromEntries(Object.entries(value)
          .filter(([id, card]) => !due.has(id) || (due.get(id) && card.error))));
        // An explicit refresh also covers the repositories outside the catalog.
        if (force && !reply.stale) {
          void fill(target, reply.board, reply.items.filter(row => row.cataloged === false).map(row => row.id), true);
        }
      }
      if (!board) {
        // The chosen board is this reply, unless the user has picked another one meanwhile.
        if (asked.current?.key === key) asked.current.key = target;
        choose(reply.board);
      }
    } catch (error) {
      if (!current()) return;
      failure = fetchError(error);
    }
    setFailures(value => ({ ...value, [target]: failure }));
    setLoading(value => ({ ...value, [key]: false }));
  }, [key, board, language, choose, fill]);

  const again = useCallback(() => {
    setVisit(value => value + 1);
    setCards(value => without(value, card => !!card.error));
  }, []);
  useChange(active, on => { if (on) again(); });
  useChange(offline, off => { if (!off) again(); });
  useChange(catalog, again);
  useChange(account, again);
  useEffect(() => {
    const shown = () => { if (!document.hidden) again(); };
    document.addEventListener('visibilitychange', shown);
    return () => document.removeEventListener('visibilitychange', shown);
  }, [again]);
  useEffect(() => {
    // Offline there is nothing newer than the board on screen.
    if (!active || (asked.current?.key === key && asked.current.visit === visit) || (offline && loaded)) return;
    asked.current = { key, visit };
    if (!loading[key]) void load(false, !!loaded);
  }, [active, visit, key, offline, loaded, loading, load]);

  const rows = useMemo(() => loaded?.items.map(row => withCard(row, cards[row.id])), [loaded, cards]);
  // A card already tried stays as it is until the next visit or an explicit retry.
  const wanted = active && !offline && !enriching[key]
    ? loaded?.items.filter(row => (row.needs_card || row.card_expired) && !cards[row.id]).map(row => row.id).join() : '';
  useEffect(() => {
    if (wanted && loaded) void fill(loaded.key, loaded.board, wanted.split(','), false);
  }, [wanted, loaded, fill]);
  const missing = rows?.filter(row => row.card_error) ?? [];
  const retryable = missing.filter(row => row.card_error !== 'not-found').map(row => row.id);
  return {
    board: loaded, rows,
    loading: !!loading[key], failure: failures[key], enriching: !!enriching[key], missing,
    refresh: () => void load(true, false),
    fillMissing: loaded && retryable.length ? () => void fill(loaded.key, loaded.board, retryable, true) : undefined,
  };
}

type Fact = PlatformRow | 'pending' | 'failed';

/**
 * Platforms looked up after a list is shown. Facts belong to a repository ID, not to a list,
 * so a late batch only fills its own rows. `found` goes to the core, which uses what concerns its catalog.
 */
export function usePlatforms(revision: unknown) {
  const [facts, setFacts] = useState<{ revision: unknown; map: Record<string, Fact> }>({ revision, map: {} });
  const map = useMemo(() => facts.revision === revision ? facts.map : {}, [facts, revision]);
  const forget = useCallback(() => setFacts(value => ({ ...value, map: without(value.map, fact => fact === 'failed') })), []);
  const settled = JSON.stringify(Object.entries(map).flatMap(([id, fact]): FoundPlatforms[] =>
    typeof fact === 'object' ? [{ id, platforms: fact.platforms }] : []));
  const found = useMemo((): FoundPlatforms[] => JSON.parse(settled), [settled]);

  const look = useCallback(async (ids: string[], force: boolean) => {
    const put = (entries: [string, Fact][]) => setFacts(value => value.revision === revision
      ? { revision, map: { ...value.map, ...Object.fromEntries(entries) } }
      : entries.every(([, fact]) => fact === 'pending') ? { revision, map: Object.fromEntries(entries) } : value);
    put(ids.map(id => [id, 'pending']));
    const found = await discover.platforms(ids, force).catch(() => [] as PlatformRow[]);
    const byId = new Map(found.map(row => [row.id, row]));
    put(ids.map(id => {
      const row = byId.get(id);
      return [id, row && row.state !== 'unknown' ? row : 'failed'];
    }));
  }, [revision]);
  const merge = useCallback((row: CatalogRow): CatalogRow => {
    const fact = map[row.id];
    return unconfirmed(row) && typeof fact === 'object'
      ? { ...row, platforms: fact.platforms, platform_state: fact.state } : row;
  }, [map]);
  return { map, found, merge, look, forget };
}

/** Looks up the rows on screen that lack platforms. One batch runs at a time. */
export function usePlatformLookup(
  { map, look, forget }: ReturnType<typeof usePlatforms>, rows: CatalogRow[], enabled: boolean, offline: boolean,
) {
  useChange(offline, off => { if (!off) forget(); });
  const wanted = rows.filter(unconfirmed).map(row => row.id);
  const busy = Object.values(map).includes('pending');
  const batch = enabled && !busy ? wanted.filter(id => !map[id]).slice(0, LITE_TARGET_CAP).join('\n') : '';
  useEffect(() => { if (batch) void look(batch.split('\n'), false); }, [batch, look]);
  const failed = wanted.filter(id => map[id] === 'failed');
  return {
    failed,
    retry: () => { if (!busy) void look(failed.slice(0, LITE_TARGET_CAP), true); },
  };
}
