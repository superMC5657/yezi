import { useContext, useEffect, useSyncExternalStore } from 'react';
import { catalog, type RowAction } from './catalog';
import { Revision } from './revision';
import { Platform } from './project';

// What can be done with the current release of a project. The detail page and every row share one answer,
// which the core works out from details stored on this device.
let scope: string | undefined;
let known: ReadonlyMap<string, RowAction | null> = new Map();
const asked = new Set<string>();
const listeners = new Set<() => void>();
const BATCH = 96;

function enter(next: string) {
  if (next === scope) return;
  scope = next;
  known = new Map();
  asked.clear();
}

function store(at: string, rows: [string, RowAction | null][]) {
  if (at !== scope || !rows.length) return;
  known = new Map([...known, ...rows]);
  for (const notify of listeners) notify();
}

/** The detail page has just read this project. */
export function setAction(at: string, id: string, action: RowAction | null) {
  enter(at);
  asked.add(id);
  if (known.get(id) !== action) store(at, [[id, action]]);
}

function subscribe(notify: () => void) {
  listeners.add(notify);
  return () => { listeners.delete(notify); };
}

export function useActions(ids: string[]) {
  const at = useContext(Revision);
  const enabled = !!useContext(Platform)?.apk_download;
  const list = ids.join('\n');
  useEffect(() => {
    if (!enabled) return;
    enter(at);
    const missing = list.split('\n').filter(id => id && !asked.has(id));
    for (let start = 0; start < missing.length; start += BATCH) {
      const batch = missing.slice(start, start + BATCH);
      batch.forEach(id => asked.add(id));
      catalog.actions(batch).then(rows => {
        // A page opened meanwhile knows better than this earlier read.
        store(at, batch.map((id, index) => [id, rows[index] ?? null] as [string, RowAction | null]).filter(([id]) => !known.has(id)));
      }, () => { if (at === scope) batch.forEach(id => asked.delete(id)); });
    }
  }, [at, enabled, list]);
  const rows = useSyncExternalStore(subscribe, () => known);
  return (id: string) => enabled && scope === at ? rows.get(id) ?? null : null;
}
