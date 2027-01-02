import { useEffect, useRef, useState } from 'react';
import { project, type ReadmePage } from './project';

/**
 * The stored text first, then the checked one. `refreshes` counts explicit refreshes, which ask again even
 * within the cache lifetime. `stamp` changes when a detail was stored: some hosts only send the text with it.
 */
export function useReadme({ id, online, refreshes, revision, stamp }: {
  id: string; online: boolean; refreshes: number; revision?: string; stamp: number | null;
}) {
  const [page, setPage] = useState<ReadmePage>();
  const [loading, setLoading] = useState(true);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  // Stored text may be replaced while a refresh is running. Wait for the same request instead of sending another.
  const manual = useRef<{ count: number; request?: Promise<ReadmePage> }>({ count: 0 });
  useEffect(() => {
    if (revision === undefined) return;
    let current = true;
    setLoading(true);
    setFailed(false);
    async function read() {
      const local = await project.readme(id, 'cached').catch(() => undefined);
      if (!current) return;
      if (local?.app_id === id) setPage(shown => keep(shown, local));
      const refresh = refreshes > manual.current.count;
      if (!online && !refresh) return setFailed(!local);
      if (refresh) manual.current.request ??= project.readme(id, 'refresh');
      const latest = await (refresh ? manual.current.request! : project.readme(id, 'normal'));
      if (!current) return;
      if (refresh) manual.current = { count: refreshes };
      if (latest.app_id !== id) setFailed(true);
      else setPage(shown => keep(shown, latest));
    }
    read().catch(() => {
      if (!current) return;
      manual.current = { count: refreshes };
      setFailed(true);
    }).finally(() => { if (current) setLoading(false); });
    return () => { current = false; };
  }, [id, online, refreshes, revision, stamp, attempt]);
  return { page, loading, failed, retry: () => setAttempt(value => value + 1) };
}

/** Text already on screen outlives an answer that could not read any. */
function keep(shown: ReadmePage | undefined, next: ReadmePage): ReadmePage {
  if (!shown?.variants.length || next.variants.length || !next.failure && !next.unchecked) return next;
  return { ...next, variants: shown.variants, kept: shown.variants.map(row => row.lang) };
}
