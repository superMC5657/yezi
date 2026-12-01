import { resolveVerifiedBadgeVariant } from './VerifiedBadge';
import { isAppCataloged } from '../utils/appHelper';

/**
 * 移入收录入口状态（富卡与详情顶栏共用）：
 * - `official`：精选收录库行（蓝标或远端目录），不提供入口；
 * - `moved_in`：已在收录页（本地库黄标、草稿行或收录草稿已存在）；
 * - `available`：未收录，可移入收录。
 */
export type MoveInState = 'official' | 'moved_in' | 'available';

/**
 * 判定移入收录入口状态。精选收录库优先判定：转正归档的草稿 id 仍在 `customIds` 中，
 * 先排除远端目录行才不会把精选应用误判为已移入。
 */
export function resolveMoveInState(
  app: {
    category?: string | null;
    is_cataloged?: unknown;
    is_verified?: unknown;
    source?: unknown;
    status?: unknown;
  },
  isCustomExisting: boolean,
): MoveInState {
  const variant = resolveVerifiedBadgeVariant(app);
  if (variant === 'verified') return 'official';
  const isCustomRow = app.source === 'custom';
  if (variant !== 'local' && !isCustomRow && isAppCataloged(app)) return 'official';
  if (variant === 'local' || isCustomRow || isCustomExisting) return 'moved_in';
  return 'available';
}
