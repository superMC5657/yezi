import type { CheckReport } from './checkReport';
import type { HostQuota } from './settings';
import { listen } from '@tauri-apps/api/event';
import type {
  DeveloperProfile,
  FavoriteEntry,
  OAuthDeviceStartResult,
  OAuthPollResult,
  OAuthUser,
  UpdateItem,
  StarAppResult,
  StarredFeedCacheEntry,
  StarredPageResult,
  WatchDismissedEntry,
  WatchedAppEntry,
  WatchUpdatedPayload,
} from '../../types';
import { CMD } from '../api';
import { isTauri, tauriInvoke } from './client';
import { isCatalogedFailClosed } from '../../utils/appHelper';

export async function getFavorites(): Promise<string[]> {
  return tauriInvoke<string[]>(CMD.getFavorites);
}

// 收藏记录（含收录标记）：徽标/富卡标记以记录为准；后端缺席时调用方以空数组计。
export async function getFavoriteEntries(): Promise<FavoriteEntry[]> {
  const rows = await tauriInvoke<FavoriteEntry[]>(CMD.getFavoriteEntries);
  if (!Array.isArray(rows)) return [];
  return rows.filter((r) => r && typeof r.app_id === 'string' && r.app_id.trim() !== '');
}

/** true 表示新增，false 表示已存在；写入失败由 IPC 拒绝。 */
export async function addFavorite(appId: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.addFavorite, { appId });
}

export async function toggleFavorite(appId: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.toggleFavorite, { appId });
}

export async function getDeveloperProfile(developer: string): Promise<DeveloperProfile> {
  return tauriInvoke<DeveloperProfile>(CMD.getDeveloperProfile, { developer });
}

// Star 列表单页：`username` 缺省即当前登录账号（含私有 Star）；缺字段回包按空页计。
// 登录后用 GraphQL 游标同步。匿名查询指定用户时，手动同步仍可带 ETag。
export async function listGithubStarred(
  username: string | undefined,
  page: number,
  perPage: number,
  forceRefresh = false,
): Promise<StarredPageResult> {
  const res = await tauriInvoke<StarredPageResult>(CMD.listGithubStarred, {
    username,
    page,
    perPage,
    forceRefresh,
  });
  const out: StarredPageResult = {
    rows: Array.isArray(res?.rows) ? res.rows : [],
    has_more: res?.has_more === true,
  };
  if (res?.is_stale === true) out.is_stale = true;
  const pickIds = (raw: unknown): string[] =>
    Array.isArray(raw) ? raw.filter((v): v is string => typeof v === 'string' && v.trim() !== '') : [];
  const confirmedOther = pickIds(res?.confirmed_other_ids);
  if (confirmedOther.length > 0) out.confirmed_other_ids = confirmedOther;
  const privateIds = pickIds(res?.private_ids);
  if (privateIds.length > 0) out.private_ids = privateIds;
  return out;
}

// Star 同步快照读：后端缺席或形态不符时按未命中计。
export async function getStarredFeedCache(cacheKey: string): Promise<StarredFeedCacheEntry | null> {
  const row = await tauriInvoke<StarredFeedCacheEntry | null>(CMD.getStarredFeedCache, { cacheKey });
  if (!row || typeof row.payload_json !== 'string' || typeof row.cached_at !== 'number') return null;
  return row;
}

// Star 同步快照写：`ownerScope` 以 `@me:` 开头的快照随登出清除。
export async function saveStarredFeedCache(
  cacheKey: string,
  ownerScope: string,
  payloadJson: string,
): Promise<void> {
  await tauriInvoke(CMD.saveStarredFeedCache, { cacheKey, ownerScope, payloadJson });
}

export async function getWatchedApps(): Promise<WatchedAppEntry[]> {
  const rows = await tauriInvoke<Array<{ app_id?: unknown; is_cataloged?: unknown } | string>>(
    CMD.getWatchedApps,
  );
  if (!Array.isArray(rows)) return [];
  const out: WatchedAppEntry[] = [];
  for (const r of rows) {
    const appId = typeof r === 'string' ? r : r?.app_id;
    if (typeof appId !== 'string' || appId.trim() === '') continue;
    out.push({
      app_id: appId,
      // 读值语义见 isCatalogedFailClosed（utils/appHelper）。
      is_cataloged: isCatalogedFailClosed(
        (r as unknown as { is_cataloged?: unknown } | null)?.is_cataloged,
      ),
    });
  }
  return out;
}

export async function watchApp(appId: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.watchApp, { appId });
}

export async function unwatchApp(appId: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.unwatchApp, { appId });
}

function sanitizeWatchNotifications(rows: unknown): WatchUpdatedPayload[] {
  if (!Array.isArray(rows)) return [];
  return rows.filter(
    (r): r is WatchUpdatedPayload =>
      !!r && typeof r.app_id === 'string' && r.app_id.trim() !== '' && typeof r.version === 'string',
  );
}

