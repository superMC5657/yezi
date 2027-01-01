import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { LITE_TARGET_CAP } from '../../tauri/src/lib/platformFilter';
import type { CatalogRow, StartupSnapshot } from './commands';
import {
  discover, onlineError, type Board, type BoardError, type BrowsePage, type Categories, type HistoryChange,
  type LocalFilter, type OnlineError, type OnlinePage, type PlatformRow, type TrendBoard, type TrendRow,
} from './discover';
import type { PlatformId } from '../../tauri/src/lib/platformFilter';

/** Local lists. A reply only lands while the filter that asked for it is still selected. */
export function useLocal(filter: LocalFilter | undefined, revision: StartupSnapshot['apps'], savedPage: number) {
  const key = filter && JSON.stringify(filter);
  const [result, setResult] = useState<BrowsePage & { key: string; page: number }>();
  const [request, setRequest] = useState<{ key?: string; page: number; attempt: number }>({ page: 1, attempt: 0 });
  const [settled, settle] = useState<{ token: object; failed: boolean }>();
  const visible = key !== undefined && result?.key === key ? result : undefined;
  const page = request.key === key ? request.page : savedPage;
  const attempt = request.attempt;
  // One identity per query, so loading and failure never describe an earlier one.
  const token = useMemo(() => ({ key, page, attempt, revision }), [key, page, attempt, revision]);

  useEffect(() => {
    if (!token.revision || !token.key) return;
    const wanted = token.key;
    const scope: LocalFilter = JSON.parse(wanted);
    let current = true;
    const timer = window.setTimeout(() => {
      discover.browse({ ...scope, page: token.page }).then(next => {
        if (!current) return;
        setResult({ ...next, key: wanted, page: token.page });
        settle({ token, failed: false });
      }, () => { if (current) settle({ token, failed: true }); });
    }, scope.query && token.page === 1 ? 150 : 0);
    return () => { current = false; window.clearTimeout(timer); };
  }, [token]);

  const active = !!revision && key !== undefined;
  const done = settled?.token === token;
  return {
    visible, page: visible?.page ?? page,
    loading: active && !done, failed: active && done && settled.failed,
    retry: () => setRequest({ key, page, attempt: attempt + 1 }),
    more: () => setRequest({ key, page: (visible?.page ?? 0) + 1, attempt }),
  };
}

