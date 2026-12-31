import { useEffect, useRef, useState } from 'react';
import { catalog } from './catalog';
import type { CatalogRow, StartupSnapshot } from './commands';

export function useFavorites(snapshot?: StartupSnapshot) {
  const [apps, setApps] = useState<CatalogRow[]>();
  const [readFailed, setReadFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [pending, setPending] = useState(new Set<string>());
  const [failed, setFailed] = useState(new Set<string>());
  const writing = useRef(new Set<string>());
  const revision = useRef(0);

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
  }, [snapshot, attempt, pending]);

  async function toggle(app: CatalogRow) {
    const id = app.id;
    if (!apps || writing.current.has(id)) return;
    // A snapshot started before this transaction cannot supersede its receipt.
    revision.current++;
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
        return saved ? [app, ...rest] : rest;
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
