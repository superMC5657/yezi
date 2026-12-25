/** 测试 App 级 Toast 事件订阅、叠放与关闭交互。 */
import { describe, expect, it, vi, afterEach } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { act } from 'react';

vi.mock('./services/api', () => {
  const listMethods = new Set([
    'searchApps',
    'getInstalledApps',
    'getFavorites',
    'getUpdateRules',
    'getRecentlyViewedApps',
    'getWatchedApps',
    'getSearchHistory',
    'checkForUpdates',
  ]);
  const tauriApi = new Proxy(
    {},
    {
      get(_t, prop: string) {
        if (prop === 'then') return undefined;
        if (prop === 'getSettings') return async () => ({});
        if (prop === 'getOAuthUser' || prop === 'getCliDeepLink') return async () => null;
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

import { App } from './App';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

afterEach(() => {
  cleanup();
  window.localStorage.clear();
  vi.clearAllMocks();
});

function sendToast(text: string, type = 'info'): void {
  window.dispatchEvent(new CustomEvent('yezi:toast', { detail: { text, type } }));
}

describe('toast characterization (real App path)', () => {
  it('surfaces yezi:toast events and dismisses via close button', async () => {
    render(<App />);
    await waitFor(() => {
      expect((window as unknown as Record<string, unknown>)['dispatchYeZiDeepLink']).toBeTypeOf('function');
    });

    await act(async () => {
      sendToast('char-toast-alpha');
    });
    expect(screen.getByText('char-toast-alpha').closest('[aria-live]')).not.toBeNull();

    fireEvent.click(screen.getByRole('button', { name: /关闭通知|Dismiss notification/ }));
    await waitFor(() => {
      expect(screen.queryByText('char-toast-alpha')).toBeNull();
    });
  });

  it('stacks several toasts with the latest at the bottom', async () => {
    render(<App />);
    await waitFor(() => {
      expect((window as unknown as Record<string, unknown>)['dispatchYeZiDeepLink']).toBeTypeOf('function');
    });

    await act(async () => {
      sendToast('char-toast-first');
      sendToast('char-toast-second');
    });
    expect(screen.getAllByText(/^char-toast-/).map((node) => node.textContent)).toEqual([
      'char-toast-first',
      'char-toast-second',
    ]);
  });
});
