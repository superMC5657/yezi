import type { PlatformLiteBatchItem, PlatformsLiteResult } from '../services/api';

/** Convert controlled per-row fixture responses into one simulated Core reply. */
export async function controlledPlatformBatch(
  ids: string[],
  resolveRow: (id: string) => Promise<PlatformsLiteResult>,
): Promise<PlatformLiteBatchItem[]> {
  return Promise.all(ids.map(async (id) => {
    try {
      return { id, input_ids: [id], result: await resolveRow(id) };
    } catch (error) {
      return { id, input_ids: [id], error: String(error) };
    }
  }));
}
