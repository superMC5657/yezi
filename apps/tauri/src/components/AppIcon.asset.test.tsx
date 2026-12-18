import { act, cleanup, render } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { AppIcon } from './AppIcon';
import { getOrFetchIcon } from '../services/api/catalog';
import {
  __flushIconPreloadsForTests, __resetIconStoreForTests, __resetIconWriteSubscribersForTests,
  admitIconCycleResult, ensureIconReadySubscription, getBufferedIcon, getCachedIconDataUri, type IconReadyPayload,
} from '../services/iconStore';

vi.mock('../services/api/catalog', () => ({getOrFetchIcon: vi.fn()}));
const remote = 'https://example.invalid/icon.png';
const legacy = 'data:image/png;base64,iVBO';

beforeEach(() => {
  vi.stubGlobal('__TAURI_INTERNALS__', {invoke: vi.fn()});
  __resetIconStoreForTests();
  __resetIconWriteSubscribersForTests();
  vi.mocked(getOrFetchIcon).mockReset().mockResolvedValue(legacy);
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

async function mountReady(local_url?: string, replacing?: string) {
  const page = render(<AppIcon appId="o/r" icon="" name="Fixture" />);
  let send!: (event: IconReadyPayload) => void;
  const stop = ensureIconReadySubscription(async listener => { send = listener; return () => {}; });
  try {
    await act(async () => {
      send({id: 'o/r', icon: remote, local_url, level: 2, context: {kind: 'search', gen: 3}});
      await __flushIconPreloadsForTests();
    });
    const first = page.getByAltText('Fixture').getAttribute('src');
    if (replacing) {
      await act(async () => {
        send({id: 'o/r', icon: remote, local_url: replacing, level: 2, context: {kind: 'search', gen: 3}});
        await __flushIconPreloadsForTests();
      });
      expect(page.getByAltText('Fixture').getAttribute('src')).toBe(replacing);
    }
    return first;
  } finally {
    stop();
  }
}

it.each([
  'yezi-asset://localhost/icons/a.png?v=0123456789abcdef',
  'http://yezi-asset.localhost/icons/a.png?v=0123456789abcdef',
])('displays a trusted IconReady handle %s immediately without a second icon IPC', async local => {
  const updated = local.replace('0123456789abcdef', '123456789abcdef0');
  expect(await mountReady(local, updated)).toBe(local);
  expect(getCachedIconDataUri('o/r')).toBe(updated);
  expect(getBufferedIcon('o/r')).toBe(remote);
  expect(getOrFetchIcon).not.toHaveBeenCalled();
});

it.each([undefined, 'https://foreign.invalid/forged.png'])(
  'keeps the one-IPC legacy fallback for %s', async local => {
    expect(await mountReady(local)).toBe(legacy);
    expect(getOrFetchIcon).toHaveBeenCalledExactlyOnceWith('o/r', remote);
  },
);


it('adopts a local cycle result as display-only while keeping its remote URL', async () => {
  const url = 'http://yezi-asset.localhost/icons/a.png?v=0123456789abcdef';
  expect(admitIconCycleResult('o/r', {url, remote_url:remote, level:3}).queued).toBe(false);
  const page = render(<AppIcon appId="o/r" icon={remote} name="Cycle"/>);
  await act(async () => { await __flushIconPreloadsForTests(); });
  expect(page.getByAltText('Cycle').getAttribute('src')).toBe(url);
  expect(getBufferedIcon('o/r')).toBe(remote);
  expect(getOrFetchIcon).not.toHaveBeenCalled();
});

it('renders Demo inline data without issuing a cache IPC', async () => {
  vi.stubGlobal('__YEZI_DEMO_MOCK__', true);
  const page = render(<AppIcon appId="o/r" icon={legacy} name="Demo"/>);
  await act(async () => { await __flushIconPreloadsForTests(); });
  expect(page.getByAltText('Demo').getAttribute('src')).toBe(legacy);
  expect(getOrFetchIcon).not.toHaveBeenCalled();
});
