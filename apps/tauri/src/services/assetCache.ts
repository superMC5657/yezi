/**
 * 远端图片收敛与内存缓存（仅真实 Tauri 运行时生效；jsdom 与 Demo 预览直出原链）。
 * Markdown HTML 未命中的图片先置透明占位，再由后端代理获取并渐进回填 `data:` URI。
 */
import { useCallback, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { splitSrcsetCandidates } from '../utils/sanitize';
import { tauriApi } from './api';
import { isReservedAssetOrigin, isResolvedLocalAssetUrl, isVersionedAssetUrl } from './localAssetUrl';
import { markdownScrollAnchor } from './markdownScrollAnchor';
import { isRealTauriRuntime } from './tauriRuntime';

/** 1×1 透明 GIF：未解析图片的首屏占位，不触发任何网络请求。 */
export const ASSET_PLACEHOLDER_SRC =
  'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7';

const MAX_ENTRIES_PER_FORMAT = 120;
const MAX_LEGACY_PAYLOAD_CHARS = 48 * 1024 * 1024;
const MAX_PROTOCOL_MAPPING_CHARS = 256 * 1024;
const MAX_REMOTE_KEY_CHARS = 8 * 1024;
// Combined cap: 240 entries and 48 Mi + 120×8 Ki + 256 Ki characters.
// Legacy preserves its previous payload-only budget; protocol counts both strings.
const ASSET_RESOLVE_CONCURRENCY = 4;

const PENDING_SRC_ATTR = 'data-yezi-src';
const PENDING_SRCSET_ATTR = 'data-yezi-srcset';
const PROXIED_SRC_ATTR = 'data-yezi-proxied-src';
const PROXIED_SRCSET_ATTR = 'data-yezi-proxied-srcset';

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

function isHttpUrl(url: string): boolean {
  return /^https?:\/\//i.test(url);
}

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

/** 可经后端代理/缓存的远端图片候选（含动态徽章，禁止 WebView 直连）。 */
function isCacheableAssetUrl(url: string): boolean {
  const key = url.trim();
  return isHttpUrl(key) && !isReservedAssetOrigin(key);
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

interface SrcsetCandidate {
  url: string;
  descriptor: string;
}

function parseSrcset(srcset: string): SrcsetCandidate[] {
  return splitSrcsetCandidates(srcset)
    .map((c) => c.trim().split(/\s+/))
    .filter((parts) => parts.length > 0 && parts[0])
    .map((parts) => ({ url: parts[0], descriptor: parts.slice(1).join(' ') }));
}

function buildSrcset(cands: SrcsetCandidate[], map: (url: string) => string): string {
  return cands
    .map((c) => (c.descriptor ? `${map(c.url)} ${c.descriptor}` : map(c.url)))
    .join(', ');
}

interface PreparedMarkdownHtml {
  html: string;
  /** 待后端解析的唯一远端 URL（含与未命中项同组的 srcset 候选）。 */
  pending: string[];
  /** 与净化后的 DOM 图片顺序一致；供讨论中的图片点击还原原链。 */
  originalImageSources: string[];
}

/** 首屏同步处理 Markdown HTML：命中缓存直接替换，未命中置透明占位以防 WebView 直连。 */
export function prepareInitialHtml(baseHtml: string): PreparedMarkdownHtml {
  if (!baseHtml || !baseHtml.includes('<img')) return { html: baseHtml, pending: [], originalImageSources: [] };
  const doc = new DOMParser().parseFromString(baseHtml, 'text/html');
  const pending = new Set<string>();
  const originalImageSources: string[] = [];
  let changed = false;
  for (const img of Array.from(doc.querySelectorAll('img'))) {
    const src = (img.getAttribute('src') || '').trim();
    originalImageSources.push(src);
    if (src && isCacheableAssetUrl(src)) {
      img.setAttribute(PROXIED_SRC_ATTR, '');
      const hit = getSyncCachedAssetUri(src);
      if (hit) {
        img.setAttribute('src', hit);
      } else {
        img.setAttribute(PENDING_SRC_ATTR, src);
        img.setAttribute('src', ASSET_PLACEHOLDER_SRC);
        pending.add(src);
      }
      changed = true;
    }
    const srcset = img.getAttribute('srcset');
    if (srcset) {
      const cands = parseSrcset(srcset);
      const remote = cands.filter((c) => isCacheableAssetUrl(c.url));
      if (remote.length > 0) {
        img.setAttribute(PROXIED_SRCSET_ATTR, '');
        const misses = remote.filter((c) => !getSyncCachedAssetUri(c.url));
        if (misses.length === 0) {
          img.setAttribute('srcset', buildSrcset(cands, (u) => getSyncCachedAssetUri(u) ?? u));
        } else {
          // srcset 优先于 src：未解析前整体摘除，避免浏览器挑中远端候选直连。
          img.setAttribute(PENDING_SRCSET_ATTR, srcset);
          img.removeAttribute('srcset');
          for (const c of remote) pending.add(c.url);
        }
        changed = true;
      }
    }
  }
  return { html: changed ? doc.body.innerHTML : baseHtml, pending: Array.from(pending), originalImageSources };
}

/** DOM 中每张图片只索引一次；下载落定仅触碰引用此 URL 的节点。 */
function bindPendingImages(container: HTMLDivElement) {
  const scrollAnchor = markdownScrollAnchor(container);
  const sourceTargets = new Map<string, HTMLImageElement[]>();
  const srcsetTargets = new Map<string, Array<{ image: HTMLImageElement; candidates: SrcsetCandidate[] }>>();
  const push = <T,>(targets: Map<string, T[]>, key: string, value: T) => {
    const rows = targets.get(key);
    if (rows) rows.push(value);
    else targets.set(key, [value]);
  };

  for (const image of container.querySelectorAll<HTMLImageElement>(`img[${PENDING_SRC_ATTR}], img[${PENDING_SRCSET_ATTR}]`)) {
    const src = image.getAttribute(PENDING_SRC_ATTR);
    if (src) push(sourceTargets, src, image);
    const rawSrcset = image.getAttribute(PENDING_SRCSET_ATTR);
    if (rawSrcset) {
      const candidates = parseSrcset(rawSrcset);
      const target = { image, candidates };
      for (const url of new Set(candidates.map(c => c.url).filter(isCacheableAssetUrl))) {
        push(srcsetTargets, url, target);
      }
    }
  }
  const resolved = new Map<string, string>();
  // Snapshot cached members once; another document filling the LRU must not
  // evict part of this srcset before its last member finishes.
  for (const url of srcsetTargets.keys()) {
    const hit = getSyncCachedAssetUri(url);
    if (hit !== undefined) resolved.set(url, hit);
  }

  const patch = (url: string, out: string) => {
    resolved.set(url, out);
    for (const image of sourceTargets.get(url) ?? []) {
      if (isResolvedLocalAssetUrl(out)) {
        scrollAnchor.beforeUpdate(image);
        image.src = out;
      }
      image.removeAttribute(PENDING_SRC_ATTR);
    }
    for (const { image, candidates } of srcsetTargets.get(url) ?? []) {
      if (!image.hasAttribute(PENDING_SRCSET_ATTR)) continue;
      const remote = candidates.filter(c => isCacheableAssetUrl(c.url));
      if (!remote.every(c => resolved.has(c.url))) continue;
      // Fail closed on any unresolved/failed remote candidate. No source ever
      // falls back to its original HTTP(S) value in the desktop runtime.
      if (remote.every(c => isResolvedLocalAssetUrl(resolved.get(c.url)))) {
        scrollAnchor.beforeUpdate(image);
        image.srcset = buildSrcset(candidates, u => resolved.get(u) ?? u);
      }
      image.removeAttribute(PENDING_SRCSET_ATTR);
    }
  };
  return { patch, dispose: scrollAnchor.dispose };
}

/** 有界并发解析 `urls`，每完成一项经 `onResolved` 回调；全部完成（或取消）后 resolve。 */
async function resolveWithPool(
  urls: string[],
  appId: string | undefined,
  concurrency: number,
  onResolved: (url: string, out: string) => void,
  isCancelled: () => boolean,
): Promise<void> {
  let next = 0;
  const worker = async (): Promise<void> => {
    while (next < urls.length && !isCancelled()) {
      const url = urls[next++];
      const out = await resolveCachedAssetUri(url, appId);
      if (isCancelled()) return;
      onResolved(url, out);
    }
  };
  const n = Math.max(1, Math.min(concurrency, urls.length));
  await Promise.all(Array.from({ length: n }, () => worker()));
}

/** 基准 HTML 只挂载一次；渐进更新已净化的图片属性，不替换文本或链接节点。 */
export function useResolvedMarkdownImages(baseHtml: string, appId?: string) {
  const real = isRealTauriRuntime();
  const prepared = useMemo(() => real ? prepareInitialHtml(baseHtml) : null, [real, baseHtml]);
  const html = prepared?.html ?? baseHtml;
  const htmlProps = useMemo(() => ({ __html: html }), [html]);
  const mounted = useRef<HTMLDivElement | null>(null);
  const [container, setContainer] = useState<HTMLDivElement | null>(null);
  const containerRef = useCallback((node: HTMLDivElement | null) => {
    mounted.current = node;
    setContainer(node);
  }, []);

  useLayoutEffect(() => {
    if (!container || mounted.current !== container || !prepared) return;
    let cancelled = false;
    const isCancelled = () => cancelled || mounted.current !== container;
    const binding = prepared.pending.length > 0 ? bindPendingImages(container) : null;
    const clearVisibleAssets = () => {
      cancelled = true;
      binding?.dispose();
      // Keep the existing text/selection and image layout; drop only images
      // that came from the old authenticated proxy session.
      for (const image of container.querySelectorAll<HTMLImageElement>(`img[${PROXIED_SRC_ATTR}]`)) {
        image.src = ASSET_PLACEHOLDER_SRC;
        image.removeAttribute(PENDING_SRC_ATTR);
      }
      for (const image of container.querySelectorAll<HTMLImageElement>(`img[${PROXIED_SRCSET_ATTR}]`)) {
        image.removeAttribute('srcset');
        image.removeAttribute(PENDING_SRCSET_ATTR);
      }
    };
    window.addEventListener('yezi:oauth-changed', clearVisibleAssets);
    if (binding) {
      void resolveWithPool(prepared.pending, appId, ASSET_RESOLVE_CONCURRENCY, binding.patch, isCancelled);
    }
    return () => {
      cancelled = true;
      binding?.dispose();
      window.removeEventListener('yezi:oauth-changed', clearVisibleAssets);
    };
  }, [container, prepared, appId]);

  return { htmlProps, containerRef, originalImageSources: prepared?.originalImageSources };
}
