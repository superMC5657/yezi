import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { getOrFetchIcon } from './api/catalog';
import {
  ICON_STORE_MAX_ENTRIES, __flushIconPreloadsForTests, __getIconStoreSizesForTests,
  __resetIconStoreForTests, __setIconDataCacheForTests, admitIconHit,
  clearPrivateIcons, getCachedIconDataUri, requestIconLocalCache, subscribeIconDataReady,
} from './iconStore';

vi.mock('./api/catalog', () => ({ getOrFetchIcon: vi.fn() }));
const mocked = vi.mocked(getOrFetchIcon);
const tick = () => new Promise<void>(resolve => setTimeout(resolve, 0));
const url = (i: number) => `https://example.invalid/${i}.png`;
const DATA = 'data:image/png;base64,AA==';

beforeEach(() => {
  __resetIconStoreForTests();
  mocked.mockReset();
  vi.stubGlobal('__TAURI_INTERNALS__', {invoke: vi.fn()});
});
afterEach(() => vi.unstubAllGlobals());

it('limits 40 unique preloads to 8 unresolved, refilling on rejection as well as success', async () => {
  const release: Array<() => void> = [];
  let active = 0, peak = 0;
  mocked.mockImplementation(() => {
    const order = mocked.mock.calls.length;
    active += 1;
    peak = Math.max(peak, active);
    return new Promise((resolve, reject) => release.push(() => {
      active -= 1;
      if (order % 9 === 0) reject(new Error('synthetic error'));
      else resolve(DATA);
    }));
  });
  for (let i = 0; i < 40; i += 1) requestIconLocalCache(`o/r${i}`, url(i));
  await tick();
  expect(active).toBe(8);
  const counts = [];
  while (release.length) {
    counts.push(release.length);
    for (const settle of release.splice(0)) settle();
    await tick();
  }
  expect(counts).toEqual([8, 8, 8, 8, 8]);
  expect(peak).toBe(8);
  expect(mocked).toHaveBeenCalledTimes(40);
  expect(__getIconStoreSizesForTests()).toMatchObject({pendingPromises: 0, dataCache: 36, preloadBackoff: 4});
});

it('waiters share an exact URL, alias notifications coalesce, and an ID read refreshes LRU', async () => {
  let finish!: (value: string) => void;
  mocked.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  const raw = 'https://github.com/Org/Repo.git';
  const canonical = 'org/repo';
  const ready = vi.fn();
  const unsubscribe = subscribeIconDataReady([url(0), canonical], ready);
  requestIconLocalCache(raw, url(0));
  await tick();
  requestIconLocalCache('other/alias', url(0));
  finish(DATA);
  await __flushIconPreloadsForTests();
  expect(mocked).toHaveBeenCalledTimes(1);
  expect(ready).toHaveBeenCalledOnce();
  expect(__getIconStoreSizesForTests().dataCache).toBe(1);
  expect([url(0), raw, canonical, 'other/alias'].map(getCachedIconDataUri)).toEqual(Array(4).fill(DATA));
  for (let i = 1; i < ICON_STORE_MAX_ENTRIES; i += 1) __setIconDataCacheForTests(url(i), DATA);
  expect(getCachedIconDataUri(canonical)).toBe(DATA);
  __setIconDataCacheForTests(url(600), DATA);
  expect(getCachedIconDataUri(url(1))).toBeUndefined();
  expect(getCachedIconDataUri(raw)).toBe(DATA);
  for (let i = 601; i < 1201; i += 1) __setIconDataCacheForTests(url(i), DATA);
  expect([url(0), raw, canonical, 'other/alias'].map(getCachedIconDataUri)).toEqual(Array(4).fill(undefined));
  unsubscribe();
});

