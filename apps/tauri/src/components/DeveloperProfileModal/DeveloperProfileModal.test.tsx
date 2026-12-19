import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import '../../i18n';
import i18n from '../../i18n';
import type { DeveloperProfile } from '../../types';

const mockGetDeveloperProfile = vi.fn<(developer: string) => Promise<DeveloperProfile>>();
const mockOpenUrl = vi.fn<(url: string) => Promise<void>>().mockResolvedValue(undefined);
const mockCheckGithubFollowing = vi.fn<(username: string, isOrg?: boolean) => Promise<boolean>>().mockResolvedValue(false);
const mockFollowGithubUser = vi.fn<(username: string, isOrg?: boolean) => Promise<boolean>>().mockResolvedValue(true);
const mockUnfollowGithubUser = vi.fn<(username: string, isOrg?: boolean) => Promise<boolean>>().mockResolvedValue(true);

vi.mock('../../services/api', () => ({
  tauriApi: new Proxy(
    {},
    {
      get(_target, prop: string) {
        if (prop === 'then') return undefined;
        if (prop === 'getDeveloperProfile') return mockGetDeveloperProfile;
        if (prop === 'openUrl') return mockOpenUrl;
        if (prop === 'checkGithubFollowing') return mockCheckGithubFollowing;
        if (prop === 'followGithubUser') return mockFollowGithubUser;
        if (prop === 'unfollowGithubUser') return mockUnfollowGithubUser;
        if (prop === 'restoreOrFetchIconCycle') return async () => null;
        return async () => undefined;
      },
    },
  ),
}));

import { DeveloperProfileModal } from './index';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

function buildSampleProfile(overrides: Partial<DeveloperProfile> = {}): DeveloperProfile {
  return {
    login: 'huzi',
    name: 'Huzi',
    avatar_url: 'https://avatars.githubusercontent.com/huzi',
    html_url: 'https://github.com/huzi',
    bio: 'Building open-source desktop tools.',
    company: 'YeZi Lab',
    location: 'Shanghai',
    blog: 'yezi.dev',
    public_repos: 12,
    followers: 42,
    following: 5,
    repos_truncated: false,
    is_offline_fallback: false,
    repos: [
      {
        id: 'huzi/yezi',
        name: 'YeZi',
        full_name: 'huzi/yezi',
        description: '跨平台开源应用商店',
        description_en: 'Cross-platform open-source app store',
        html_url: 'https://github.com/huzi/yezi',
        stars: 120,
        forks: 8,
        language: 'Rust',
        has_releases: true,
        in_catalog: true,
        latest_release_tag: 'v0.2.1',
        icon: '🌱',
        icon_bg: '#16a34a',
        platforms: ['windows', 'linux'],
        license: 'MIT',
        is_verified: true,
        source: 'remote',
        is_fork: false,
        is_archived: false,
        pushed_at: '2026-12-03T10:00:00Z',
      },
      {
        id: 'huzi/local-tool',
        name: 'LocalTool',
        full_name: 'huzi/local-tool',
        description: '本地收录调试工具',
        html_url: 'https://github.com/huzi/local-tool',
        stars: 15,
        forks: 1,
        language: 'TypeScript',
        has_releases: true,
        in_catalog: true,
        latest_release_tag: 'v0.1.0',
        icon: '🛠️',
        platforms: ['windows'],
        is_verified: false,
        source: 'local',
        is_fork: false,
        is_archived: false,
        pushed_at: '2026-11-28T10:00:00Z',
      },
      {
        id: 'huzi/unknown-state',
        name: 'UnknownState',
        full_name: 'huzi/unknown-state',
        description: '已安装但纳管未就绪',
        html_url: 'https://github.com/huzi/unknown-state',
        stars: 8,
        forks: 0,
        language: 'Go',
        has_releases: true,
        in_catalog: true,
        latest_release_tag: 'v0.3.0',
        platforms: ['linux'],
        is_verified: false,
        source: 'remote',
        is_fork: false,
        is_archived: false,
      },
      {
        id: 'huzi/recent-repo',
        name: 'recent-repo',
        full_name: 'huzi/recent-repo',
        description: 'Updated very recently',
        html_url: 'https://github.com/huzi/recent-repo',
        stars: 5,
        forks: 1,
        language: 'Go',
        has_releases: false,
        in_catalog: false,
        license: 'Apache-2.0',
        is_fork: false,
        is_archived: false,
        pushed_at: '2026-12-04T01:00:00Z',
      },
      {
        id: 'huzi/popular-repo',
        name: 'popular-repo',
        full_name: 'huzi/popular-repo',
        description: 'High star utility',
        html_url: 'https://github.com/huzi/popular-repo',
        stars: 340,
        forks: 22,
        language: 'Rust',
        has_releases: false,
        in_catalog: false,
        license: 'MIT',
        is_fork: false,
        is_archived: true,
        pushed_at: '2026-10-01T00:00:00Z',
      },
      {
        id: 'huzi/r3',
        name: 'alpha-cli',
        full_name: 'huzi/r3',
        description: 'CLI helper',
        html_url: 'https://github.com/huzi/r3',
        stars: 2,
        forks: 0,
        language: 'Python',
        has_releases: false,
        in_catalog: false,
        is_fork: false,
        is_archived: false,
        pushed_at: '2026-11-15T00:00:00Z',
      },
      {
        id: 'huzi/r4',
        name: 'beta-lib',
        full_name: 'huzi/r4',
        description: 'Beta library',
        html_url: 'https://github.com/huzi/r4',
        stars: 3,
        forks: 0,
        language: 'Zig',
        has_releases: false,
        in_catalog: false,
        is_fork: false,
        is_archived: false,
        pushed_at: '2026-11-10T00:00:00Z',
      },
      {
        id: 'huzi/r5',
        name: 'gamma-mod',
        full_name: 'huzi/r5',
        description: 'Gamma module',
        html_url: 'https://github.com/huzi/r5',
        stars: 4,
        forks: 0,
        language: 'Lua',
        has_releases: false,
        in_catalog: false,
        is_fork: false,
        is_archived: false,
        pushed_at: '2026-11-05T00:00:00Z',
      },
      {
        id: 'huzi/r6',
        name: 'delta-docs',
        full_name: 'huzi/r6',
        description: 'Documentation repository',
        html_url: 'https://github.com/huzi/delta-docs',
        stars: 1,
        forks: 0,
        language: 'Shell',
        has_releases: false,
        in_catalog: false,
        is_fork: false,
        is_archived: false,
        pushed_at: '2026-11-01T00:00:00Z',
      },
      {
        id: 'huzi/forked-patch',
        name: 'forked-patch',
        full_name: 'huzi/forked-patch',
        description: 'External PR fork',
        html_url: 'https://github.com/huzi/forked-patch',
        stars: 999,
        forks: 0,
        language: 'C++',
        has_releases: false,
        in_catalog: false,
        is_fork: true,
        is_archived: false,
        pushed_at: '2026-12-04T02:00:00Z',
      },
    ],
    ...overrides,
  };
}

