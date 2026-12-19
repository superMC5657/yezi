import { afterEach, describe, expect, it, vi } from 'vitest';
import { makeEnrichedApp } from '../views/test-utils/trendFixture';
import { tauriApi } from './api';
import { getOrFetchIcon } from './api/catalog';
import {
  __flushIconPreloadsForTests,
  __resetIconStoreForTests,
  getBufferedIcon,
  getCachedIconDataUri,
} from './iconStore';
import {
  clearPrivateSharedRepoCards,
  clearRepoEnrichCache,
  hydrateCardsByIds,
  isSharedPrivateRepo,
  isSharedRepoConfirmedOther,
  peekFreshRepoCard,
  putRepoCard,
  recordSharedPrivateRepos,
} from './repoEnrichCache';

vi.mock('./api', () => ({ tauriApi: { getRepoCardsBatch: vi.fn() } }));
vi.mock('./api/catalog', () => ({
  getOrFetchIcon: vi.fn(async () => 'data:image/png;base64,AAAA'),
}));

const trendOptions = { uncatalogedOnly: true, privateIconsInline: true };
const remote = 'https://fixture.invalid/private.png';
const inline = 'data:image/png;base64,AQID';

afterEach(() => {
  clearPrivateSharedRepoCards();
  clearRepoEnrichCache();
  __resetIconStoreForTests();
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

describe('趋势私有卡仅在当前会话展示', () => {
  it('登录中收到私有 URL 和 data: 不预热、不写共享池，登出后仅公开图标完成落定', async () => {
    vi.stubGlobal('__TAURI_INTERNALS__', {});
    let finish!: (data: string) => void;
    const pending = new Promise<string>((resolve) => { finish = resolve; });
    vi.mocked(getOrFetchIcon).mockReturnValue(pending);
    const visible = 'https://fixture.invalid/public.png';
    const privateRow = Object.freeze(makeEnrichedApp({ id: 'org/remote', icon: remote }));
    const privateData = Object.freeze(makeEnrichedApp({ id: 'org/data', icon: inline, platforms: [] }));
    const publicRow = makeEnrichedApp({ id: 'org/public', icon: visible });
    const updated_at = Math.floor(Date.now() / 1000);
    vi.mocked(tauriApi.getRepoCardsBatch).mockResolvedValueOnce([
      { summary: privateRow, is_private: true, confirmed_other: false, updated_at },
      { summary: privateData, is_private: true, confirmed_other: true, updated_at },
      { summary: publicRow, is_private: false, confirmed_other: false, updated_at },
    ]);

    const result = await hydrateCardsByIds(['org/remote', 'org/data', 'org/public'], trendOptions);
    expect(isSharedPrivateRepo('ORG/Remote')).toBe(true);
    expect(isSharedPrivateRepo('org/data')).toBe(true);
    expect(isSharedPrivateRepo('org/public')).toBe(false);
    clearPrivateSharedRepoCards();
    finish('data:image/png;base64,AAAA');
    await __flushIconPreloadsForTests();
    expect(vi.mocked(getOrFetchIcon).mock.calls).toEqual([['org/public', visible]]);
    expect(result.rows).toEqual([{ ...privateRow, icon: '' }, privateData, publicRow]);
    expect(result.byId.get('org/data')).not.toBe(privateData);
    expect(result.confirmedOtherIds).toEqual(['org/data']);
    expect([...result.freshCardIds]).toEqual(['org/remote', 'org/data', 'org/public']);
    for (const key of ['org/remote', 'org/data']) {
      expect(isSharedPrivateRepo(key)).toBe(false);
      expect(peekFreshRepoCard(key)).toBeUndefined();
      expect(getBufferedIcon(key)).toBeUndefined();
      expect(getCachedIconDataUri(key)).toBeUndefined();
    }
    expect(getBufferedIcon('org/public')).toBe(visible);
    expect(getCachedIconDataUri('org/public')).toBeDefined();
    expect(peekFreshRepoCard('org/public')).toEqual(publicRow);
  });

  it('私有 data: 与确认状态只在结果中，公开 data: 仍按原约定进入图标缓冲', async () => {
    const updated_at = Math.floor(Date.now() / 1000);
    vi.mocked(tauriApi.getRepoCardsBatch).mockResolvedValueOnce(
      ['org/private', 'org/public'].map((id) => ({
        summary: makeEnrichedApp({ id, icon: inline, platforms: [] }),
        is_private: id === 'org/private',
        confirmed_other: true,
        updated_at,
      })),
    );
    const result = await hydrateCardsByIds(['org/private', 'org/public'], trendOptions);
    expect(result.rows.map((row) => row.icon)).toEqual([inline, inline]);
    expect(result.confirmedOtherIds).toEqual(['org/private', 'org/public']);
    expect(peekFreshRepoCard('org/private')).toBeUndefined();
    expect(isSharedRepoConfirmedOther('org/private')).toBe(false);
    expect(getBufferedIcon('org/private')).toBeUndefined();
    expect(peekFreshRepoCard('org/public')?.icon).toBe('');
    expect(isSharedRepoConfirmedOther('org/public')).toBe(true);
    expect(getBufferedIcon('org/public')).toBe(inline);
  });

  it('已知私有的热卡和未带私有位的旧卡同样去掉可触发渲染预热的路径，不改原卡', async () => {
    recordSharedPrivateRepos(['github:org/warm', 'org/old']);
    putRepoCard('org/warm', makeEnrichedApp({ id: 'org/warm', icon: remote }));
    vi.mocked(tauriApi.getRepoCardsBatch).mockResolvedValueOnce([{
      summary: makeEnrichedApp({ id: 'org/old', icon: 'fixture.svg' }),
      confirmed_other: false,
      updated_at: 0,
    }]);
    const result = await hydrateCardsByIds(['org/warm', 'org/old'], trendOptions);
    expect(result.rows.map((row) => row.icon)).toEqual(['', '']);
    expect([...result.freshCardIds]).toEqual(['org/warm']);
    expect(peekFreshRepoCard('org/warm')?.icon).toBe(remote);
    expect(getBufferedIcon('org/old')).toBeUndefined();
    expect(getOrFetchIcon).not.toHaveBeenCalled();
  });
});

it('keeps verified protocol handles out of shared repo card entries while allowing scoped presentation', async () => {
  const local = 'http://yezi-asset.localhost/icons/a.png?v=0123456789abcdef';
  vi.mocked(tauriApi.getRepoCardsBatch).mockResolvedValueOnce(
    ['org/private', 'org/public'].map(id => ({
      summary: makeEnrichedApp({id, icon: local}),
      is_private: id === 'org/private',
      confirmed_other: false,
      updated_at: Math.floor(Date.now() / 1000),
    })),
  );
  const result = await hydrateCardsByIds(['org/private', 'org/public'], trendOptions);
  expect(result.rows.map(row => row.icon)).toEqual([local, local]);
  expect(peekFreshRepoCard('org/private')).toBeUndefined();
  expect(peekFreshRepoCard('org/public')?.icon).toBe('');
  expect(getBufferedIcon('org/private')).toBeUndefined();
  expect(getOrFetchIcon).not.toHaveBeenCalled();
});