it('does not let an obsolete IPC regain its publication right or free its slot early', async () => {
  const finish: Array<(value: string) => void> = [];
  mocked.mockImplementation(() => new Promise(resolve => finish.push(resolve)));
  for (let i = 0; i < 9; i += 1) admitIconHit({id: `o/r${i}`, icon: url(i), level: 2});
  await tick();
  expect(finish).toHaveLength(8);
  admitIconHit({id:'o/r0', icon:'', level:5});
  await tick();
  expect(finish).toHaveLength(8);
  finish[0](DATA);
  await tick();
  expect(finish).toHaveLength(9);
  expect(getCachedIconDataUri(url(0))).toBeUndefined();
  expect(getCachedIconDataUri('o/r0')).toBeUndefined();
  for (const resolve of finish.slice(1)) resolve(DATA);
  await __flushIconPreloadsForTests();
});

it('discards in-flight private aliases and queued preloads on logout', async () => {
  let finish!: (value: string) => void;
  mocked.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  requestIconLocalCache('https://github.com/Me/Private.git', url(0));
  await tick();
  requestIconLocalCache('me/private', url(1));
  clearPrivateIcons(new Set(['me/private']));
  finish(DATA);
  await __flushIconPreloadsForTests();
  expect(mocked).toHaveBeenCalledTimes(1);
  expect(getCachedIconDataUri('me/private')).toBeUndefined();
  expect(getCachedIconDataUri(url(0))).toBeUndefined();
});

it.each([
  ['me/private', 'org/public', false],
  ['me/private', 'org/public', true],
  ['org/public', 'me/private', true],
] as const)('restores public waiters on logout (%s then %s, in flight %s)', async (first, second, inFlight) => {
  const finish: Array<(value: string) => void> = [];
  mocked.mockImplementation(() => new Promise(resolve => finish.push(resolve)));
  const ready = vi.fn();
  const unsubscribe = subscribeIconDataReady(['org/public'], ready);
  requestIconLocalCache(first, url(0));
  if (inFlight) await tick();
  requestIconLocalCache(second, url(0));
  clearPrivateIcons(new Set(['me/private']));
  await tick();
  expect(mocked).toHaveBeenCalledTimes(inFlight ? 2 : 1);
  expect(mocked).toHaveBeenLastCalledWith('org/public', url(0));
  finish.at(-1)!(DATA);
  if (inFlight) finish[0]('data:image/png;base64,Ag==');
  await __flushIconPreloadsForTests();
  expect(ready).toHaveBeenCalledOnce();
  expect(getCachedIconDataUri('org/public')).toBe(DATA);
  expect(getCachedIconDataUri('me/private')).toBeUndefined();
  unsubscribe();
});

it('wakes only public waiters when the replacement fetch fails and the old fetch finishes late', async () => {
  let finish!: (value: string) => void;
  mocked.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
    .mockRejectedValueOnce(new Error('unavailable'));
  const ready = vi.fn();
  const privateReady = vi.fn();
  const unsubscribe = subscribeIconDataReady(['org/public'], ready);
  const privateUnsubscribe = subscribeIconDataReady(['me/private'], privateReady);
  admitIconHit({ id: 'me/private', icon: url(2), level: 2 });
  await tick();
  requestIconLocalCache('org/public', url(2));
  clearPrivateIcons(new Set(['me/private']));
  await tick();
  finish(DATA);
  await __flushIconPreloadsForTests();
  expect(ready).toHaveBeenCalledOnce();
  expect(privateReady).not.toHaveBeenCalled();
  expect(getCachedIconDataUri(url(2))).toBeUndefined();
  unsubscribe();
  privateUnsubscribe();
});

it('uses exact mixed-case URL requests for distinct asset paths', async () => {
  const a = 'https://example.invalid/icons/X.png';
  const b = 'https://example.invalid/icons/x.png';
  mocked.mockResolvedValueOnce(DATA).mockResolvedValueOnce('data:image/png;base64,Ag==');
  requestIconLocalCache('o/a', a);
  requestIconLocalCache('o/b', b);
  await __flushIconPreloadsForTests();
  expect(getCachedIconDataUri(a)).toBe(DATA);
  expect(getCachedIconDataUri(b)).toBe('data:image/png;base64,Ag==');
});
