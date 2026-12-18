/** 远端图片缓存收敛与并发去重测试。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createElement } from 'react';
import { act, cleanup, render } from '@testing-library/react';

const api = vi.hoisted(() => ({ fetchOrCacheAssetUrl: vi.fn() }));
vi.mock('./api', () => ({ tauriApi: api }));

import {
  ASSET_PLACEHOLDER_SRC,
  __resetAssetCacheForTests,
  getSyncCachedAssetUri,
  prepareInitialHtml,
  resolveCachedAssetUri,
  useResolvedMarkdownImages,
} from './assetCache';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

const w = window as unknown as Record<string, unknown>;
const PNG = 'https://raw.githubusercontent.com/o/r/main/demo.png';
const GIF = 'https://raw.githubusercontent.com/o/r/main/demo.gif';
const BADGE = 'https://img.shields.io/badge/x-y-green';

const SVG_BADGE = 'data:image/svg+xml;base64,PHN2Zy8+';

function dataFor(url: string): string {
  if (url === BADGE) return SVG_BADGE;
  return url.endsWith('.gif') ? 'data:image/gif;base64,R0lG' : 'data:image/png;base64,iVBO';
}

function Markdown({ html }: { html: string }) {
  const { htmlProps, containerRef } = useResolvedMarkdownImages(html, 'o/r');
  return createElement('div', { ref: containerRef, dangerouslySetInnerHTML: htmlProps });
}

function mount(html: string) {
  const view = render(createElement(Markdown, { html }));
  return { ...view, liveHtml: () => view.container.firstElementChild!.innerHTML };
}

function imgSrcs(container: ParentNode): string[] {
  return Array.from(container.querySelectorAll('img')).map((i) => i.getAttribute('src') || '');
}

async function flush(): Promise<void> {
  for (let i = 0; i < 10; i += 1) {
    await act(async () => {
      await Promise.resolve();
    });
  }
}

beforeEach(() => {
  __resetAssetCacheForTests();
  api.fetchOrCacheAssetUrl.mockReset();
  w['__TAURI_INTERNALS__'] = { invoke: vi.fn() };
});

afterEach(() => {
  cleanup();
  delete w['__TAURI_INTERNALS__'];
  delete w['__YEZI_DEMO_MOCK__'];
  vi.useRealTimers();
});

describe('useResolvedMarkdownImages（真实 Tauri）', () => {
  it('首屏不暴露远端 src（含 .gif 与动态徽章），解析后经后端回填 data:，动态徽章不进前端长驻内存缓存', async () => {
    const pending = new Map<string, (v: string) => void>();
    api.fetchOrCacheAssetUrl.mockImplementation(
      (url: string) => new Promise<string>((r) => pending.set(url, r)),
    );
    const html = `<p>x</p><img src="${PNG}"><img src="${GIF}"><img src="${BADGE}">`;
    const view = mount(html);

    const first = imgSrcs(view.container);
    expect(first[0]).toBe(ASSET_PLACEHOLDER_SRC);
    expect(first[1]).toBe(ASSET_PLACEHOLDER_SRC);
    expect(first[2]).toBe(ASSET_PLACEHOLDER_SRC);
    expect(first).not.toContain(PNG);
    expect(first).not.toContain(BADGE);

    await flush();
    expect(api.fetchOrCacheAssetUrl).toHaveBeenCalledTimes(3);
    await act(async () => {
      pending.get(PNG)!(dataFor(PNG));
      pending.get(GIF)!(dataFor(GIF));
      pending.get(BADGE)!(dataFor(BADGE));
    });
    await flush();
    const after = imgSrcs(view.container);
    expect(after).toEqual([dataFor(PNG), dataFor(GIF), dataFor(BADGE)]);
    expect(view.liveHtml()).not.toContain('data-yezi-src');
    // 静态图片命中前端内存缓存：再次渲染同步直填，零 IPC；动态徽章不进前端长驻内存缓存。
    expect(prepareInitialHtml(`<img src="${PNG}">`).pending).toEqual([]);
    expect(getSyncCachedAssetUri(PNG)).toBe(dataFor(PNG));
    expect(getSyncCachedAssetUri(BADGE)).toBeUndefined();
  });

  it('并发 ≤ 4 且同 URL 单飞', async () => {
    const urls = Array.from({ length: 7 }, (_, i) => `https://example.com/a${i}.png`);
    let inflight = 0;
    let peak = 0;
    const resolvers: (() => void)[] = [];
    api.fetchOrCacheAssetUrl.mockImplementation(
      (url: string) =>
        new Promise<string>((r) => {
          inflight += 1;
          peak = Math.max(peak, inflight);
          resolvers.push(() => {
            inflight -= 1;
            r(dataFor(url));
          });
        }),
    );
    const html = [...urls, urls[0], urls[1]].map((u) => `<img src="${u}">`).join('');
    const view = mount(html);
    await flush();
    expect(inflight).toBe(4);
    while (resolvers.length > 0) {
      await act(async () => {
        resolvers.shift()!();
      });
      await flush();
    }
    expect(peak).toBeLessThanOrEqual(4);
    expect(api.fetchOrCacheAssetUrl).toHaveBeenCalledTimes(urls.length);
    expect(imgSrcs(view.container).every((s) => s.startsWith('data:image/png'))).toBe(true);
  });

  it('后端返回原链或抛错时保持透明占位且不暴露远端 URL', async () => {
    api.fetchOrCacheAssetUrl.mockImplementation(async (url: string) => url);
    const view = mount(`<img src="${GIF}">`);
    await flush();
    expect(imgSrcs(view.container)).toEqual([ASSET_PLACEHOLDER_SRC]);
    expect(view.liveHtml()).not.toContain(GIF);
    expect(getSyncCachedAssetUri(GIF)).toBeUndefined();
    await expect(resolveCachedAssetUri(GIF)).resolves.toBe('');

    api.fetchOrCacheAssetUrl.mockRejectedValueOnce(new Error('network error'));
    await expect(resolveCachedAssetUri(PNG)).resolves.toBe('');
  });

  it('srcset 未解析前摘除，解析后以 data: 重建；部分失败时不还原远端 srcset', async () => {
    api.fetchOrCacheAssetUrl.mockImplementation(async (url: string) => dataFor(url));
    const html = `<img src="${PNG}" srcset="${PNG} 1x, https://example.com/b@2x.png 2x">`;
    const prepared = prepareInitialHtml(html);
    expect(prepared.html).not.toMatch(/\ssrcset="/);
    const view = mount(html);
    await flush();
    const srcset = view.container.querySelector('img')?.getAttribute('srcset') || '';
    expect(srcset).toContain('data:image/png;base64,iVBO 1x');
    expect(srcset).not.toContain('https://');

    __resetAssetCacheForTests();
    api.fetchOrCacheAssetUrl.mockImplementation(async (url: string) =>
      url === PNG ? dataFor(url) : url,
    );
    const partialFail = mount(html);
    await flush();
    const imgEl = partialFail.container.querySelector('img');
    expect(imgEl?.getAttribute('srcset')).toBeNull();
    expect(imgEl?.getAttribute('data-yezi-srcset')).toBeNull();
    expect(partialFail.liveHtml()).not.toContain('https://');
  });

  it('混合缓存 srcset：已命中内存缓存的候选与新解析候选共同回填', async () => {
    const B2X = 'https://example.com/b@2x.png';
    api.fetchOrCacheAssetUrl.mockImplementation(async (url: string) => dataFor(url));
    await resolveCachedAssetUri(PNG, 'o/r');
    api.fetchOrCacheAssetUrl.mockClear();

    const html = `<img src="${PNG}" srcset="${PNG} 1x, ${B2X} 2x">`;
    const view = mount(html);
    await flush();

    expect(api.fetchOrCacheAssetUrl).toHaveBeenCalledTimes(1);
    expect(api.fetchOrCacheAssetUrl).toHaveBeenCalledWith(B2X, 'o/r');
    const imgEl = view.container.querySelector('img');
    const srcset = imgEl?.getAttribute('srcset') || '';
    expect(srcset).toBe(`${dataFor(PNG)} 1x, ${dataFor(B2X)} 2x`);
    expect(imgEl?.getAttribute('data-yezi-srcset')).toBeNull();
  });
});

it('保留混合 srcset 的内嵌 data URI，文档切换后旧图片结果不会回填新 DOM', async () => {
  const pending = new Map<string, (v: string) => void>();
  api.fetchOrCacheAssetUrl.mockImplementation((url: string) => new Promise(resolve => pending.set(url, resolve)));
  const old = mount(`<p>old</p><img src="${PNG}">`);
  const oldImage = old.container.querySelector('img')!;
  old.rerender(createElement(Markdown, {
    html: `<p>new</p><img src="${GIF}" srcset="${ASSET_PLACEHOLDER_SRC} 1x, ${GIF} 2x">`,
  }));
  const newImage = old.container.querySelector('img')!;
  expect(newImage).not.toBe(oldImage);
  await act(async () => { pending.get(PNG)!(dataFor(PNG)); });
  expect(oldImage.getAttribute('src')).toBe(ASSET_PLACEHOLDER_SRC);
  expect(newImage.getAttribute('src')).toBe(ASSET_PLACEHOLDER_SRC);
  await act(async () => { pending.get(GIF)!(dataFor(GIF)); });
  expect(newImage.getAttribute('src')).toBe(dataFor(GIF));
  expect(newImage.getAttribute('srcset')).toBe(`${ASSET_PLACEHOLDER_SRC} 1x, ${dataFor(GIF)} 2x`);
});

describe('非真实 Tauri 运行时', () => {
  it('jsdom 无 IPC：原样直出，不调用后端', async () => {
    delete w['__TAURI_INTERNALS__'];
    const html = `<img src="${PNG}">`;
    const view = mount(html);
    expect(imgSrcs(view.container)).toEqual([PNG]);
    await expect(resolveCachedAssetUri(PNG)).resolves.toBe(PNG);
    expect(api.fetchOrCacheAssetUrl).not.toHaveBeenCalled();
  });

  it('官网 Demo mock：原样直出', () => {
    w['__YEZI_DEMO_MOCK__'] = true;
    const html = `<img src="${PNG}">`;
    const view = mount(html);
    expect(imgSrcs(view.container)).toEqual([PNG]);
  });
});

it.each([
  'yezi-asset://localhost/cache/a.png?v=0123456789abcdef',
  'http://yezi-asset.localhost/cache/a.png?v=0123456789abcdef',
  'data:image/png;base64,iVBO',
])('patches a trusted response %s into both img and srcset without broadening source trust', async local => {
  api.fetchOrCacheAssetUrl.mockResolvedValue(local);
  const page = mount(`<img src="${PNG}" srcset="${PNG} 1x">`);
  await flush();
  expect(imgSrcs(page.container)).toEqual([local]);
  expect(page.container.querySelector('img')?.getAttribute('srcset')).toBe(`${local} 1x`);
  expect(api.fetchOrCacheAssetUrl).toHaveBeenCalledTimes(1);
  expect(api.fetchOrCacheAssetUrl).toHaveBeenCalledWith(PNG, 'o/r');
  expect(getSyncCachedAssetUri(PNG)).toBe(local);
});

it('rejects nonlocal backend results and still memoizes large legacy images within budget', async () => {
  api.fetchOrCacheAssetUrl.mockResolvedValueOnce('https://foreign.invalid/forged.png');
  expect(await resolveCachedAssetUri(PNG)).toBe('');
  expect(getSyncCachedAssetUri(PNG)).toBeUndefined();
  const large = 'data:image/png;base64,' + 'A'.repeat(300_000);
  api.fetchOrCacheAssetUrl.mockResolvedValueOnce(large);
  expect(await resolveCachedAssetUri(PNG)).toBe(large);
  expect(await resolveCachedAssetUri(PNG)).toBe(large);
  expect(getSyncCachedAssetUri(PNG)).toBe(large);
  expect(api.fetchOrCacheAssetUrl).toHaveBeenCalledTimes(2);
});

it('retains 120 legacy-size and 120 short-protocol mappings independently, with per-format LRU', async () => {
  const remote = (kind: string, i: number) => `https://example.invalid/${kind}/${i}.png`;
  const inline = 'data:image/png;base64,' + 'A'.repeat(65_500);
  const handle = 'yezi-asset://localhost/cache/logo.png?v=0123456789abcdef';
  api.fetchOrCacheAssetUrl.mockImplementation(async url => url.includes('/legacy/') ? inline : handle);
  for (let i = 0; i < 120; i++) {
    await resolveCachedAssetUri(remote('legacy', i));
    await resolveCachedAssetUri(remote('protocol', i));
  }
  expect(api.fetchOrCacheAssetUrl).toHaveBeenCalledTimes(240);
  // A second visit in reverse order reuses both sets. The same filename
  // on different URLs is a different key; each format retains its own quota.
  for (let i = 119; i >= 0; i--) {
    expect(await resolveCachedAssetUri(remote('protocol', i))).toBe(handle);
    expect(await resolveCachedAssetUri(remote('legacy', i))).toBe(inline);
  }
  expect(api.fetchOrCacheAssetUrl).toHaveBeenCalledTimes(240);
  await resolveCachedAssetUri(remote('protocol', 120));
  await resolveCachedAssetUri(remote('legacy', 120));
  for (const [kind, value] of [['legacy', inline], ['protocol', handle]]) {
    expect(getSyncCachedAssetUri(remote(kind, 119))).toBeUndefined();
    expect(getSyncCachedAssetUri(remote(kind, 0))).toBe(value);
    expect(getSyncCachedAssetUri(remote(kind, 120))).toBe(value);
  }
});

it('enforces the inline byte ceiling and a separate, much smaller URL mapping ceiling', async () => {
  const inline = 'data:image/png;base64,' + 'A'.repeat(1024 * 1024);
  const handle = 'http://yezi-asset.localhost/cache/logo.png?v=0123456789abcdef';
  api.fetchOrCacheAssetUrl.mockImplementation(async url => url.includes('/legacy/') ? inline : handle);
  const remote = (i: number) => `https://example.invalid/legacy/${i}.png`;
  for (let i = 0; i < 47; i++) await resolveCachedAssetUri(remote(i));
  expect(getSyncCachedAssetUri(remote(0))).toBe(inline); // protect a real read
  await resolveCachedAssetUri(remote(47));
  expect(getSyncCachedAssetUri(remote(1))).toBeUndefined();
  expect(getSyncCachedAssetUri(remote(0))).toBe(inline);

  const long = (i: number) => `https://example.invalid/long/${i}/${'a'.repeat(7000)}.png`;
  for (let i = 0; i < 36; i++) await resolveCachedAssetUri(long(i));
  expect(getSyncCachedAssetUri(long(0))).toBe(handle);
  await resolveCachedAssetUri(long(36));
  expect(getSyncCachedAssetUri(long(1))).toBeUndefined();
  expect(getSyncCachedAssetUri(long(0))).toBe(handle);
  expect(getSyncCachedAssetUri(remote(0))).toBe(inline);
});

it('drops visible proxy images and both caches on OAuth changes, without reusing old flights', async () => {
  const handle = 'http://yezi-asset.localhost/cache/logo.png?v=0123456789abcdef';
  api.fetchOrCacheAssetUrl.mockResolvedValueOnce(handle).mockResolvedValueOnce(dataFor(GIF));
  const page = mount(`<p>retained text</p><img src="${PNG}" srcset="${GIF} 1x">`);
  await flush();
  expect(imgSrcs(page.container)).toEqual([handle]);
  expect(page.container.querySelector('img')?.getAttribute('srcset')).toBe(`${dataFor(GIF)} 1x`);
  const text = page.container.querySelector('p');
  act(() => window.dispatchEvent(new Event('yezi:oauth-changed')));
  expect(page.container.querySelector('p')).toBe(text);
  expect(imgSrcs(page.container)).toEqual([ASSET_PLACEHOLDER_SRC]);
  expect(page.container.querySelector('img')?.hasAttribute('srcset')).toBe(false);
  expect(getSyncCachedAssetUri(PNG)).toBeUndefined();
  expect(getSyncCachedAssetUri(GIF)).toBeUndefined();

  let stale!: (value: string) => void;
  let fresh!: (value: string) => void;
  api.fetchOrCacheAssetUrl.mockImplementationOnce(() => new Promise(resolve => { stale = resolve; }));
  const old = resolveCachedAssetUri(PNG, 'old/private');
  act(() => window.dispatchEvent(new Event('yezi:oauth-changed')));
  api.fetchOrCacheAssetUrl.mockImplementationOnce(() => new Promise(resolve => { fresh = resolve; }));
  const next = resolveCachedAssetUri(PNG, 'new/private');
  stale(handle);
  expect(await old).toBe('');
  expect(resolveCachedAssetUri(PNG, 'new/private')).toBe(next);
  expect(getSyncCachedAssetUri(PNG)).toBeUndefined();
  fresh(dataFor(PNG));
  expect(await next).toBe(dataFor(PNG));
  expect(api.fetchOrCacheAssetUrl).toHaveBeenCalledTimes(4);
});
