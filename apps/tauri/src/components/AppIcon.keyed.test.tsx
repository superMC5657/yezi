import { act, cleanup, render } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { AppIcon } from './AppIcon';
import {
  __resetIconStoreForTests, __resetIconWriteSubscribersForTests,
  ensureIconReadySubscription, type IconReadyPayload,
} from '../services/iconStore';

const { wake } = vi.hoisted(() => ({ wake: vi.fn() }));
vi.mock('../services/iconStore', async importOriginal => {
  const actual = await importOriginal<typeof import('../services/iconStore')>();
  return {
    ...actual,
    subscribeIconWriteKey: (id: string, cb: () => void) =>
      actual.subscribeIconWriteKey(id, () => { wake('write', id); cb(); }),
    subscribeIconDataReady: (keys: string[], cb: () => void) =>
      actual.subscribeIconDataReady(keys, () => { wake('data', keys[0]); cb(); }),
  };
});

beforeEach(() => {
  __resetIconStoreForTests();
  __resetIconWriteSubscribersForTests();
  wake.mockClear();
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

it('delivers a real icon-ready store event only to the keyed AppIcon, not its 49 peers', async () => {
  let emit: ((hit: IconReadyPayload) => void) | undefined;
  const unlisten = vi.fn();
  const release = ensureIconReadySubscription(async cb => { emit = cb; return unlisten; });
  const icon = 'data:image/png;base64,AA==';
  const page = render(<>{Array.from({length: 50}, (_, i) =>
    <AppIcon key={i} appId={`o/r${i}`} icon="" name={`App ${i}`}/>)}</>);
  await act(async () => { emit?.({ id: 'https://github.com/O/R18.git', icon, level: 1, context: { kind: 'catalog' } }); });
  expect(wake.mock.calls).toEqual([['write', 'o/r18'], ['data', 'o/r18']]);
  expect(page.container.querySelectorAll('img')).toHaveLength(1);
  expect(page.getByAltText('App 18').getAttribute('src')).toBe(icon);
  page.unmount();
  release();
  expect(unlisten).toHaveBeenCalledOnce();
});

it('keeps a remounted L5 badge in place and drops a reused component’s old ID', async () => {
  let emit: ((hit: IconReadyPayload) => void) | undefined;
  const release = ensureIconReadySubscription(async cb => { emit = cb; return () => {}; });
  const old = 'data:image/png;base64,AAAA';
  await act(async () => { emit?.({ id: 'o/first', icon: '', level: 5, context: { kind: 'catalog' } }); });
  const page = render(<AppIcon appId="o/first" icon={old} name="First"/>);
  expect(page.container.querySelector('img')).toBeNull();
  page.rerender(<AppIcon appId="o/second" icon={old} name="Second"/>);
  expect(page.getByAltText('Second').getAttribute('src')).toBe(old);
  await act(async () => { emit?.({ id: 'o/first', icon: '', level: 5, context: { kind: 'catalog' } }); });
  expect(wake).not.toHaveBeenCalled();
  release();
});
