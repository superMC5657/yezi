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
            signal_count: 0,
            top_categories: [],
            hero: [],
            shelves: [
              {
                kind: 'category_pick',
                category: 'system',
                items: SEED_APPS.map((app) => ({ app, reasons: [] })),
              },
            ],
          });
        if (prop === 'toggleFavorite')
          return async () => {
            throw new Error('db offline');
          };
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
      download_dir: '',
      active_mirror: '',
      launch_on_startup: false,
      update_frequency: 'manual',
      detail_cache_ttl_minutes: 30,
      catalog_source_url: '',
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
  vi.clearAllMocks();
});

describe('toggleFavorite failure (real App path)', () => {
  it('toasts the failure and keeps the card unfavorited', async () => {
    render(<App />);
    await waitFor(() => {
      expect((window as unknown as Record<string, unknown>)['dispatchZStoreDeepLink']).toBeTypeOf('function');
    });

    // 精选页的货架卡片不带收藏按钮，收藏切换在分类浏览的应用列表里进行
    fireEvent.click(await screen.findByText('分类'));
    const categoryCard = (await screen.findAllByText('系统实用'))
      .map((el) => el.closest('.category-bento-card'))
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
