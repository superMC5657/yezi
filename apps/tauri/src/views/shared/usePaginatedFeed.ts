import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';

interface Page<T> {
  items: readonly T[];
  has_more: boolean;
}

interface RemoteFeed<T, P extends Page<T>> {
  scope: string | null;
  load: (page: number, previous?: NoInfer<P>) => Promise<P>;
  itemKey: (item: T) => string;
}

interface LocalFeed<T> {
  scope: string;
  items: readonly T[];
  pageSize: number;
  itemKey: (item: T) => string;
}

interface Session<T, P> {
  scope: string;
  items: readonly T[];
  seen: Set<string>;
  next: number;
  hasMore: boolean;
  loading: boolean;
  error: boolean;
  lastPage?: P;
}

export function usePaginatedFeed<T, P extends Page<T>>(source: RemoteFeed<T, P> | LocalFeed<T>) {
  const local = 'items' in source ? source : null;
  const remote = 'load' in source ? source : null;
  const remoteScope = remote?.scope ?? null;
  const [localState, setLocalState] = useState({ scope: local?.scope, items: local?.items, visible: local?.pageSize ?? 0 });
  let localVisible = localState.visible;
  if (local && (localState.scope !== local.scope || localState.items !== local.items)) {
    const previous = localState.items;
    const extendsPrefix = localState.scope === local.scope && previous &&
      local.items.length >= previous.length &&
      previous.every((row, i) => local.itemKey(row) === local.itemKey(local.items[i]));
    localVisible = extendsPrefix ? localState.visible : local.pageSize;
    setLocalState({ scope: local.scope, items: local.items, visible: localVisible });
  }

  const [result, setResult] = useState<Omit<Session<T, P>, 'seen' | 'next'> | null>(null);
  const sessionRef = useRef<Session<T, P> | null>(null);
  const remoteRef = useRef(remote);
  useLayoutEffect(() => { remoteRef.current = remote; }, [remote]);

  const fetchPage = useCallback((session: Session<T, P>) => {
    const request = remoteRef.current;
    if (!request || session.loading || session.scope !== request.scope) return;
    session.loading = true;
    session.error = false;
    setResult({ ...session });

    const page = session.next;
    request.load(page, session.lastPage).then((response) => {
      if (sessionRef.current !== session) return;
      const appended = response.items.filter((item) => {
        const key = request.itemKey(item);
        if (session.seen.has(key)) return false;
        session.seen.add(key);
        return true;
      });
      session.items = [...session.items, ...appended];
      session.lastPage = { ...session.lastPage, ...response };
      session.next = page + 1;
      session.hasMore = response.has_more;
      session.loading = false;
      setResult({ ...session });
    }, () => {
      if (sessionRef.current !== session) return;
      session.loading = false;
      session.error = true;
      setResult({ ...session });
    });
  }, []);

  // Scope changes and unmount both retire the session, including failed late responses.
  useLayoutEffect(() => {
    if (remoteScope === null) return;
    const session: Session<T, P> = {
      scope: remoteScope, items: [], seen: new Set(), next: 1, hasMore: false, loading: false, error: false,
    };
    sessionRef.current = session;
    fetchPage(session);
    return () => { sessionRef.current = null; };
  }, [remoteScope, fetchPage]);

  const localPageSize = local?.pageSize;
  const loadMore = useCallback(() => {
    if (localPageSize !== undefined) {
      setLocalState((current) => current.items && current.visible < current.items.length
        ? { ...current, visible: current.visible + localPageSize }
        : current);
      return;
    }
    const session = sessionRef.current;
    if (session?.hasMore && !session.error) fetchPage(session);
  }, [fetchPage, localPageSize]);
  const retry = useCallback(() => {
    const session = sessionRef.current;
    if (session?.error) fetchPage(session);
  }, [fetchPage]);

  const current = remoteScope !== null && result?.scope === remoteScope ? result : null;
  const localHasMore = local !== null && localVisible < local.items.length;
  const hasMore = local ? localHasMore : current?.hasMore ?? false;
  const loading = remoteScope !== null && (current?.loading ?? true);
  const error = current?.error ?? false;
  const [sentinel, sentinelRef] = useState<HTMLDivElement | null>(null);
  // Refresh after every accepted page, including pages whose rows all deduplicate.
  const accepted = local ? localVisible : current?.lastPage;
  useEffect(() => {
    if (!sentinel || !hasMore || loading || error || typeof IntersectionObserver === 'undefined') return;
    let observing = true;
    const observer = new IntersectionObserver(
      (entries) => {
        if (observing && entries.some((entry) => entry.isIntersecting)) loadMore();
      },
      { root: sentinel.closest('.content-area'), rootMargin: '320px 0px' },
    );
    observer.observe(sentinel);
    return () => {
      observing = false;
      observer.disconnect();
    };
  }, [sentinel, hasMore, loading, error, loadMore, accepted, remoteScope]);

  return {
    items: current?.items,
    lastPage: current?.lastPage,
    localVisible,
    hasMore,
    loading,
    error,
    loadMore,
    retry,
    sentinelRef,
  };
}