/** Category totals for the open panel. */
export function useCategories(platforms: PlatformId[], open: boolean, revision: StartupSnapshot['apps']) {
  const key = platforms.join();
  const [result, setResult] = useState<{ key: string; data: Categories }>();
  useEffect(() => {
    if (!open || !revision) return;
    let current = true;
    discover.categories(key ? key.split(',') as PlatformId[] : []).then(
      data => { if (current) setResult({ key, data }); },
      () => { if (current) setResult(undefined); });
    return () => { current = false; };
  }, [key, open, revision]);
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

interface Online extends Omit<OnlinePage, 'page'> {
  query: string;
  page: number;
  busy?: 'first' | 'more';
  failed?: OnlineError;
}

/** Explicit online search. Pages append by repository ID, and a new query retires every older reply. */
export function useOnlineSearch(query: string, active: boolean, restorePages: number) {
  const [state, setState] = useState<Online>();
  const run = useRef(0);
  const visible = active && state?.query === query ? state : undefined;
  useEffect(() => () => { run.current++; }, []);

  const load = useCallback(async (from: number, to: number, force: boolean) => {
    const ticket = ++run.current;
    const fresh = (prior?: Online): Online => prior?.query === query ? prior
      : { query, page: 0, items: [], has_more: false, duplicates: 0, stale: false, cached_at: null, error: null };
    setState(prior => ({ ...fresh(prior), busy: from === 1 ? 'first' : 'more', failed: undefined }));
    for (let page = from; page <= to; page++) {
      try {
        const next = await discover.online(query, page, force);
        if (ticket !== run.current) return;
        setState(prior => {
          const base = page === 1 ? { ...fresh(), busy: fresh(prior).busy } : fresh(prior);
          const known = new Set(base.items.map(row => row.id));
          const added = next.items.filter(row => !known.has(row.id));
          return {
            ...base, ...next, page,
            items: [...base.items, ...added],
            duplicates: base.duplicates + next.duplicates,
            stale: base.stale || next.stale,
            busy: page < to && next.has_more ? base.busy : undefined, failed: undefined,
          };
        });
        if (!next.has_more) return;
      } catch (error) {
        if (ticket === run.current) {
          setState(prior => ({ ...fresh(prior), busy: undefined, failed: onlineError(error) }));
        }
        return;
      }
    }
  }, [query]);

  // A rebuilt page repeats the loaded pages. The shared cache answers them without a request.
  const restored = useRef(false);
  useEffect(() => {
    if (restored.current || !active) return;
    restored.current = true;
    if (query && restorePages) void load(1, restorePages, false);
  }, [active, query, restorePages, load]);

  return {
    visible,
    start: (force = false) => { if (query) void load(1, 1, force); },
    more: () => { if (visible && !visible.busy) void load(visible.page + 1, visible.page + 1, false); },
  };
}

interface LoadedBoard extends TrendBoard {
  key: string;
}

export function boardKey(board: Board | undefined, language: string) {
  return (board ?? '') + '|' + language.toLowerCase();
}

/** Runs once each time the flag turns on, never on mount. */
function useTurnedOn(flag: boolean, run: () => void) {
  const before = useRef(flag);
  useEffect(() => {
    const turned = flag && !before.current;
    before.current = flag;
    if (turned) run();
  });
}

const without = <T,>(record: Record<string, T>, drop: (key: string) => boolean) =>
  Object.fromEntries(Object.entries(record).filter(([key]) => !drop(key)));

/**
 * Boards are kept by board and language. Late replies and cards land under the key that asked,
 * so they never reorder the board on screen.
 */
export function useTrends({ board, language, active, offline, choose }: {
  board?: Board; language: string; active: boolean; offline: boolean; choose: (board: Board) => void;
}) {
  const [boards, setBoards] = useState<Record<string, LoadedBoard>>({});
  const [pending, setPending] = useState<Record<string, number>>({});
  const [failures, setFailures] = useState<Record<string, BoardError | undefined>>({});
  const [cards, setCards] = useState<Record<string, CatalogRow | null>>({});
  const [enriching, setEnriching] = useState<Record<string, boolean>>({});
  const tickets = useRef<Record<string, number>>({});
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);
  const key = boardKey(board, language);

  const fill = useCallback(async (target: string, of: Board, ids: string[], force: boolean) => {
    if (!ids.length) return;
    setEnriching(value => ({ ...value, [target]: true }));
    const rows = await discover.cards(of, ids, force).catch(() => ids.map(() => null));
    if (!alive.current) return;
    setCards(value => {
      const next = { ...value };
      // A failed refresh keeps the card already on screen.
      ids.forEach((id, i) => { next[id] = rows[i] ?? value[id] ?? null; });
      return next;
    });
    setEnriching(value => ({ ...value, [target]: false }));
  }, []);

  const load = useCallback(async (force: boolean) => {
    const ticket = (tickets.current[key] ?? 0) + 1;
    tickets.current[key] = ticket;
    setPending(value => ({ ...value, [key]: ticket }));
    setFailures(value => ({ ...value, [key]: undefined }));
    let failure: BoardError | undefined;
    try {
      const reply = await discover.board(board, language, force);
      if (!alive.current || tickets.current[key] !== ticket) return;
      const target = boardKey(reply.board, language);
      if (reply.status === 'error') failure = reply.error_kind ?? 'unavailable';
      else {
        setBoards(value => ({ ...value, [target]: { ...reply, key: target } }));
      }
      if (failure) setFailures(value => ({ ...value, [target]: failure }));
      if (!board) {
        setPending(value => ({ ...value, [target]: 0 }));
        choose(reply.board);
      }
    } catch (error) {
      if (!alive.current || tickets.current[key] !== ticket) return;
      setFailures(value => ({ ...value, [key]: error === 'timeout' || error instanceof Error ? 'timeout' : 'unavailable' }));
    }
    setPending(value => ({ ...value, [key]: 0 }));
  }, [key, board, language, choose]);

  const loaded = boards[key];
  const started = pending[key] !== undefined;
  useEffect(() => { if (active && !started) void load(false); }, [active, started, load]);
  // Forgetting that a failed board was asked for loads it again once it is on screen.
  useTurnedOn(!offline, () => {
    setPending(value => without(value, id => !!failures[id]));
    setCards(value => without(value, id => value[id] === null));
  });
  useTurnedOn(active, () => setPending(value => without(value, id => !!failures[id] && !boards[id])));

  const rows = useMemo(() => loaded?.items.map((row): TrendRow => {
    const card = row.needs_card ? cards[row.id] : undefined;
    // Rank facts always come from the board, the rest from the shared card.
    return card ? { ...row, ...card, stars: row.stars || card.stars, needs_card: false } : row;
  }), [loaded, cards]);
  // A card already tried stays as it is until the user retries it.
  const wanted = active && !offline && !enriching[key]
    ? loaded?.items.filter(row => row.needs_card && cards[row.id] === undefined).map(row => row.id).join() : '';
  useEffect(() => {
    if (wanted && loaded) void fill(loaded.key, loaded.board, wanted.split(','), false);
  }, [wanted, loaded, fill]);
  const missing = rows?.filter(row => row.needs_card && cards[row.id] === null) ?? [];
  return {
    board: loaded, rows,
    loading: !!pending[key], failure: failures[key], enriching: !!enriching[key], missing,
    refresh: () => void load(true),
    fillMissing: () => { if (loaded) void fill(loaded.key, loaded.board, missing.map(row => row.id), true); },
  };
}

type Fact = PlatformRow | 'pending' | 'failed';

/**
 * Platforms looked up after a list is shown. Facts belong to a repository ID, not to a list,
 * so a late batch only fills its own rows. One batch runs at a time.
 */
export function usePlatforms(rows: CatalogRow[], enabled: boolean, offline: boolean, revision: unknown) {
  const [facts, setFacts] = useState<{ revision: unknown; map: Record<string, Fact> }>({ revision, map: {} });
  const map = useMemo(() => facts.revision === revision ? facts.map : {}, [facts, revision]);
  useTurnedOn(!offline, () => setFacts(value => ({ ...value, map: without(value.map, id => value.map[id] === 'failed') })));
  const unknown = (row: CatalogRow) => row.platform_state === 'unknown';
  const wanted = rows.filter(unknown).map(row => row.id);
  const busy = Object.values(map).includes('pending');
  const batch = enabled && !busy ? wanted.filter(id => !map[id]).slice(0, LITE_TARGET_CAP).join('\n') : '';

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
  useEffect(() => { if (batch) void look(batch.split('\n'), false); }, [batch, look]);

  const merge = useCallback((row: CatalogRow): CatalogRow => {
    const fact = map[row.id];
    return row.platform_state === 'unknown' && typeof fact === 'object'
      ? { ...row, platforms: fact.platforms, platform_state: fact.state } : row;
  }, [map]);
  const failed = wanted.filter(id => map[id] === 'failed');
  return {
    merge,
    failed,
    retry: () => { if (!busy) void look(failed.slice(0, LITE_TARGET_CAP), true); },
  };
}
