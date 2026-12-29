import { useEffect, useState } from 'react';
import { pluginAction, type Snapshot } from '../../services/api/plugins';

export function usePluginSearch(snapshot: Snapshot, query: string) {
  const [response, set] = useState<{ query: string; revision: number; result?: Snapshot }>();
  const revision = snapshot.revision;
  const filter = query.trim();
  useEffect(() => {
    if (!filter) return;
    let active = true;
    const timer = window.setTimeout(() => {
      void pluginAction<Snapshot>({ action: 'discover', query: filter })
        .then(result => {
          if (active) set({ query: filter, revision, result: result.revision >= revision ? result : undefined });
        }, () => {
          if (active) set({ query: filter, revision });
        });
    }, 120);
    return () => { active = false; window.clearTimeout(timer); };
  }, [filter, revision]);
  if (!filter) return { result: snapshot, loading: false };
  const current = response?.query === filter && response.revision === revision;
  return { result: current ? response.result : undefined, loading: !current };
}
