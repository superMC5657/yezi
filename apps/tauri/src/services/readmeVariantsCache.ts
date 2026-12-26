import type { ReadmeVariant } from './api';
import { normalizeId } from './normalizeId';

// README 变体内存缓存：appId（小写）维度存 variants + mtime，TTL 复用详情 30min。
// 命中且未过期直接复用，不调 getReadmeVariants；语言切换只切 activeMarkdown，不触发重拉。
export const README_VARIANTS_TTL_MS = 30 * 60 * 1000;
const README_VARIANTS_LIMIT = 48;

interface ReadmeVariantsCacheEntry {
  variants: ReadmeVariant[];
  mtime: number;
}

export const readmeVariantsCache = new Map<string, ReadmeVariantsCacheEntry>();

export function rememberVariants(key: string, entry: ReadmeVariantsCacheEntry) {
  readmeVariantsCache.delete(key);
  readmeVariantsCache.set(key, entry);
  if (readmeVariantsCache.size > README_VARIANTS_LIMIT) {
    readmeVariantsCache.delete(readmeVariantsCache.keys().next().value!);
  }
}

export function readmeCacheKey(appId: string): string {
  return normalizeId(appId);
}

/** 清理 README 变体内存缓存（传 appId 精准清理，否则全清）。 */
export function clearReadmeVariantsCache(appId?: string): void {
  if (appId) {
    readmeVariantsCache.delete(readmeCacheKey(appId));
  } else {
    readmeVariantsCache.clear();
  }
}

if (typeof window !== 'undefined') {
  window.addEventListener('yezi:oauth-changed', () => {
    readmeVariantsCache.clear();
  });
}