beforeEach(async () => {
  await i18n.changeLanguage('zh-CN');
  mockGetDeveloperProfile.mockReset();
  mockOpenUrl.mockClear();
  mockCheckGithubFollowing.mockReset().mockResolvedValue(false);
  mockFollowGithubUser.mockReset().mockResolvedValue(true);
  mockUnfollowGithubUser.mockReset().mockResolvedValue(true);
});

afterEach(() => {
  cleanup();
});

describe('DeveloperProfileModal', () => {
  it('renders profile header, cataloged 2-col cards with InstallActionButton, and verified/local badges', async () => {
    mockGetDeveloperProfile.mockResolvedValueOnce(buildSampleProfile());
    const onClose = vi.fn();
    const onOpenAppDetail = vi.fn();
    const onInstallApp = vi.fn().mockResolvedValue(undefined);

    const { container } = render(
      <DeveloperProfileModal
        developer="huzi"
        isOpen
        onClose={onClose}
        onOpenAppDetail={onOpenAppDetail}
        onInstallApp={onInstallApp}
        installedIds={new Set(['huzi/yezi', 'huzi/unknown-state'])}
        managedIds={new Set(['huzi/yezi'])}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText('Huzi')).toBeTruthy();
    });

    // 头部名片与元信息、指标条、语言条
    expect(screen.getByText('@huzi')).toBeTruthy();
    expect(screen.getByText('YeZi Lab')).toBeTruthy();
    expect(screen.getByText('Shanghai')).toBeTruthy();
    expect(screen.getByText('yezi.dev')).toBeTruthy();
    expect(screen.getByText('42')).toBeTruthy();
    expect(container.querySelector('.dev-lang-bar')).toBeTruthy();

    // 关闭按钮与应用详情同锚点：挂在名片头部右上角的 .modal-actions-header 操作组里
    const closeBtn = screen.getByRole('button', { name: '关闭开发者详情' });
    expect(closeBtn.className).toContain('modal-close-btn');
    expect(closeBtn.parentElement?.className).toBe('modal-actions-header');
    expect(closeBtn.closest('.modal-header')).toBeTruthy();

    // 已收录区域存在并包含 verified 与 local 两种徽标（多项时不加 is-single）
    const catalogedGrid = container.querySelector('.dev-cataloged-grid');
    expect(catalogedGrid?.classList.contains('is-single')).toBe(false);
    const catalogedCards = container.querySelectorAll('.dev-cataloged-card');
    expect(catalogedCards.length).toBe(3);
    expect(container.querySelector('.verified-badge:not(.verified-badge-local)')).toBeTruthy();
    expect(container.querySelector('.verified-badge-local')).toBeTruthy();

    // 已纳管应用按钮使用明确状态文案，不渲染 "✓ 安装" 歧义文案
    expect(container.textContent).not.toContain('✓ 安装');

    // 已纳管行点击主按钮走打开详情，未纳管行点击主按钮仅触发安装而不打开详情
    const managedCard = catalogedCards[0] as HTMLElement;
    const managedBtn = managedCard.querySelector('button[data-badge="managed"]') as HTMLButtonElement;
    expect(managedBtn).toBeTruthy();

    const localCard = catalogedCards[1] as HTMLElement;
    const installBtn = localCard.querySelector('button.btn-install') as HTMLButtonElement;
    fireEvent.click(installBtn);
    await waitFor(() => {
      expect(onInstallApp).toHaveBeenCalledWith('huzi/local-tool');
    });
    expect(onOpenAppDetail).not.toHaveBeenCalled();

    // 点击卡片本身关闭弹窗并跳转详情
    fireEvent.click(localCard);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onOpenAppDetail).toHaveBeenCalledWith('huzi/local-tool');
  });

  it('renders unknown placeholder when managedIds is null and hides fake stats in offline fallback', async () => {
    mockGetDeveloperProfile.mockResolvedValueOnce(
      buildSampleProfile({
        bio: null,
        company: null,
        location: null,
        blog: null,
        followers: 0,
        public_repos: 1,
        is_offline_fallback: true,
        repos: [buildSampleProfile().repos[0]],
      }),
    );

    const { container } = render(
      <DeveloperProfileModal
        developer="huzi"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set(['huzi/yezi'])}
        managedIds={null}
      />,
    );

    await waitFor(() => {
      expect(container.querySelector('.dev-offline-bar')).toBeTruthy();
    });
    expect(container.textContent).not.toContain('关注者');
    expect(container.querySelector('button[data-badge="unknown"]')).toBeTruthy();
    expect(container.querySelector('.dev-cataloged-grid.is-single')).toBeTruthy();
  });

  it('filters forks by default, supports fork toggle, sort switch, search reset, and row navigation', async () => {
    mockGetDeveloperProfile.mockResolvedValueOnce(buildSampleProfile());
    const onClose = vi.fn();
    const onOpenAppDetail = vi.fn();

    const { container } = render(
      <DeveloperProfileModal
        developer="huzi"
        isOpen
        onClose={onClose}
        onOpenAppDetail={onOpenAppDetail}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText('recent-repo')).toBeTruthy();
    });

    // 默认隐藏 Fork 仓库
    expect(screen.queryByText('forked-patch')).toBeNull();
    let rows = [...container.querySelectorAll('.dev-repo-row .dev-repo-name')].map((el) => el.textContent);
    expect(rows[0]).toBe('recent-repo');

    // 切换按星标排序：popular-repo (340★) 排第一
    fireEvent.click(screen.getByRole('tab', { name: '按星标' }));
    rows = [...container.querySelectorAll('.dev-repo-row .dev-repo-name')].map((el) => el.textContent);
    expect(rows[0]).toBe('popular-repo');

    // 勾选包含 Fork 后，forked-patch (999★) 出现在首位
    fireEvent.click(screen.getByRole('button', { name: /包含 Fork/ }));
    expect(screen.getByText('forked-patch')).toBeTruthy();
    rows = [...container.querySelectorAll('.dev-repo-row .dev-repo-name')].map((el) => el.textContent);
    expect(rows[0]).toBe('forked-patch');

    // 搜索过滤空态 + 重置筛选（存在非 Fork 仓时恢复默认隐藏 Fork）
    const searchInput = screen.getByPlaceholderText('筛选仓库...');
    fireEvent.change(searchInput, { target: { value: 'nonexistent-xyz' } });
    expect(container.querySelector('.dev-filter-empty')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '重置筛选' }));
    expect(screen.getByText('recent-repo')).toBeTruthy();
    expect(screen.queryByText('forked-patch')).toBeNull();

    // 点击外链不打开详情
    const popularRow = screen.getByText('popular-repo').closest('.dev-repo-row') as HTMLElement;
    const extLink = within(popularRow).getByRole('link', { name: '在 GitHub 中打开仓库' });
    fireEvent.click(extLink);
    expect(mockOpenUrl).toHaveBeenCalledWith('https://github.com/huzi/popular-repo');
    expect(onOpenAppDetail).not.toHaveBeenCalled();

    // 点击行本身打开详情
    fireEvent.click(popularRow);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onOpenAppDetail).toHaveBeenCalledWith('huzi/popular-repo');
  });

  it('shows error state and retries loading when retry button is clicked', async () => {
    mockGetDeveloperProfile
      .mockRejectedValueOnce(new Error('network timeout'))
      .mockResolvedValueOnce(buildSampleProfile());

    render(
      <DeveloperProfileModal
        developer="huzi"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText('获取开发者主页失败')).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: '重试' }));
    await waitFor(() => {
      expect(screen.getByText('Huzi')).toBeTruthy();
    });
    expect(mockGetDeveloperProfile).toHaveBeenCalledTimes(2);
  });

  it('renders disabled follow button when logged out and does not query follow state', async () => {
    mockGetDeveloperProfile.mockResolvedValueOnce(buildSampleProfile());

    render(
      <DeveloperProfileModal
        developer="huzi"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
        oauthUser={null}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText('Huzi')).toBeTruthy();
    });

    const followBtn = screen.getByRole('button', { name: '关注' }) as HTMLButtonElement;
    expect(followBtn.disabled).toBe(true);
    expect(followBtn.title).toBe('请先登录 GitHub 后再关注');
    expect(followBtn.className).toContain('btn-secondary');
    expect(mockCheckGithubFollowing).not.toHaveBeenCalled();
  });

  it('supports follow and unfollow toggle when logged in and updates follower count', async () => {
    mockGetDeveloperProfile.mockResolvedValueOnce(buildSampleProfile({ followers: 42 }));
    mockCheckGithubFollowing.mockResolvedValueOnce(false);

    render(
      <DeveloperProfileModal
        developer="huzi"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
        oauthUser={{
          login: 'viewer',
          avatar_url: 'https://avatars.githubusercontent.com/viewer',
          has_list_scope: true,
          is_expired: false,
        }}
      />,
    );

    await waitFor(() => {
      expect(mockCheckGithubFollowing).toHaveBeenCalledWith('huzi', false);
    });

    const followBtn = await waitFor(() => {
      const btn = screen.getByRole('button', { name: '关注' }) as HTMLButtonElement;
      expect(btn.disabled).toBe(false);
      return btn;
    });
    expect(followBtn.className).toContain('btn-primary');

    fireEvent.click(followBtn);
    await waitFor(() => {
      expect(mockFollowGithubUser).toHaveBeenCalledWith('huzi', false);
      expect(screen.getByRole('button', { name: '已关注' }).getAttribute('aria-pressed')).toBe('true');
    });
    expect(screen.getByText('43')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '已关注' }));
    await waitFor(() => {
      expect(mockUnfollowGithubUser).toHaveBeenCalledWith('huzi', false);
      expect(screen.getByRole('button', { name: '关注' }).getAttribute('aria-pressed')).toBe('false');
    });
    expect(screen.getByText('42')).toBeTruthy();
  });

  it('supports follow for organization accounts via isOrg flag and hides follow on self profile', async () => {
    mockGetDeveloperProfile.mockResolvedValueOnce(
      buildSampleProfile({ login: 'stablyai', account_type: 'organization' }),
    );
    mockCheckGithubFollowing.mockResolvedValueOnce(false);

    const { rerender } = render(
      <DeveloperProfileModal
        developer="stablyai"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
        oauthUser={{
          login: 'viewer',
          avatar_url: '',
          has_list_scope: true,
          has_org_scope: true,
          is_expired: false,
        }}
      />,
    );

    await waitFor(() => {
      expect(mockCheckGithubFollowing).toHaveBeenCalledWith('stablyai', true);
    });
    const orgFollowBtn = await waitFor(() => {
      const btn = screen.getByRole('button', { name: '关注' }) as HTMLButtonElement;
      expect(btn.disabled).toBe(false);
      return btn;
    });
    fireEvent.click(orgFollowBtn);
    await waitFor(() => {
      expect(mockFollowGithubUser).toHaveBeenCalledWith('stablyai', true);
    });

    mockGetDeveloperProfile.mockResolvedValueOnce(
      buildSampleProfile({ login: 'Huzi', account_type: 'user' }),
    );
    rerender(
      <DeveloperProfileModal
        developer="huzi"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
        oauthUser={{ login: 'huzi', avatar_url: '', has_list_scope: true, is_expired: false }}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText('@Huzi')).toBeTruthy();
    });
    expect(screen.queryByRole('button', { name: /关注/ })).toBeNull();
  });

  it('reveals forked repos on reset when others contains only forks', async () => {
    const forkOnly = buildSampleProfile().repos.filter((r) => r.is_fork);
    mockGetDeveloperProfile.mockResolvedValueOnce(buildSampleProfile({ repos: forkOnly }));

    const { container } = render(
      <DeveloperProfileModal
        developer="huzi"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
      />,
    );

    await waitFor(() => {
      expect(container.querySelector('.dev-filter-empty')).toBeTruthy();
    });
    fireEvent.click(screen.getByRole('button', { name: '重置筛选' }));
    expect(screen.getByText('forked-patch')).toBeTruthy();
  });

  it('surfaces follow probe failure in .dev-follow-error', async () => {
    mockGetDeveloperProfile.mockResolvedValueOnce(buildSampleProfile());
    mockCheckGithubFollowing.mockRejectedValueOnce('GitHub 授权已失效 (401)，请重新登录');

    render(
      <DeveloperProfileModal
        developer="huzi"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
        oauthUser={{ login: 'viewer', avatar_url: '', has_list_scope: true, is_expired: false }}
      />,
    );

    const alert = await waitFor(() => screen.getByRole('alert'));
    expect(alert.className).toContain('dev-follow-error');
    expect(alert.textContent).toContain('401');
  });

  it('disables follow with offline notice tooltip when logged in and offline fallback', async () => {
    mockGetDeveloperProfile.mockResolvedValueOnce(
      buildSampleProfile({ is_offline_fallback: true }),
    );

    render(
      <DeveloperProfileModal
        developer="huzi"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
        oauthUser={{ login: 'viewer', avatar_url: '', has_list_scope: true, is_expired: false }}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText('Huzi')).toBeTruthy();
    });
    const followBtn = screen.getByRole('button', { name: '关注' }) as HTMLButtonElement;
    expect(followBtn.disabled).toBe(true);
    expect(followBtn.className).toContain('btn-secondary');
    expect(followBtn.title).toBe('离线或请求受限，当前仅展示本地已收录应用');
    expect(mockCheckGithubFollowing).not.toHaveBeenCalled();
  });

  it('does not fire follow probe for previous developer when switching developer or reopening', async () => {
    mockGetDeveloperProfile.mockResolvedValueOnce(buildSampleProfile({ login: 'alice', name: 'Alice' }));
    mockCheckGithubFollowing.mockResolvedValue(false);

    const oauthUser = { login: 'viewer', avatar_url: '', has_list_scope: true, is_expired: false };
    const { rerender } = render(
      <DeveloperProfileModal
        developer="alice"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
        oauthUser={oauthUser}
      />,
    );

    await waitFor(() => {
      expect(mockCheckGithubFollowing).toHaveBeenCalledTimes(1);
      expect(mockCheckGithubFollowing).toHaveBeenCalledWith('alice', false);
    });

    // 关闭并切换到新开发者：新开发者 profile 尚在加载中时不应拿旧 profile 触发探测
    let resolveBob!: (profile: DeveloperProfile) => void;
    mockGetDeveloperProfile.mockImplementationOnce(
      () =>
        new Promise<DeveloperProfile>((resolve) => {
          resolveBob = resolve;
        }),
    );

    rerender(
      <DeveloperProfileModal
        developer="alice"
        isOpen={false}
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
        oauthUser={oauthUser}
      />,
    );
    rerender(
      <DeveloperProfileModal
        developer="bob"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
        oauthUser={oauthUser}
      />,
    );

    expect(mockCheckGithubFollowing).toHaveBeenCalledTimes(1);

    resolveBob(buildSampleProfile({ login: 'bob', name: 'Bob' }));
    await waitFor(() => {
      expect(mockCheckGithubFollowing).toHaveBeenCalledTimes(2);
      expect(mockCheckGithubFollowing).toHaveBeenLastCalledWith('bob', false);
    });
  });

  it('renders role tags for non-personal accounts and hides follow on non-followable roles', async () => {
    mockGetDeveloperProfile.mockResolvedValueOnce(
      buildSampleProfile({ login: 'spacedriveapp', name: 'Spacedrive', account_type: 'organization' }),
    );
    mockCheckGithubFollowing.mockResolvedValueOnce(false);
    const oauthUser = {
      login: 'viewer',
      avatar_url: '',
      has_list_scope: true,
      has_org_scope: true,
      is_expired: false,
    };

    const { container, rerender } = render(
      <DeveloperProfileModal
        developer="spacedriveapp"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
        oauthUser={oauthUser}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText('组织')).toBeTruthy();
    });
    const orgFollowBtn = await waitFor(() => {
      const btn = screen.getByRole('button', { name: '关注' }) as HTMLButtonElement;
      expect(btn.disabled).toBe(false);
      return btn;
    });
    expect(orgFollowBtn.title).toBe('在 GitHub 上关注该组织');
    expect(container.querySelector('.dev-profile-role-tag')?.getAttribute('data-account-type')).toBe('organization');
    expect(screen.getByText('关注者')).toBeTruthy();

    mockGetDeveloperProfile.mockResolvedValueOnce(
      buildSampleProfile({ login: 'alice', name: 'Alice', account_type: 'user' }),
    );
    mockCheckGithubFollowing.mockResolvedValueOnce(false);
    rerender(
      <DeveloperProfileModal
        developer="alice"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
        oauthUser={oauthUser}
      />,
    );
    await waitFor(() => {
      expect(screen.getByText('@alice')).toBeTruthy();
    });
    expect(container.querySelector('.dev-profile-role-tag')).toBeNull();
    expect(screen.getByText('关注者')).toBeTruthy();

    // The profile DOM can commit before the passive effect starts its follow probe.
    const expectedProbes = [['spacedriveapp', true], ['alice', false]];
    await waitFor(() => expect(mockCheckGithubFollowing.mock.calls).toEqual(expectedProbes));
    for (const [login, accountType, label] of [
      ['dependabot', 'bot', '机器人'],
      ['ghost-mannequin', 'mannequin', '占位账号'],
      ['acme-ent', 'enterprise', '企业'],
    ] as const) {
      mockGetDeveloperProfile.mockResolvedValueOnce(
        buildSampleProfile({ login, name: login, account_type: accountType }),
      );
      rerender(
        <DeveloperProfileModal
          developer={login}
          isOpen
          onClose={() => {}}
          onOpenAppDetail={() => {}}
          onInstallApp={async () => {}}
          installedIds={new Set()}
          managedIds={new Set()}
          oauthUser={oauthUser}
        />,
      );
      await waitFor(() => {
        expect(screen.getByText(label)).toBeTruthy();
      });
      expect(screen.queryByRole('button', { name: /关注/ })).toBeNull();
      expect(screen.queryByText('关注者')).toBeNull();
    }
    expect(mockCheckGithubFollowing.mock.calls).toEqual(expectedProbes);
  });

  it('gates org follow probe and button when oauthUser.has_org_scope is false', async () => {
    mockGetDeveloperProfile.mockResolvedValueOnce(
      buildSampleProfile({ login: 'spacedriveapp', name: 'Spacedrive', account_type: 'organization' }),
    );

    render(
      <DeveloperProfileModal
        developer="spacedriveapp"
        isOpen
        onClose={() => {}}
        onOpenAppDetail={() => {}}
        onInstallApp={async () => {}}
        installedIds={new Set()}
        managedIds={new Set()}
        oauthUser={{
          login: 'viewer',
          avatar_url: '',
          has_list_scope: true,
          has_org_scope: false,
          is_expired: false,
        }}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText('Spacedrive')).toBeTruthy();
    });
    expect(mockCheckGithubFollowing).not.toHaveBeenCalled();

    const followBtn = screen.getByRole('button', { name: '关注' }) as HTMLButtonElement;
    expect(followBtn.disabled).toBe(true);
    expect(followBtn.className).toContain('btn-secondary');
    expect(followBtn.title).toBe(i18n.t('developer_profile.follow_org_scope_hint'));

    fireEvent.click(followBtn);
    expect(mockFollowGithubUser).not.toHaveBeenCalled();
  });
});
