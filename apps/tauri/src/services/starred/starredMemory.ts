/** Star 同步会话内存：记录查询进度、本会话网络同步状态，并在登出/换号时清理私有条目。 */
import { clearPrivateSharedRepoCards, snapshotSharedPrivateRepoIds } from '../repoEnrichCache';
import {
  clearPrivateSearchListCacheEntries,
  clearSearchListCacheNamespace,
} from '../search/searchListCache';

/** 分页缓存命名空间。 */
export const STARRED_CACHE_NAMESPACE = 'starred';
/** 查自己（含私有 Star）的查询键前缀，后接小写登录名。 */
const PRIVATE_QUERY_PREFIX = '@me:';

/** 一次查询：`username` 缺省即查登录账号（`/user/starred`，含私有 Star）；`input` 为当时输入框原文。 */
export interface StarredTarget {
  username?: string;
  key: string;
  input: string;
}

/** 一次查询的进度（切页/切目标回来据此从分页缓存恢复）。 */
export interface StarredQueryMemory {
  target: StarredTarget;
  pages: number;
  hasMore: boolean;
  /** 空页不进分页缓存，恢复时据此跳过。 */
  emptyPages: number[];
}

/** 最近查询过的目标（按查询键，最多 15 个，FIFO）。 */
const MAX_QUERY_MEMORIES = 15;
const queryMemories = new Map<string, StarredQueryMemory>();
let lastQueryKey: string | null = null;
/** 本次会话内与 GitHub 同步过的查询键：只有这些目标的结果写透 L2 快照（未经网络的快照不续期）。 */
const networkSyncedKeys = new Set<string>();
/** 最近一次见到的登录名（`undefined` 为未登录或尚未加载）。 */
let lastSeenLogin: string | undefined;

/** 查自己的缓存键绑定登录名：换账号后不会读到上个账号的私有 Star。 */
export function selfQueryKey(login: string): string {
  return `${PRIVATE_QUERY_PREFIX}${login.toLowerCase()}`;
}

function isPrivateKey(key: string): boolean {
  return key.startsWith(PRIVATE_QUERY_PREFIX);
}

export function rememberQuery(memory: StarredQueryMemory): void {
  const key = memory.target.key;
  queryMemories.delete(key);
  queryMemories.set(key, memory);
  while (queryMemories.size > MAX_QUERY_MEMORIES) {
    const oldest = queryMemories.keys().next().value as string | undefined;
    if (oldest === undefined || oldest === key) break;
    queryMemories.delete(oldest);
    networkSyncedKeys.delete(oldest);
  }
  lastQueryKey = key;
}

export function getQueryMemory(key: string): StarredQueryMemory | undefined {
  return queryMemories.get(key);
}

export function getLastQueryMemory(): StarredQueryMemory | undefined {
  return lastQueryKey ? queryMemories.get(lastQueryKey) : undefined;
}

export function markNetworkSynced(key: string): void {
  networkSyncedKeys.add(key);
}

/** 续页回退后停止整份快照写入，直到首页重新同步。 */
export function invalidateNetworkSync(key: string): void {
  networkSyncedKeys.delete(key);
}

export function isNetworkSynced(key: string): boolean {
  return networkSyncedKeys.has(key);
}

type PrivateClearListener = (ids: ReadonlySet<string>) => void;
const privateClearListeners = new Set<PrivateClearListener>();

/** 在私有标记被清空之前，让可见的公开查询也能清除后来转私的仓库。 */
export function subscribePrivateStarredClear(listener: PrivateClearListener): () => void {
  privateClearListeners.add(listener);
  return () => { privateClearListeners.delete(listener); };
}

/** 清除所有 `@me:` 私有查询记忆及关联的私有缓存条目。 */
export function forgetPrivateStarredQueries(): void {
  const privateIds = snapshotSharedPrivateRepoIds();
  for (const listener of privateClearListeners) listener(privateIds);
  clearSearchListCacheNamespace(STARRED_CACHE_NAMESPACE, PRIVATE_QUERY_PREFIX);
  clearPrivateSearchListCacheEntries();
  clearPrivateSharedRepoCards();
  for (const key of [...queryMemories.keys()]) {
    if (isPrivateKey(key)) queryMemories.delete(key);
  }
  for (const key of [...networkSyncedKeys]) {
    if (isPrivateKey(key)) networkSyncedKeys.delete(key);
  }
  if (lastQueryKey !== null && isPrivateKey(lastQueryKey)) lastQueryKey = null;
}

/** 退出或切换账号时清理私有缓存并返回 true，首次登录和同账号刷新不影响在途请求。 */
export function noteStarredLogin(login: string | undefined): boolean {
  const prev = lastSeenLogin;
  lastSeenLogin = login?.trim().toLowerCase() || undefined;
  if (!prev || prev === lastSeenLogin) return false;
  forgetPrivateStarredQueries();
  return true;
}

/** 测试用：清掉全部会话内存。 */
export function resetStarredMemory(): void {
  queryMemories.clear();
  lastQueryKey = null;
  networkSyncedKeys.clear();
  lastSeenLogin = undefined;
}
