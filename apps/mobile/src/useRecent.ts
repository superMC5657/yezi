import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { bare } from './catalog';
import { project } from './project';
import type { CatalogRow, StartupSnapshot } from './commands';

/** Projects opened on this device. A view counts when the user opens it, not when the page is rebuilt. */
export function useRecent(snapshot: StartupSnapshot | undefined, account: number) {
  const [apps, setApps] = useState<CatalogRow[]>([]);
  const [failed, setFailed] = useState(false);
  const revision = useRef(0);
  const reader = useRef(account);

  // Hide what another account could read until the list has been read again.
  useLayoutEffect(() => {
    if (reader.current === account) return;
    reader.current = account;
    setApps(rows => rows.map(bare));
  }, [account]);

  async function send(change?: { open: string } | 'clear') {
    const token = ++revision.current;
    try {
      const rows = await project.recent(change);
      if (token !== revision.current) return;
      setApps(rows);
      setFailed(false);
    } catch {
      if (token === revision.current && change === 'clear') setFailed(true);
    }
  }
  useEffect(() => { if (snapshot) void send(); }, [snapshot, account]);

  return { apps, failed, record: (id: string) => void send({ open: id }), clear: () => void send('clear') };
}

export type Recent = ReturnType<typeof useRecent>;
