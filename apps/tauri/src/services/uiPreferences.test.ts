import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createUiPreference } from './uiPreferences';

const api = vi.hoisted(() => ({ get: vi.fn(), set: vi.fn() }));
vi.mock('./api/client', () => ({ isTauri: true }));
vi.mock('./api', () => ({
  tauriApi: { uiPrefsGet: api.get, uiPrefsSet: api.set },
}));

const key = 'ui.filter.platforms';
const legacy = 'legacy-prefs';
const old = '["windows"]';
const make = () => createUiPreference(key, legacy);

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem(legacy, old);
  api.get.mockReset();
  api.set.mockReset();
});

describe('UI preference migration', () => {
  it('reads first, writes once on missing, then remembers the successful migration', async () => {
    api.get.mockResolvedValue(null);
    api.set.mockResolvedValue(old);
    const pref = make();
    expect(pref.read()).toBe(old);
    await Promise.all([pref.hydrate(), pref.hydrate()]);
    await pref.hydrate();
    expect(api.get).toHaveBeenCalledExactlyOnceWith(key);
    expect(api.set).toHaveBeenCalledExactlyOnceWith(key, old, true);
    expect(pref.isReady()).toBe(true);
  });

  it.each(['[]', 'false', '{"board":"daily"}'])('does not replace an existing %s', async (raw) => {
    api.get.mockResolvedValue(raw);
    const pref = make();
    await pref.hydrate();
    expect(pref.read()).toBe(raw);
    expect(api.set).not.toHaveBeenCalled();
  });

  it('keeps legacy data on read and write failure and retries on a later mount', async () => {
    api.get.mockRejectedValueOnce(Error('get failed')).mockResolvedValue(null);
    api.set.mockRejectedValueOnce(Error('write failed')).mockResolvedValue(old);
    const pref = make();
    await pref.hydrate();
    expect(pref.isReady()).toBe(false);
    expect(api.set).not.toHaveBeenCalled();
    await pref.hydrate();
    expect(pref.isReady()).toBe(false);
    expect(window.localStorage.getItem(legacy)).toBe(old);
    await pref.hydrate();
    expect(api.set.mock.calls).toEqual([[key, old, true], [key, old, true]]);
    expect(pref.isReady()).toBe(true);
  });

  it('uses the newer value returned by an insert-only race and does not repeat a committed write whose reply was lost', async () => {
    api.get.mockResolvedValueOnce(null).mockResolvedValueOnce(null).mockResolvedValue('[]');
    api.set.mockResolvedValueOnce('[]').mockRejectedValueOnce(Error('response lost'));
    const first = make();
    await first.hydrate();
    expect(first.read()).toBe('[]');
    const next = make();
    await next.hydrate();
    expect(next.isReady()).toBe(false);
    await next.hydrate();
    expect(next.isReady()).toBe(true);
    expect(next.read()).toBe('[]');
    expect(api.set).toHaveBeenCalledTimes(2);
  });

  it('orders explicit user writes and ignores delayed reads after interaction', async () => {
    let read!: (value: string | null) => void;
    let releaseFirst!: (value: string) => void;
    api.get.mockImplementation(() => new Promise((resolve) => { read = resolve; }));
    api.set.mockImplementationOnce(() => new Promise((resolve) => { releaseFirst = resolve; }))
      .mockResolvedValueOnce('["macos"]');
    const pref = make();
    const pending = pref.hydrate();
    pref.write('["linux"]');
    pref.write('["macos"]');
    read(null);
    await pending;
    expect(pref.read()).toBe('["macos"]');
    expect(api.set.mock.calls).toEqual([[key, '["linux"]']]);
    releaseFirst('["linux"]');
    await expect.poll(() => api.set.mock.calls).toEqual([[key, '["linux"]'], [key, '["macos"]']]);
  });
});
