import { useMemo } from 'react';
import { PLATFORM_IDS } from '../../lib/platformFilter';
import type { AppSummary } from '../../types';

/** Keep the local membership key for refresh; don't send it over IPC when all platforms are selected. */
export function useCatalogFeedFilter(apps: readonly AppSummary[], selectedPlatforms?: ReadonlySet<string>) {
  const includeAll = selectedPlatforms !== undefined && PLATFORM_IDS.every(id => selectedPlatforms.has(id));
  const catalog = useMemo(() => {
    const ids = apps.map(app => app.id.toLowerCase()).sort();
    return { ids, key: ids.join('\n') };
  }, [apps]);
  return useMemo(() => ({
    allowedIds: includeAll ? undefined : catalog.ids,
    key: includeAll ? `all:\n${catalog.key}` : `subset:\n${catalog.key}`,
  }), [catalog, includeAll]);
}
