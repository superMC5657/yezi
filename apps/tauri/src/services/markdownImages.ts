/** 已净化 Markdown 的图片回填：先置透明占位，再逐张换成本机取回的地址。 */
import { useCallback, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { splitSrcsetCandidates } from '../utils/sanitize';
import { isReservedAssetOrigin, isResolvedLocalAssetUrl } from './localAssetUrl';
import { markdownScrollAnchor } from './markdownScrollAnchor';

/** 1×1 透明 GIF：未解析图片的首屏占位，不触发任何网络请求。 */
export const ASSET_PLACEHOLDER_SRC =
  'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7';

const ASSET_RESOLVE_CONCURRENCY = 4;

const PENDING_SRC_ATTR = 'data-yezi-src';
const PENDING_SRCSET_ATTR = 'data-yezi-srcset';
const PROXIED_SRC_ATTR = 'data-yezi-proxied-src';
const PROXIED_SRCSET_ATTR = 'data-yezi-proxied-srcset';

function isHttpUrl(url: string): boolean {
  return /^https?:\/\//i.test(url);
}

/** 可经后端代理/缓存的远端图片候选（含动态徽章，禁止 WebView 直连）。 */
export function isCacheableAssetUrl(url: string): boolean {
  const key = url.trim();
  return isHttpUrl(key) && !isReservedAssetOrigin(key);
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

/** 图片由各壳的后端取回。WebView 不直接连接正文里的地址。 */
export interface MarkdownImageSource {
  cached: (url: string) => string | undefined;
  /** 取不到时返回空串。 */
  resolve: (url: string, appId?: string) => Promise<string>;
  /** 换号后用这个窗口事件移除已展示的图片。 */
  sessionEvent?: string;
}

/** 首屏同步处理 Markdown HTML：命中缓存直接替换，未命中置透明占位以防 WebView 直连。 */
export function prepareMarkdownImages(baseHtml: string, cached: MarkdownImageSource['cached']): PreparedMarkdownHtml {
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
      const hit = cached(src);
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
        const misses = remote.filter((c) => !cached(c.url));
        if (misses.length === 0) {
          img.setAttribute('srcset', buildSrcset(cands, (u) => cached(u) ?? u));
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
function bindPendingImages(container: HTMLDivElement, cached: MarkdownImageSource['cached']) {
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
    const hit = cached(url);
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
  resolve: MarkdownImageSource['resolve'],
  onResolved: (url: string, out: string) => void,
  isCancelled: () => boolean,
): Promise<void> {
  let next = 0;
  const worker = async (): Promise<void> => {
    while (next < urls.length && !isCancelled()) {
      const url = urls[next++];
      const out = await resolve(url, appId);
      if (isCancelled()) return;
      onResolved(url, out);
    }
  };
  const n = Math.max(1, Math.min(ASSET_RESOLVE_CONCURRENCY, urls.length));
  await Promise.all(Array.from({ length: n }, () => worker()));
}

/** 基准 HTML 只挂载一次；渐进更新已净化的图片属性，不替换文本或链接节点。 */
export function useMarkdownImages(baseHtml: string, appId: string | undefined, source: MarkdownImageSource | null) {
  const prepared = useMemo(() => source ? prepareMarkdownImages(baseHtml, source.cached) : null, [source, baseHtml]);
  const html = prepared?.html ?? baseHtml;
  const htmlProps = useMemo(() => ({ __html: html }), [html]);
  const mounted = useRef<HTMLDivElement | null>(null);
  const [container, setContainer] = useState<HTMLDivElement | null>(null);
  const containerRef = useCallback((node: HTMLDivElement | null) => {
    mounted.current = node;
    setContainer(node);
  }, []);

  useLayoutEffect(() => {
    if (!container || mounted.current !== container || !prepared || !source) return;
    let cancelled = false;
    const isCancelled = () => cancelled || mounted.current !== container;
    const binding = prepared.pending.length > 0 ? bindPendingImages(container, source.cached) : null;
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
    const { sessionEvent } = source;
    if (sessionEvent) window.addEventListener(sessionEvent, clearVisibleAssets);
    if (binding) {
      void resolveWithPool(prepared.pending, appId, source.resolve, binding.patch, isCancelled);
    }
    return () => {
      cancelled = true;
      binding?.dispose();
      if (sessionEvent) window.removeEventListener(sessionEvent, clearVisibleAssets);
    };
  }, [container, prepared, appId, source]);

  return { htmlProps, containerRef, originalImageSources: prepared?.originalImageSources };
}
