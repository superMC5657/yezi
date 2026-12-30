import { useEffect, useState } from 'react';
import { pluginAction, type Snapshot } from '../../services/api/plugins';

/** Keeps the last answer for the same words on screen while a newer revision is being searched. */
export function usePluginSearch(snapshot: Snapshot | undefined, query: string) {
  const [response, set] = useState<{ query: string; revision: number; result?: Snapshot }>();
  const revision = snapshot?.revision;
  const filter = query.trim();
  useEffect(() => {
    if (!filter || revision === undefined) return;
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
  const answer = response?.query === filter ? response : undefined;
  return { result: answer?.result, loading: !answer?.result && answer?.revision !== revision };
}
