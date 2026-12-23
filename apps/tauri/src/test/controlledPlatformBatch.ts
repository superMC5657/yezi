import type { PlatformLiteBatchItem, PlatformsLiteResult } from '../services/api';

/** Convert controlled per-row fixture responses into one simulated Core reply. */
export async function controlledPlatformBatch(
  ids: string[],
  resolveRow: (id: string) => Promise<PlatformsLiteResult>,
): Promise<PlatformLiteBatchItem[]> {
  return Promise.all(ids.map(async (id): Promise<PlatformLiteBatchItem> => {
    try {
      const result = await resolveRow(id);
      const outcome = result.is_stale ? 'temporary_other' : result.platforms.length ? 'known' : 'confirmed_other';
      return { id, input_ids: [id], outcome, result };
    } catch (error) {
      return { id, input_ids: [id], outcome: 'temporary_other', error: String(error) };
    }
  }));
}
