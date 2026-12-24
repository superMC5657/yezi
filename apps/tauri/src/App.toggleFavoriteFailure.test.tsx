/** 测试收藏切换接口失败时的错误 Toast 提示与状态保持。 */
import { describe, expect, it, vi, afterEach } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { act } from 'react';
import type { AppSummary } from './types';

function seedApp(id: string, name: string): AppSummary {
  return {
    id,
    name,
    owner: 'test',
    repo: 'demo-app',
    icon: '',
    icon_bg: '#333333',
    description: 'A test demo app',
    stars: 1200,
    forks: 300,
    license: 'MIT',
    latest_version: '1.2.0',
    category: 'system',
    category_name: '系统实用',
    is_verified: true,
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: ['windows'],
  };
}

const SEED_APPS: AppSummary[] = [seedApp('test/hero-app', 'Hero App'), seedApp('test/demo-app', 'Demo App')];

const favoriteMocks = vi.hoisted(() => ({
  saved: new Set<string>(),
  add: vi.fn<(id: string) => Promise<boolean>>(),
  toggle: vi.fn(async () => { throw new Error('db offline'); }),
}));
const COLLECTION_APPS = [...SEED_APPS, seedApp('test/write-failure', 'Write Failure')];

vi.mock('./services/api', () => {
  const listMethods = new Set([
    'getInstalledApps',
    'getFavorites',
    'getUpdateRules',
    'getRecentlyViewedApps',
    'getWatchedApps',
    'getSearchHistory',
    'checkForUpdates',
    'listCustomApps',
    'getCachedUpdates',
  ]);
  const tauriApi = new Proxy(
    {},
    {
      get(_t, prop: string) {
        if (prop === 'then') return undefined;
        if (prop === 'getSettings') return async () => ({ language: 'zh-CN' });
        if (prop === 'getOAuthUser' || prop === 'getCliDeepLink') return async () => null;
        if (prop === 'searchApps') return async () => SEED_APPS;
        if (prop === 'getFeaturedPage')
          return async () => ({
            profile_state: 'off',
            hero: [],
            shelves: [
              {
                kind: 'category_pick',
                category: 'system',
                items: SEED_APPS.map((app) => ({ app, reasons: [] })),
              },
            ],
          });
        if (prop === 'toggleFavorite') return favoriteMocks.toggle;
        if (prop === 'addFavorite') return favoriteMocks.add;
        if (prop === 'handleDeepLink') return async () => ({
          action: 'collection',
          payload: { title: 'Test Collection', app_ids: COLLECTION_APPS.map((app) => app.id) },
        });
        if (prop === 'resolveCollectionApps') return async () => COLLECTION_APPS;
        if (listMethods.has(prop)) return async () => [];
        if (prop.startsWith('on')) return async () => () => {};
        return async () => undefined;
      },
    },
  );
  return {
    tauriApi,
    DEFAULT_SETTINGS: {
      theme: 'dark',
      ui_scale: '100',
      font_size: '14',
      portable_dir: '',
      shared_dir: '',
      download_dir: '',
      active_mirror: '',
      launch_on_startup: false,
      update_frequency: 'manual',
      detail_cache_ttl_minutes: 30,
      catalog_source_urls: '[]',
      watch_notify_frequency: 'daily',
    },
  };
});

vi.mock('./services/api/catalog', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./services/api/catalog')>()),
  getCategoryApps: async () => ({ items: SEED_APPS, total: SEED_APPS.length, has_more: false }),
}));

import { App } from './App';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

afterEach(() => {
  cleanup();
  window.localStorage.clear();
  favoriteMocks.saved.clear();
  favoriteMocks.add.mockReset();
  vi.clearAllMocks();
});

describe('toggleFavorite failure (real App path)', () => {
  it('toasts the failure and keeps the card unfavorited', async () => {
    render(<App />);
    await waitFor(() => {
      expect((window as unknown as Record<string, unknown>)['dispatchYeZiDeepLink']).toBeTypeOf('function');
    });

    // 精选页的货架卡片不带收藏按钮，收藏切换在分类浏览的应用列表里进行
    fireEvent.click(await screen.findByText('分类'));
    const categoryCard = (await screen.findAllByText('系统实用'))
      .map((el) => el.closest('.category-card'))
      .find(Boolean) as HTMLElement;
    fireEvent.click(categoryCard);
    const favButtons = await screen.findAllByRole('button', { name: '加入收藏' });
    const favCount = favButtons.length;
    const favButton = favButtons[0];
    await act(async () => {
      fireEvent.click(favButton);
    });

    await waitFor(() => {
      expect(screen.getByRole('status').textContent).toContain('收藏切换失败');
    });
    expect(screen.getByRole('status').textContent).not.toContain('已成功添加至我的收藏夹');
    // 失败不翻转乐观态：按钮仍处于未收藏口径
    expect(screen.getAllByRole('button', { name: '加入收藏' })).toHaveLength(favCount);
    expect(screen.queryByRole('button', { name: '已收藏' })).toBeNull();
  });
});

it('collection uses add-only IPC and skips an app favorited after its snapshot', async () => {
  const alreadyAdded = COLLECTION_APPS[0].id;
  const toAdd = COLLECTION_APPS[1].id;
  const fails = COLLECTION_APPS[2].id;
  favoriteMocks.add.mockImplementation(async (id) => {
    if (id === fails) throw new Error('db offline');
    if (favoriteMocks.saved.has(id)) return false;
    favoriteMocks.saved.add(id);
    return true;
  });

  render(<App />);
  await act(async () => {
    window.dispatchYeZiDeepLink?.('yezi://collection/test-fixture');
  });
  await screen.findByRole('button', { name: 'Write Failure' });
  const favoriteAll = screen.getByRole('button', { name: '全部加入收藏' });
  // 模拟合集预览收到收藏快照后，别的操作先一步收藏了同一项。
  favoriteMocks.saved.add(alreadyAdded);
  fireEvent.click(favoriteAll);

  const summary = await screen.findByText('已将 1 款应用加入收藏，1 款失败');
  expect(summary.closest('[data-tone]')?.getAttribute('data-tone')).toBe('warning');
  expect(favoriteMocks.add.mock.calls).toEqual([[alreadyAdded], [toAdd], [fails]]);
  expect(favoriteMocks.toggle).not.toHaveBeenCalled();
  expect([...favoriteMocks.saved]).toEqual([alreadyAdded, toAdd]);
});