// 待处理的关注提醒（后端持久化，重启后可读回）；后端缺席时以空数组计。
export async function getWatchNotifications(): Promise<WatchUpdatedPayload[]> {
  return sanitizeWatchNotifications(await tauriInvoke<WatchUpdatedPayload[]>(CMD.getWatchNotifications));
}

// 检查关注应用的新版本，返回待处理提醒列表。
export async function checkWatchedUpdates(forceRefresh = false): Promise<CheckReport<WatchUpdatedPayload>> {
  const report = await tauriInvoke<CheckReport<WatchUpdatedPayload>>(CMD.checkWatchedUpdates, { forceRefresh });
  return { ...report, items: sanitizeWatchNotifications(report.items) };
}

export async function dismissWatchNotification(appId: string, expectedVersion?: string): Promise<boolean> {
  return tauriInvoke<boolean>(
    CMD.dismissWatchNotification, expectedVersion === undefined ? { appId } : { appId, expectedVersion },
  );
}

// 已确认的关注提醒（规则管理「关注已读」）；后端缺席时以空数组计。
export async function getDismissedWatchNotifications(): Promise<WatchDismissedEntry[]> {
  const rows = await tauriInvoke<WatchDismissedEntry[]>(CMD.getDismissedWatchNotifications);
  if (!Array.isArray(rows)) return [];
  return rows.filter(
    (r) => r && typeof r.app_id === 'string' && r.app_id.trim() !== '' && typeof r.version === 'string',
  );
}

export async function restoreWatchNotification(appId: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.restoreWatchNotification, { appId });
}

export async function onWatchUpdated(
  callback: (payload: WatchUpdatedPayload) => void,
): Promise<() => void> {
  if (!isTauri) return () => {};
  return listen<WatchUpdatedPayload>('yezi://watch-updated', (e) => {
    callback(e.payload);
  });
}

export interface RecoverySnapshot {
  pending?: boolean;
  generation: number;
  oauth_user?: OAuthUser | null;
  cached_updates?: UpdateItem[];
  host_quotas?: HostQuota[];
}

export async function onResyncSnapshot(callback: (snapshot: RecoverySnapshot) => void): Promise<() => void> {
  if (!isTauri) return () => {};
  return listen<RecoverySnapshot>('yezi://resync-snapshot', ({ payload }) => callback(payload));
}

export async function onOAuthExpired(callback: (recovered?: boolean) => void): Promise<() => void> {
  if (!isTauri) return () => {};
  return listen<{ recovered?: boolean } | null>('yezi://oauth-expired', ({ payload }) => {
    callback(payload?.recovered === true);
  });
}

export async function oauthDeviceStart(): Promise<OAuthDeviceStartResult> {
  return tauriInvoke<OAuthDeviceStartResult>(CMD.oauthDeviceStart);
}

export async function oauthDevicePoll(deviceCode: string): Promise<OAuthPollResult> {
  if (!deviceCode || !deviceCode.trim()) {
    throw new Error('设备验证码缺失，请取消后重新点击登录');
  }
  const raw = await tauriInvoke<OAuthPollResult>(CMD.oauthDevicePoll, {
    deviceCode,
  });
  const status =
    raw.status === 'authorized' ||
    raw.status === 'expired' ||
    raw.status === 'denied' ||
    raw.status === 'error'
      ? raw.status
      : 'pending';
  const increment = raw.retry_after_increment_secs;
  if (raw.status === 'pending' && typeof increment === 'number' && Number.isSafeInteger(increment) && increment > 0) {
    return { status, message: raw.message, retry_after_increment_secs: increment };
  }
  return { status, message: raw.message };
}

export async function getOAuthUser(): Promise<OAuthUser | null> {
  return tauriInvoke<OAuthUser | null>(CMD.getOAuthUser);
}

export async function oauthLogout(): Promise<boolean> {
  try {
    return await tauriInvoke<boolean>(CMD.oauthLogout);
  } catch {
    return false;
  }
}

export type RepositoryStar = StarAppResult & { stars: number | null };

export function repositoryStar(appId: string, desired?: boolean): Promise<RepositoryStar> {
  return tauriInvoke<RepositoryStar>(CMD.repositoryStar, { appId, desired });
}

export async function starApp(appId: string): Promise<StarAppResult> {
  return tauriInvoke<StarAppResult>(CMD.starApp, { appId });
}

export async function unstarApp(appId: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.unstarApp, { appId });
}

export async function fetchStarredStatus(appId: string): Promise<boolean> {
  try {
    return await tauriInvoke<boolean>(CMD.fetchStarredStatus, { appId });
  } catch {
    return false;
  }
}

function followArgs(username: string, isOrg?: boolean): { username: string; isOrg?: true } {
  return isOrg ? { username, isOrg: true } : { username };
}

export async function checkGithubFollowing(username: string, isOrg?: boolean): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.checkGithubFollowing, followArgs(username, isOrg));
}

export async function followGithubUser(username: string, isOrg?: boolean): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.followGithubUser, followArgs(username, isOrg));
}

export async function unfollowGithubUser(username: string, isOrg?: boolean): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.unfollowGithubUser, followArgs(username, isOrg));
}
