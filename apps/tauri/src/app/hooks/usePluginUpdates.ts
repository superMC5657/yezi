import { useEffect, useState } from 'react';
import { observePlugins, pluginAction, type Snapshot } from '../../services/api/plugins';

/** Number of plugin updates for the sidebar. Re-renders the app only when the number changes. */
export function usePluginUpdates(): number {
  const [count, setCount] = useState(0);
  useEffect(() => {
    let active = true;
    let loading = false;
    let stale = false;
    const read = async () => {
      if (loading) { stale = true; return; }
      loading = true;
      do {
        stale = false;
        try {
          const { updates } = await pluginAction<Snapshot>({ action: 'snapshot' });
          if (active) setCount(updates.length);
        } catch {
          // Keep the last known number. The plugin page reports the failure.
        }
      } while (active && stale);
      loading = false;
    };
    const listener = observePlugins(() => { if (active) void read(); }).catch(() => undefined);
    void listener.then(() => { if (active) void read(); });
    return () => { active = false; void listener.then(stop => stop?.()); };
  }, []);
  return count;
}
