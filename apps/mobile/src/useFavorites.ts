import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { catalog, withoutDetails } from './catalog';
import type { CatalogRow, StartupSnapshot } from './commands';

const bare = (row: CatalogRow) => row.cataloged === false ? withoutDetails(row) : row;

export function useFavorites(snapshot: StartupSnapshot | undefined, account: number) {
  const [apps, setApps] = useState<CatalogRow[]>();
  const [readFailed, setReadFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [pending, setPending] = useState(new Set<string>());
  const [failed, setFailed] = useState(new Set<string>());
  const writing = useRef(new Set<string>());
  const revision = useRef(0);
  const reader = useRef(account);

  // Hide what another account could read until the list has been read again.
  useLayoutEffect(() => {
    if (reader.current === account) return;
    reader.current = account;
    setApps(rows => rows?.map(bare));
  }, [account]);

  useEffect(() => {
    if (!snapshot || pending.size) return;
    const token = ++revision.current;
    setReadFailed(false);
    catalog.favorites().then(rows => {
      if (revision.current === token) setApps(rows);
    }, () => {
      if (revision.current === token) setReadFailed(true);
    });
    return () => { revision.current++; };
  }, [snapshot, account, attempt, pending]);

  async function toggle(app: CatalogRow) {
    const id = app.id;
    if (!apps || writing.current.has(id)) return;
    // A snapshot started before this transaction cannot supersede its receipt.
    revision.current++;
    const by = reader.current;
    writing.current.add(id);
    setPending(new Set(writing.current));
    setFailed(previous => {
      const next = new Set(previous);
      next.delete(id);
      return next;
    });
    try {
      const saved = await catalog.toggle(id);
      setApps(previous => {
        const rest = (previous ?? []).filter(row => row.id !== id);
        return saved ? [reader.current === by ? app : bare(app), ...rest] : rest;
      });
    } catch {
      setFailed(previous => new Set(previous).add(id));
    } finally {
      writing.current.delete(id);
      setPending(new Set(writing.current));
    }
  }

  return { apps, readFailed, pending, failed, toggle, retry: () => setAttempt(value => value + 1) };
}
