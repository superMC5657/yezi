/** 收录条目写入成功后的轻提示；列表没能刷新时一并说明。 */
import type { TFunction } from 'i18next';
import type { ShowToast } from '../../types';

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function reportCommitted(
  t: TFunction,
  notify: ShowToast | undefined,
  key: 'pending.saved' | 'pending.collected' | 'pending.marked_submitted' | 'custom.moved_in'
    | 'pending.deleted' | 'pending.reverted' | 'pending.withdrawn',
  id: string,
  refreshFailure: { error: unknown } | null,
): void {
  const message = t(key, { id });
  if (refreshFailure) {
    notify?.(`${message} ${t('pending.refresh_failed', { error: errorMessage(refreshFailure.error) })}`, 'warning');
  } else {
    const info = key === 'pending.deleted' || key === 'pending.reverted' || key === 'pending.withdrawn';
    notify?.(message, info ? 'info' : 'success');
  }
}
