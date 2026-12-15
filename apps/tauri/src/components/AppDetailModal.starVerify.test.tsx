/** 测试详情弹窗的 GitHub Star 切换交互与状态反馈。 */
import { describe, expect, it, vi, afterEach } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { act } from 'react';
import type { AppDetailViewModel, OAuthUser } from '../types';
// Header 文案经 i18n：测试断言 zh 文案前须初始化 i18n
import '../i18n';

const APP_ID = 'testowner/testrepo';

const hooks = vi.hoisted(() => ({
  fetchStarredStatus: vi.fn(async (_id: string) => false),
  starApp: vi.fn(async (_id: string) => ({ starred: true, in_list: true })),
  onRefresh: vi.fn(async (_id: string) => {}),
}));

vi.mock('../services/api', () => {
  const tauriApi = new Proxy(
    {},
    {
      get(_t, prop: string) {
        if (prop === 'then') return undefined;
        if (prop === 'repositoryStar') return async (id: string, desired?: boolean) => desired === undefined ? { starred: await hooks.fetchStarredStatus(id), stars: null } : hooks.starApp(id);
        if (prop === 'starApp') return (id: string) => hooks.starApp(id);
        if (prop === 'openUrl') return async () => undefined;
        if (prop.startsWith('on')) return async () => () => {};
        return async () => undefined;
      },
    },
  );
  return { tauriApi };
});

import { AppDetailModal } from './AppDetailModal';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

function fixtureApp(): AppDetailViewModel {
  return {
    id: APP_ID,
    name: 'Star Verify Fixture',
    owner: 'testowner',
    repo: 'testrepo',
    icon: '📦',
    icon_bg: 'linear-gradient(135deg, #475569, #334155)',
    description: 'fixture for star characterization',
    stars: 10,
    forks: 1,
    license: 'MIT',
    latest_version: '1.0.0',
    changelog: '',
    is_verified: false,
    readme_markdown: '# Hello',
    releases: [],
    category: 'system',
    category_name: '应用',
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: ['windows'],
    isLoading: false,
  };
}

function fixtureUser(): OAuthUser {
  return { login: 'testowner', has_list_scope: true, is_expired: false };
}

function collectToasts(): string[] {
  const texts: string[] = [];
  const handler = (e: Event) => {
    const detail = (e as CustomEvent).detail as { text?: string } | undefined;
    if (detail?.text) texts.push(detail.text);
  };
  window.addEventListener('yezi:toast', handler);
  return texts;
}

describe('star characterization (real AppDetailModal path)', () => {
  it('star toggle calls tauriApi.starApp; the button state is the only success feedback', async () => {
    const toasts = collectToasts();
    render(
      <AppDetailModal
        app={fixtureApp()}
        isInstalled={false}
        platformLoading={false}
        oauthUser={fixtureUser()}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
      />,
    );
    await waitFor(() => {
      expect(hooks.fetchStarredStatus).toHaveBeenCalledWith(APP_ID);
    });

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'GitHub 标星 (Star)' }));
    });
    await waitFor(() => {
      expect(hooks.starApp).toHaveBeenCalledWith(APP_ID);
    });
    expect(screen.getByRole('button', { name: '取消 GitHub 标星' })).toBeTruthy();
    expect(toasts).toEqual([]);
  });

  it('re-fetches starred status when oauthUser login changes', async () => {
    hooks.fetchStarredStatus
      .mockResolvedValueOnce(false)
      .mockResolvedValueOnce(true);

    const { rerender } = render(
      <AppDetailModal
        app={fixtureApp()}
        isInstalled={false}
        platformLoading={false}
        oauthUser={null}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
      />,
    );
    await waitFor(() => {
      expect(hooks.fetchStarredStatus).toHaveBeenCalledTimes(1);
    });
    expect(screen.getByRole('button', { name: 'GitHub 标星 (Star)' })).toBeTruthy();

    rerender(
      <AppDetailModal
        app={fixtureApp()}
        isInstalled={false}
        platformLoading={false}
        oauthUser={fixtureUser()}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
      />,
    );
    await waitFor(() => {
      expect(hooks.fetchStarredStatus).toHaveBeenCalledTimes(2);
    });
    expect(screen.getByRole('button', { name: '取消 GitHub 标星' })).toBeTruthy();
  });

  it('discards stale starApp resolution after switching app in-place', async () => {
    let resolveStar!: (v: { starred: boolean; in_list: boolean }) => void;
    hooks.starApp.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveStar = resolve;
        }),
    );
    hooks.fetchStarredStatus.mockResolvedValue(false);

    const appA = fixtureApp();
    const appB: AppDetailViewModel = {
      ...fixtureApp(),
      id: 'otherowner/otherrepo',
      name: 'Other App',
      owner: 'otherowner',
      repo: 'otherrepo',
    };

    const { rerender } = render(
      <AppDetailModal
        app={appA}
        isInstalled={false}
        platformLoading={false}
        oauthUser={fixtureUser()}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
      />,
    );
    await waitFor(() => {
      expect(hooks.fetchStarredStatus).toHaveBeenCalledWith(appA.id);
    });

    fireEvent.click(screen.getByRole('button', { name: 'GitHub 标星 (Star)' }));

    // Switch in-place to App B before App A's starApp resolves
    rerender(
      <AppDetailModal
        app={appB}
        isInstalled={false}
        platformLoading={false}
        oauthUser={fixtureUser()}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
      />,
    );
    await waitFor(() => {
      expect(hooks.fetchStarredStatus).toHaveBeenCalledWith(appB.id);
    });

    await act(async () => {
      resolveStar({ starred: true, in_list: true });
      await Promise.resolve();
    });

    // App B must NOT inherit App A's starred state
    expect(screen.getByRole('button', { name: 'GitHub 标星 (Star)' })).toBeTruthy();
  });
});
