import { useEffect, useRef, useState } from 'react';
import { project, type ReadmePage } from './project';

/**
 * The stored text first, then the checked one. `refreshes` counts explicit refreshes, which ask again even
 * within the cache lifetime.
 */
export function useReadme({ id, online, refreshes, revision }: {
  id: string; online: boolean; refreshes: number; revision?: string;
}) {
  const [page, setPage] = useState<ReadmePage>();
  const [loading, setLoading] = useState(true);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  // Stored text may be replaced while a refresh is running. Wait for the same request instead of sending another.
  // `again` asks once more after a failed refresh, also on pages that read nothing by themselves.
  const manual = useRef<{ count: number; request?: Promise<ReadmePage>; again?: boolean }>({ count: 0 });
  useEffect(() => {
    if (revision === undefined) return;
    let current = true;
    setLoading(true);
    setFailed(false);
    async function read() {
      const local = await project.readme(id, 'cached').catch(() => undefined);
      if (!current) return;
      if (local?.app_id === id) setPage(shown => keep(shown, local));
      const refresh = refreshes > manual.current.count || !!manual.current.again;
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
  }, [id, online, refreshes, revision, attempt]);
  const retry = () => {
    manual.current = { count: refreshes, again: !online };
    setAttempt(value => value + 1);
  };
  return { page, loading, failed, retry };
}

/** Text already on screen outlives an answer that could not read any. */
function keep(shown: ReadmePage | undefined, next: ReadmePage): ReadmePage {
  if (!shown?.variants.length || next.variants.length || !next.failure && !next.unchecked) return next;
  return { ...next, variants: shown.variants, kept: shown.variants.map(row => row.lang) };
}
