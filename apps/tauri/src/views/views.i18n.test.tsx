import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import i18n from '../i18n';
import { CategoriesView } from './CategoriesView';
import { InstalledView } from './InstalledView';
import { FavoritesView } from './FavoritesView';
import { RulesManagerModal } from '../components/RulesManagerModal';
import { AppDetailViewModel, AppSummary, InstalledApp, UpdateRule } from '../types';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

afterEach(async () => {
  cleanup();
  await i18n.changeLanguage('zh-CN');
});

const MOCK_APP: AppSummary = {
  id: 'test/demo-app',
  name: 'Demo App',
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

const MOCK_INSTALLED: InstalledApp = {
  app_id: 'test/demo-app',
  app_name: 'Demo App',
  version: '1.2.0',
  installed_at: 1700000000,
  install_path: 'C:\\Apps\\demo',
  install_method: 'direct_zip',
  asset_name: 'demo.zip',
  asset_sha256: 'abc123',
};

const MOCK_RULE: UpdateRule = {
  app_id: 'test/demo-app',
  skipped_version: '1.3.0',
  is_frozen: true,
  is_hidden: false,
  updated_at: 1700000000,
};

describe('Content Views Internationalization (zh-CN <-> en-US)', () => {
  describe('CategoriesView i18n', () => {
    it('switches category titles and descriptions between Chinese and English', async () => {
      await i18n.changeLanguage('zh-CN');
      const { unmount } = render(
        <CategoriesView
          apps={[MOCK_APP]}
          installedIds={new Set()}
          favoriteIds={new Set()}
          onOpenDetail={() => {}}
          onQuickInstall={() => {}}
          onToggleFavorite={() => {}}
          onResetPlatformFilter={() => {}}
        />,
      );

      expect(screen.getByText('分类浏览')).toBeTruthy();
      expect(screen.getByText('开发工具')).toBeTruthy();
      expect(screen.getByText('IDE, 编辑器, 调试台, 版本控制')).toBeTruthy();
      unmount();

      await i18n.changeLanguage('en-US');
      render(
        <CategoriesView
          apps={[MOCK_APP]}
          installedIds={new Set()}
          favoriteIds={new Set()}
          onOpenDetail={() => {}}
          onQuickInstall={() => {}}
          onToggleFavorite={() => {}}
          onResetPlatformFilter={() => {}}
        />,
      );

      expect(screen.getByText('Categories')).toBeTruthy();
      expect(screen.getByText('Development')).toBeTruthy();
      expect(screen.getByText('IDEs, editors, terminals, and version control')).toBeTruthy();
    });
  });

  describe('InstalledView i18n', () => {
    it('switches toolbar and empty state between Chinese and English', async () => {
      await i18n.changeLanguage('zh-CN');
      const { unmount } = render(
        <InstalledView
          installedApps={[]}
          onLaunch={() => {}}
          onPreviewUninstall={() => {}}
          onOpenRules={() => {}}
          onScanSystemApps={() => {}}
        />,
      );

      expect(screen.getByText('我的应用')).toBeTruthy();
      expect(document.querySelector('.page-title .count-badge')).toBeNull();
      // 空列表态本身有一个「扫描本地」，顶栏工具收在「更多工具」菜单里
      expect(screen.getAllByRole('button', { name: '扫描本地' })).toHaveLength(1);
      expect(screen.getByText('暂无已安装应用')).toBeTruthy();
      fireEvent.click(screen.getByRole('button', { name: '更多工具' }));
      expect(screen.getByText('规则')).toBeTruthy();
      expect(screen.getAllByRole('button', { name: '扫描本地' })).toHaveLength(2);
      unmount();

      await i18n.changeLanguage('en-US');
      render(
        <InstalledView
          installedApps={[]}
          onLaunch={() => {}}
          onPreviewUninstall={() => {}}
          onOpenRules={() => {}}
          onScanSystemApps={() => {}}
        />,
      );

      expect(screen.getByText('My Apps')).toBeTruthy();
      expect(document.querySelector('.page-title .count-badge')).toBeNull();
      expect(screen.getAllByRole('button', { name: 'Scan Local' })).toHaveLength(1);
      expect(screen.getByText('No Installed Apps')).toBeTruthy();
      fireEvent.click(screen.getByRole('button', { name: 'More Tools' }));
      expect(screen.getByText('Rules')).toBeTruthy();
      expect(screen.getAllByRole('button', { name: 'Scan Local' })).toHaveLength(2);
    });

    it('switches installed item action buttons between Chinese and English', async () => {
      await i18n.changeLanguage('zh-CN');
      const { unmount } = render(
        <InstalledView
          installedApps={[MOCK_INSTALLED]}
          onLaunch={() => {}}
          onPreviewUninstall={() => {}}
        />,
      );

      expect(screen.getByRole('button', { name: '启动' })).toBeTruthy();
      // 卸载收在更多菜单里
      fireEvent.click(screen.getByRole('button', { name: '更多操作' }));
      expect(screen.getByText('卸载')).toBeTruthy();
      unmount();

      await i18n.changeLanguage('en-US');
      render(
        <InstalledView
          installedApps={[MOCK_INSTALLED]}
          onLaunch={() => {}}
          onPreviewUninstall={() => {}}
        />,
      );

      expect(screen.getByRole('button', { name: 'Launch' })).toBeTruthy();
      fireEvent.click(screen.getByRole('button', { name: 'More' }));
      expect(screen.getByText('Uninstall')).toBeTruthy();
    });

    it('renders installed list directly without card mode toggle', async () => {
      await i18n.changeLanguage('zh-CN');
      const { container } = render(
        <InstalledView
          installedApps={[MOCK_INSTALLED]}
          onLaunch={() => {}}
          onPreviewUninstall={() => {}}
        />,
      );

      // 仅渲染列表容器，无卡片网格
      expect(container.querySelector('.app-grid')).toBeNull();
      expect(container.querySelector('.manage-list')).toBeTruthy();
      expect(container.querySelector('.manage-row')).toBeTruthy();
      expect(screen.getByText('Demo App')).toBeTruthy();
      expect(screen.getByRole('button', { name: '启动' })).toBeTruthy();

      // 无视图模式切换按钮与分段控制器
      expect(screen.queryByRole('button', { name: /^卡片$/ })).toBeNull();
      expect(screen.queryByRole('button', { name: /^列表$/ })).toBeNull();
      expect(container.querySelector('.segmented-group')).toBeNull();
    });
  });

  describe('FavoritesView i18n', () => {
    it('switches tabs, placeholders, and empty states between Chinese and English', async () => {
      await i18n.changeLanguage('zh-CN');
      const { unmount } = render(
        <FavoritesView
          apps={[]}
          favoriteIds={new Set()}
          installedIds={new Set()}
          onOpenDetail={() => {}}
          onQuickInstall={() => {}}
          onToggleFavorite={() => {}}
        />,
      );

      expect(screen.getByRole('tab', { name: '收藏 0' })).toBeTruthy();
      expect(screen.getByRole('tab', { name: '关注 0' })).toBeTruthy();
      expect(screen.getByText('Star 同步')).toBeTruthy();
      expect(screen.getByPlaceholderText('搜索应用或仓库...')).toBeTruthy();
      expect(screen.getByText('收藏夹还是空的')).toBeTruthy();
      unmount();

      await i18n.changeLanguage('en-US');
      render(
        <FavoritesView
          apps={[]}
          favoriteIds={new Set()}
          installedIds={new Set()}
          onOpenDetail={() => {}}
          onQuickInstall={() => {}}
          onToggleFavorite={() => {}}
        />,
      );

      expect(screen.getByRole('tab', { name: 'Favorites 0' })).toBeTruthy();
      expect(screen.getByRole('tab', { name: 'Watched 0' })).toBeTruthy();
      expect(screen.getByText('Star Sync')).toBeTruthy();
      expect(screen.getByPlaceholderText('Search apps or repos...')).toBeTruthy();
      expect(screen.getByText('Favorites list is empty')).toBeTruthy();
    });
  });

  describe('RulesManagerModal skip version', () => {
    it('offers 跳过版本 on a hidden rule with a pending update and skips its latest version', async () => {
      await i18n.changeLanguage('zh-CN');
      const onSkipVersion = vi.fn(async () => {});
      render(
        <RulesManagerModal
          isOpen={true}
          onClose={() => {}}
          updateRules={[
            { app_id: 'yetone/magpie', skipped_version: null, is_frozen: false, is_hidden: true, updated_at: 1700000000 },
            { app_id: 'neovim/neovim', skipped_version: null, is_frozen: true, is_hidden: false, updated_at: 1700000000 },
          ]}
          updatesById={
            new Map([
              ['yetone/magpie', { app_id: 'yetone/magpie', app_name: 'magpie', current_version: '0.1.3959', latest_version: '0.1.4000', changelog: '' }],
            ])
          }
          onClearRuleSkip={async () => {}}
          onToggleRuleFrozen={async () => {}}
          onToggleRuleHidden={async () => {}}
          onSkipVersion={onSkipVersion}
        />,
      );

      const skipButtons = screen.getAllByRole('button', { name: '跳过版本' });
      expect(skipButtons).toHaveLength(1);
      fireEvent.click(skipButtons[0]);
      await waitFor(() => expect(onSkipVersion).toHaveBeenCalledWith('yetone/magpie', '0.1.4000'));
    });
  });

  describe('RulesManagerModal i18n', () => {
    it('switches modal title, tabs, and action buttons between Chinese and English', async () => {
      await i18n.changeLanguage('zh-CN');
      const { unmount } = render(
        <RulesManagerModal
          isOpen={true}
          onClose={() => {}}
          updateRules={[MOCK_RULE]}
          installedApps={[MOCK_INSTALLED]}
          onClearRuleSkip={async () => {}}
          onToggleRuleFrozen={async () => {}}
          onToggleRuleHidden={async () => {}}
        />,
      );

      expect(screen.getByRole('heading', { name: '规则管理' })).toBeTruthy();
      expect(screen.getByText('新建规则')).toBeTruthy();
      expect(screen.getByRole('tab', { name: '全部 1' })).toBeTruthy();
      expect(screen.getByRole('tab', { name: '跳过 1' })).toBeTruthy();
      expect(screen.getByRole('tab', { name: '锁定 1' })).toBeTruthy();
      expect(screen.getByRole('tab', { name: '隐藏 0' })).toBeTruthy();
      expect(screen.getByRole('tab', { name: '已读 0' })).toBeTruthy();
      expect(screen.getByText('跳过 1.3.0')).toBeTruthy();
      expect(screen.getByText('已锁定版本')).toBeTruthy();
      expect(screen.getByText(/生效于: 2023/)).toBeTruthy();
      expect(screen.queryByText(/1970/)).toBeNull();
      expect(screen.getByText('恢复提醒')).toBeTruthy();
      expect(screen.getByText('解锁版本')).toBeTruthy();
      expect(screen.getByText('完成')).toBeTruthy();
      unmount();

      await i18n.changeLanguage('en-US');
      render(
        <RulesManagerModal
          isOpen={true}
          onClose={() => {}}
          updateRules={[MOCK_RULE]}
          installedApps={[MOCK_INSTALLED]}
          onClearRuleSkip={async () => {}}
          onToggleRuleFrozen={async () => {}}
          onToggleRuleHidden={async () => {}}
        />,
      );

      expect(screen.getByRole('heading', { name: 'Rules' })).toBeTruthy();
      expect(screen.getByText('New Rule')).toBeTruthy();
      expect(screen.getByRole('tab', { name: 'All 1' })).toBeTruthy();
      expect(screen.getByRole('tab', { name: 'Skipped 1' })).toBeTruthy();
      expect(screen.getByRole('tab', { name: 'Locked 1' })).toBeTruthy();
      expect(screen.getByRole('tab', { name: 'Hidden 0' })).toBeTruthy();
      expect(screen.getByRole('tab', { name: 'Seen 0' })).toBeTruthy();
      expect(screen.getByText('Skip 1.3.0')).toBeTruthy();
      expect(screen.getByText('Version Pinned')).toBeTruthy();
      expect(screen.getByText(/Effective from: .*2023/)).toBeTruthy();
      expect(screen.queryByText(/1970/)).toBeNull();
      expect(screen.getByText('Restore Reminder')).toBeTruthy();
      expect(screen.getByText('Unpin Version')).toBeTruthy();
      expect(screen.getByText('Done')).toBeTruthy();
    });
  });

  describe('InstalledView updates i18n', () => {
    it('switches the updates filter, check button and up-to-date state between Chinese and English', async () => {
      await i18n.changeLanguage('zh-CN');
      const { unmount } = render(
        <InstalledView
          installedApps={[MOCK_INSTALLED]}
          updates={[]}
          isChecking={false}
          onCheckUpdates={async () => {}}
          onApplyUpdate={async () => {}}
          onBatchUpdateAll={async () => {}}
          onLaunch={() => {}}
          onPreviewUninstall={() => {}}
        />,
      );

      expect(screen.getByText('检查更新')).toBeTruthy();
      fireEvent.click(screen.getByRole('tab', { name: '更新 0' }));
      expect(screen.getByText('已是最新版本')).toBeTruthy();
      unmount();

      await i18n.changeLanguage('en-US');
      render(
        <InstalledView
          installedApps={[MOCK_INSTALLED]}
          updates={[]}
          isChecking={false}
          onCheckUpdates={async () => {}}
          onApplyUpdate={async () => {}}
          onBatchUpdateAll={async () => {}}
          onLaunch={() => {}}
          onPreviewUninstall={() => {}}
        />,
      );

      expect(screen.getByText('Check Updates')).toBeTruthy();
      fireEvent.click(screen.getByRole('tab', { name: 'Updates 0' }));
      expect(screen.getByText('Up to Date')).toBeTruthy();
    });

    it('renders updateRulesCount as a CountBadge on the rules button', () => {
      const { container } = render(
        <InstalledView
          installedApps={[]}
          updateRulesCount={2}
          onOpenRules={() => {}}
          onLaunch={() => {}}
          onPreviewUninstall={() => {}}
        />,
      );

      fireEvent.click(screen.getByRole('button', { name: '更多工具' }));
      const badge = container.querySelector('.page-header-actions .count-badge');
      expect(badge).toBeTruthy();
      expect(badge?.textContent).toBe('2');
    });
  });

  describe('App Bilingual Display (zh-CN <-> en-US)', () => {
    const BILINGUAL_APP: AppSummary = {
      id: 'rustdesk/rustdesk',
      name: 'RustDesk',
      description: '开箱即用的开源远程桌面控制客户端',
      description_en: 'An open-source remote desktop client software',
      owner: 'rustdesk',
      repo: 'rustdesk',
      icon: '',
      icon_bg: '#f97316',
      stars: 120000,
      forks: 18000,
      license: 'AGPL-3.0',
      latest_version: '1.4.9',
      category: 'system',
      category_name: '系统实用',
      is_verified: true,
      forge: 'github',
      forge_host: 'github.com',
      homepage: null,
      platforms: ['windows'],
    };

    it('switches app name, description and category in AppCard between Chinese and English', async () => {
      const { AppCard } = await import('../components/AppCard');

      // 1. 中文模式
      await i18n.changeLanguage('zh-CN');
      const { unmount } = render(
        <AppCard
          app={BILINGUAL_APP}
          isInstalled={false}
          isManaged={false}
          platformLoading={false}
          onOpenDetail={() => {}}
          onQuickInstall={() => {}}
        />,
      );

      expect(screen.getByText('RustDesk')).toBeTruthy();
      expect(screen.getByText('开箱即用的开源远程桌面控制客户端')).toBeTruthy();
      expect(screen.getByText(/rustdesk · 系统实用/)).toBeTruthy();
      unmount();

      // 2. 英文模式
      await i18n.changeLanguage('en-US');
      render(
        <AppCard
          app={BILINGUAL_APP}
          isInstalled={false}
          isManaged={false}
          platformLoading={false}
          onOpenDetail={() => {}}
          onQuickInstall={() => {}}
        />,
      );

      expect(screen.getByText('RustDesk')).toBeTruthy();
      expect(screen.getByText('An open-source remote desktop client software')).toBeTruthy();
      expect(screen.getByText(/rustdesk · System Utilities/)).toBeTruthy();
    });

    it('switches installed app display name in InstalledView between Chinese and English', async () => {
      const installed: InstalledApp = {
        app_id: 'rustdesk/rustdesk',
        app_name: 'RustDesk',
        version: '1.4.9',
        installed_at: 1700000000,
        install_path: 'C:\\RustDesk',
        install_method: 'setup_exe',
        asset_name: 'rustdesk.exe',
        asset_sha256: 'hash123',
      };

      // 1. 中文模式
      await i18n.changeLanguage('zh-CN');
      const { unmount } = render(
        <InstalledView
          installedApps={[installed]}
          apps={[BILINGUAL_APP]}
          onLaunch={() => {}}
          onPreviewUninstall={() => {}}
        />,
      );

      expect(screen.getAllByText('RustDesk').length).toBeGreaterThan(0);
      unmount();

      // 2. 英文模式
      await i18n.changeLanguage('en-US');
      render(
        <InstalledView
          installedApps={[installed]}
          apps={[BILINGUAL_APP]}
          onLaunch={() => {}}
          onPreviewUninstall={() => {}}
        />,
      );

      expect(screen.getAllByText('RustDesk').length).toBeGreaterThan(0);
    });

    it('switches app name, description and category in AppDetailModal between Chinese and English', async () => {
      const { AppDetailModal } = await import('../components/AppDetailModal');
      const detailApp: AppDetailViewModel = {
        ...BILINGUAL_APP,
        readme_markdown: '# Readme',
        releases: [],
        changelog: '',
      };

      // 1. 中文模式
      await i18n.changeLanguage('zh-CN');
      const { unmount } = render(
        <AppDetailModal
          app={detailApp}
          isInstalled={false}
          platformLoading={false}
          onClose={() => {}}
          onInstall={async () => {}}
          onLaunch={() => {}}
        />,
      );

      expect(screen.getByText('RustDesk')).toBeTruthy();
      expect(screen.getByText('开箱即用的开源远程桌面控制客户端')).toBeTruthy();
      expect(screen.getByText('系统实用')).toBeTruthy();
      unmount();

      // 2. 英文模式
      await i18n.changeLanguage('en-US');
      render(
        <AppDetailModal
          app={detailApp}
          isInstalled={false}
          platformLoading={false}
          onClose={() => {}}
          onInstall={async () => {}}
          onLaunch={() => {}}
        />,
      );

      expect(screen.getByText('RustDesk')).toBeTruthy();
      expect(screen.getByText('An open-source remote desktop client software')).toBeTruthy();
      expect(screen.getByText('System Utilities')).toBeTruthy();
    });
  });
});
