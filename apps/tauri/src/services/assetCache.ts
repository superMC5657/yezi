/**
 * 远端图片收敛与内存缓存（仅真实 Tauri 运行时生效；jsdom 与 Demo 预览直出原链）。
 * Markdown HTML 未命中的图片先置透明占位，再由后端代理获取并渐进回填 `data:` URI。
 */
import { tauriApi } from './api';
import { isResolvedLocalAssetUrl, isVersionedAssetUrl } from './localAssetUrl';
import { isCacheableAssetUrl, prepareMarkdownImages, useMarkdownImages, type MarkdownImageSource } from './markdownImages';
import { isRealTauriRuntime } from './tauriRuntime';

export { ASSET_PLACEHOLDER_SRC } from './markdownImages';

const MAX_ENTRIES_PER_FORMAT = 120;
const MAX_LEGACY_PAYLOAD_CHARS = 48 * 1024 * 1024;
const MAX_PROTOCOL_MAPPING_CHARS = 256 * 1024;
const MAX_REMOTE_KEY_CHARS = 8 * 1024;
// Combined cap: 240 entries and 48 Mi + 120×8 Ki + 256 Ki characters.
// Legacy preserves its previous payload-only budget; protocol counts both strings.
type AssetMemo = {
  values: Map<string, string>;
  chars: number;
  limit: number;
  countKey: boolean;
};
const legacyMemo: AssetMemo = { values: new Map(), chars: 0, limit: MAX_LEGACY_PAYLOAD_CHARS, countKey: false };
const protocolMemo: AssetMemo = { values: new Map(), chars: 0, limit: MAX_PROTOCOL_MAPPING_CHARS, countKey: true };
const inflightAssetPromises = new Map<string, Promise<string>>();
let assetSession = 0;

/** 动态徽章：由后端提供短时内存缓存，前端不进长驻内存缓存。 */
function isDynamicAssetUrl(url: string): boolean {
  const lower = url.toLowerCase();
  return (
    lower.includes('shields') ||
    lower.includes('camo') ||
    lower.includes('badge') ||
    lower.includes('workflow')
  );
}

function cost(memo: AssetMemo, url: string, uri: string): number {
  return uri.length + (memo.countKey ? url.length : 0);
}

function unlink(memo: AssetMemo, key: string): void {
  const old = memo.values.get(key);
  if (old === undefined) return;
  memo.values.delete(key);
  memo.chars -= cost(memo, key, old);
}

function remember(url: string, uri: string): void {
  const memo = isVersionedAssetUrl(uri) ? protocolMemo : legacyMemo;
  const chars = cost(memo, url, uri);
  if (url.length > MAX_REMOTE_KEY_CHARS || chars > memo.limit) return;
  unlink(legacyMemo, url);
  unlink(protocolMemo, url);
  memo.values.set(url, uri);
  memo.chars += chars;
  while (memo.values.size > MAX_ENTRIES_PER_FORMAT || memo.chars > memo.limit) {
    const oldest = memo.values.keys().next().value;
    if (oldest === undefined) break;
    unlink(memo, oldest);
  }
}

function touch(memo: AssetMemo, key: string): string | undefined {
  const value = memo.values.get(key);
  if (value === undefined) return undefined;
  memo.values.delete(key);
  memo.values.set(key, value);
  return value;
}

/** 同步查内存缓存（0ms 首屏直填用）。 */
export function getSyncCachedAssetUri(url: string | null | undefined): string | undefined {
  if (!url) return undefined;
  const key = url.trim();
  return touch(protocolMemo, key) ?? touch(legacyMemo, key);
}

/** 解析远端图片为 `data:` URI（同 URL 并发去重），非真实运行时或非候选 URL 原样返回；真实运行时失败返回空串以防 WebView 直连。 */
export function resolveCachedAssetUri(url: string, appId?: string): Promise<string> {
  const key = url.trim();
  if (!key || !isRealTauriRuntime() || !isCacheableAssetUrl(key)) {
    return Promise.resolve(url);
  }
  const isDynamic = isDynamicAssetUrl(key);
  if (!isDynamic) {
    const hit = getSyncCachedAssetUri(key);
    if (hit) return Promise.resolve(hit);
  }
  const inflight = inflightAssetPromises.get(key);
  if (inflight) return inflight;
  const session = assetSession;
  const p = tauriApi
    .fetchOrCacheAssetUrl(key, appId ?? '')
    .then((res) => {
      if (session !== assetSession) return '';
      if (typeof res === 'string' && isResolvedLocalAssetUrl(res)) {
        if (!isDynamic) remember(key, res);
        return res;
      }
      return '';
    })
    .catch(() => '')
    .finally(() => {
      if (inflightAssetPromises.get(key) === p) inflightAssetPromises.delete(key);
    });
  inflightAssetPromises.set(key, p);
  return p;
}

function invalidateAssetSession(): void {
  assetSession += 1;
  for (const memo of [protocolMemo, legacyMemo]) {
    memo.values.clear();
    memo.chars = 0;
  }
  inflightAssetPromises.clear();
}

export function __resetAssetCacheForTests(): void {
  invalidateAssetSession();
}

if (typeof window !== 'undefined') {
  window.addEventListener('yezi:oauth-changed', invalidateAssetSession);
}

const desktopImages: MarkdownImageSource = {
  cached: getSyncCachedAssetUri,
  resolve: resolveCachedAssetUri,
  sessionEvent: 'yezi:oauth-changed',
};

/** 首屏同步处理 Markdown HTML，命中桌面端内存缓存的图片直接替换。 */
export const prepareInitialHtml = (baseHtml: string) => prepareMarkdownImages(baseHtml, getSyncCachedAssetUri);

/** 真实 Tauri 下逐张回填。jsdom 与 Demo 预览直出原链。 */
export const useResolvedMarkdownImages = (baseHtml: string, appId?: string) =>
  useMarkdownImages(baseHtml, appId, isRealTauriRuntime() ? desktopImages : null);
