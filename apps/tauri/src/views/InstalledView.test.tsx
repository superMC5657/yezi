/**
 * InstalledView 交互与契约测试。
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import i18n from '../i18n';
import { tauriApi } from '../services/api';
import { handleBuildCollectionDeepLink as build } from '../demo/handlers/collection';
import { ReviewContext, useReviewQueue } from '../app/hooks/useReviewQueue';
import { UninstallReviewDialog } from '../app/UninstallReviewDialog';
import { InstalledView } from './InstalledView';
import debRebuildReceipt from '../../../../tests/fixtures/deb_rebuild_update.json';
// 预热懒加载的分享弹窗模块：全量并行跑时首次动态 import 的转换耗时可能超过 findBy 默认 1s。
import '../components/CollectionShareModal';
import type { InstalledApp, UpdateItem, UpdateRule } from '../types';
import {
  buildRulesMap,
  buildUpdatesMap,
  inferInstalledFallbackPlatforms,
  selectUpdatableInstalled,
} from './manage/manageModel';
import {
  resolveInstalledPlatformRows,
  selectPlatformFilteredInstalled,
  selectPlatformFilteredUpdates,
} from '../app/selectors';
import { makeApp } from './test-utils/filterFixture';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

const INSTALLED_LIST: InstalledApp[] = [
  {
    app_id: 'neovim/neovim',
    app_name: 'Neovim',
    version: 'v0.12.6',
    installed_at: 1794440000,
    install_method: 'msi',
    install_path: 'C:\\Program Files\\Neovim\\bin\\nvim.exe',
    asset_name: 'nvim-win64.msi',
    asset_sha256: 'abc',
  },
  {
    app_id: 'genymobile/scrcpy',
    app_name: 'scrcpy',
    version: '5.0.1',
    installed_at: 1790000000,
    install_method: 'portable_zip',
    install_path: '',
    asset_name: 'scrcpy.zip',
    asset_sha256: 'def',
  },
  {
    app_id: 'alex/alpha',
    app_name: 'AlphaTool',
    version: '1.0.0',
    installed_at: 1780000000,
    install_method: 'setup_exe',
    install_path: 'C:\\Tools\\Alpha\\alpha.exe',
    asset_name: 'alpha.exe',
    asset_sha256: 'ghi',
  },
];

const RULES: UpdateRule[] = [
  { app_id: 'genymobile/scrcpy', is_frozen: true, is_hidden: false, updated_at: 1790000100 },
  { app_id: 'alex/alpha', is_frozen: false, is_hidden: true, updated_at: 1790000200 },
];

const UPDATES: UpdateItem[] = [
  {
    app_id: 'neovim/neovim',
    app_name: 'Neovim',
    current_version: 'v0.12.6',
    latest_version: 'v0.13.0',
    changelog: '### Highlights\n- Faster startup',
  },
];

afterEach(async () => {
  cleanup();
  await i18n.changeLanguage('zh-CN');
});

describe('InstalledView redesigned workbench', () => {
  it('keeps Check Updates as the single primary CTA when nothing needs updating', () => {
    const { container } = render(
      <InstalledView
        installedApps={INSTALLED_LIST}
        updateRules={RULES}
        onLaunch={() => {}}
        onPreviewUninstall={() => {}}
        onOpenRules={() => {}}
        onScanSystemApps={() => {}}
        onCheckUpdates={async () => {}}
      />,
    );

    const primaryButtons = container.querySelectorAll('button.btn-primary');
    expect(primaryButtons.length).toBe(1);
    expect(primaryButtons[0].textContent).toContain('检查更新');

    // 无更新时顶栏仅「检查更新」+「更多工具」2 个按钮，工具项收纳在「更多工具」菜单内
    const headerButtons = container.querySelectorAll('.page-header-actions > button, .page-header-actions > div > button');
    expect(headerButtons.length).toBe(2);
    expect(headerButtons[0].textContent).toContain('检查更新');
    expect(headerButtons[1].getAttribute('aria-label')).toBe('更多工具');
    expect(screen.queryByRole('button', { name: /^刷新$/ })).toBeNull();
    // 导出清单只在设置页，「我的应用」顶栏不提供；无更新时不出现「全部更新」
    expect(screen.queryByRole('button', { name: /导出清单/ })).toBeNull();
    expect(screen.queryByRole('button', { name: '全部更新' })).toBeNull();
    expect(screen.queryByRole('button', { name: '扫描本地' })).toBeNull();
    expect(screen.queryByRole('button', { name: /^规则/ })).toBeNull();
    expect(screen.queryByRole('button', { name: '分享清单' })).toBeNull();

    // 展开「更多工具」后可见扫描本地、规则（带数量角标）与分享清单
    fireEvent.click(screen.getByRole('button', { name: '更多工具' }));
    expect(screen.getByRole('button', { name: '扫描本地' })).toBeTruthy();
    expect(screen.getByRole('button', { name: /规则\s*2$/ })).toBeTruthy();
    expect(screen.getByRole('button', { name: '分享清单' })).toBeTruthy();

    // 没有更新的行不出现文字按钮：「启动」与「更多操作」都是图标（已隐藏的 AlphaTool 不在「全部」里）
    const rowButtons = [...container.querySelectorAll('.installed-actions-group button')];
    expect(rowButtons.map((b) => b.getAttribute('aria-label'))).toEqual(['启动', '更多操作', '启动', '更多操作']);
    for (const button of rowButtons) expect(button.className).toContain('btn-icon-only');

    // 平时只露出版本；安装方式、日期与路径收在悬停才显示的区域
    const extra = screen.getByText('MSI').closest('.manage-row-extra') as HTMLElement;
    expect(extra.textContent).toContain('安装于');
    expect(extra.querySelector('.manage-path-chip')).toBeTruthy();
    expect(extra.querySelector('.manage-version')).toBeNull();
    expect(screen.getByText('Portable').closest('.manage-row-extra')).toBeTruthy();
  });

  it('filters by status tabs, searches by name/path, and toggles sort order', () => {
    const { container } = render(
      <InstalledView
        installedApps={INSTALLED_LIST}
        updateRules={RULES}
        onLaunch={() => {}}
        onPreviewUninstall={() => {}}
      />,
    );

    expect(screen.queryByText('AlphaTool')).toBeNull();
    fireEvent.click(screen.getByRole('tab', { name: '已隐藏 1' }));
    expect(screen.getByText('AlphaTool')).toBeTruthy();
    expect(screen.queryByText('Neovim')).toBeNull();

    fireEvent.click(screen.getByRole('tab', { name: /锁定/ }));
    expect(screen.getByText('scrcpy')).toBeTruthy();
    expect(screen.queryByText('Neovim')).toBeNull();

    // 切回「全部」（计数不含已隐藏）并按名称 A-Z 排序
    fireEvent.click(screen.getByRole('tab', { name: '全部 2' }));
    fireEvent.click(screen.getByRole('button', { name: '最近安装' }));
    expect(screen.getByRole('button', { name: '名称 A–Z' })).toBeTruthy();

    const names = Array.from(container.querySelectorAll('.manage-app-name')).map((el) => el.textContent);
    expect(names).toEqual(['Neovim', 'scrcpy']);

    // 搜索也不会把已隐藏的应用带回「全部」
    fireEvent.change(screen.getByPlaceholderText('筛选应用...'), { target: { value: 'alpha' } });
    expect(screen.queryByText('AlphaTool')).toBeNull();
    fireEvent.change(screen.getByPlaceholderText('筛选应用...'), { target: { value: '' } });

    // 搜索过滤 + 空状态重置
    const input = screen.getByPlaceholderText('筛选应用...');
    fireEvent.change(input, { target: { value: 'does-not-exist' } });
    expect(screen.getByText('没有匹配的已安装应用')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '重置筛选' }));
    expect(screen.getByText('Neovim')).toBeTruthy();
  });

  it('marks self-managed apps and leaves out tools, lock and uninstall', () => {
    render(
      <InstalledView
        installedApps={[
          { ...INSTALLED_LIST[0], install_method: 'self_managed', install_scope: 'self_managed', version: '', version_source: 'manual' },
          INSTALLED_LIST[2],
        ]}
        onProbeVersion={async () => true}
        onSetVersion={async () => true}
        updateRules={[]}
        onLaunch={() => {}}
        onPreviewUninstall={() => {}}
        onOpenDetail={() => {}}
        onToggleRuleFrozen={async () => {}}
        onToggleRuleHidden={async () => {}}
        onUnmanage={async () => {}}
      />,
    );
    const menuOf = (index: number) => {
      const trigger = screen.getAllByRole('button', { name: '更多操作' })[index];
      fireEvent.click(trigger);
      const labels = [...document.querySelectorAll('.manage-row.is-menu-open .flyout-item')].map((el) => el.textContent);
      fireEvent.click(trigger);
      return labels;
    };
    const mark = screen.getAllByText('自行更新');
    expect(mark).toHaveLength(1);
    // 状态一直可见，不藏在悬停才出现的区域里
    expect(mark[0].closest('.manage-row-extra')).toBeNull();
    expect(screen.queryByText('self_managed')).toBeNull();
    expect(menuOf(0)).toEqual(['查看应用详情', '复制安装路径', '隐藏应用', '取消管理']);
    expect(menuOf(1)).toEqual(['终端与工具选项', '查看应用详情', '复制安装路径', '锁定版本', '隐藏应用', '卸载', '取消管理']);
  });

  it('copies install path via integrated path chip without throwing and opens detail from menu', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    });
    const onOpenDetail = vi.fn();

    render(
      <InstalledView
        installedApps={[INSTALLED_LIST[0]]}
        onOpenDetail={onOpenDetail}
        onLaunch={() => {}}
        onPreviewUninstall={() => {}}
      />,
    );

    const pathChip = screen.getByRole('button', { name: '点击复制安装路径' });
    fireEvent.click(pathChip);
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith('C:\\Program Files\\Neovim\\bin\\nvim.exe');
    });
    // 复制结果要看得见，指针移开也不随其余内容一起隐藏
    const copied = await screen.findByRole('button', { name: '已复制' });
    expect(copied.closest('.manage-row-extra')?.classList.contains('is-visible')).toBe(true);
    // 路径本身不动，只有图标变成对勾
    expect(copied.textContent).toBe('C:\\Program Files\\Neovim\\bin\\nvim.exe');

    fireEvent.click(screen.getByRole('button', { name: '更多操作' }));
    fireEvent.click(screen.getByText('查看应用详情'));
    expect(onOpenDetail).toHaveBeenCalledWith('neovim/neovim');
  });

  it('keeps the actual Debian version and only enables an authoritative rebuilt release', async () => {
    const app = {
      ...INSTALLED_LIST[0], app_id: 'acme/review-ide', app_name: 'Review IDE', version: '1.5.0',
      install_method: 'deb', install_path: '/usr/bin/review-ide', asset_name: 'review-ide_2.0.0_all.deb',
    };
    const onApplyUpdate = vi.fn(async () => {});
    const installed = (updates: UpdateItem[]) => (
      <InstalledView installedApps={[app]} updates={updates} onApplyUpdate={onApplyUpdate}
        onLaunch={() => {}} onPreviewUninstall={() => {}} />
    );
    const { container, rerender } = render(installed([]));
    const version = () => container.querySelector('.manage-version:not(.is-target)')?.textContent;
    expect(version()).toBe('1.5.0');
    expect(screen.queryByRole('button', { name: '更新' })).toBeNull();
    expect(screen.getByRole('button', { name: '启动' })).toBeTruthy();

    // The same typed fields are asserted at the real Core event and cache boundaries.
    rerender(installed([{
      ...debRebuildReceipt, app_name: app.app_name, changelog: 'Same tag, verified new archive',
    }]));
    expect(version()).toBe('1.5.0');
    expect(screen.getByText('2.0.0')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '更新' }));
    await waitFor(() => expect(onApplyUpdate).toHaveBeenCalledExactlyOnceWith(app.app_id));

    rerender(installed([]));
    expect(screen.queryByRole('button', { name: '更新' })).toBeNull();
    expect(version()).toBe('1.5.0');
  });

  it('shows version diff, Update action and banner for rows with an available update', async () => {
    const onApplyUpdate = vi.fn(async () => {});
    const onBatchUpdateAll = vi.fn(async () => {});
    const { container } = render(
      <InstalledView
        installedApps={INSTALLED_LIST}
        updates={UPDATES}
        onApplyUpdate={onApplyUpdate}
        onBatchUpdateAll={onBatchUpdateAll}
        onCheckUpdates={async () => {}}
        onLaunch={() => {}}
        onPreviewUninstall={() => {}}
      />,
    );

    // 版本差就地呈现，行内主按钮换为「更新」，其余两行仍是「启动」
    expect(screen.getByText('v0.12.6')).toBeTruthy();
    expect(screen.getByText('v0.13.0')).toBeTruthy();
    expect(screen.getByRole('button', { name: '更新' })).toBeTruthy();
    expect(screen.getAllByRole('button', { name: '启动' }).length).toBe(2);

    // 「全部更新」不占主色，与两个图标钮分开放在最前
    expect(container.querySelectorAll('button.btn-primary').length).toBe(0);
    const headerButtons = container.querySelectorAll('.page-header-actions > button, .page-header-actions > div > button');
    expect(headerButtons.length).toBe(3);
    expect(headerButtons[0].textContent).toBe('全部更新');
    expect(headerButtons[0].className).toContain('btn-ghost');
    expect(headerButtons[1].className).toContain('btn-ghost');
    expect(headerButtons[1].className).toContain('btn-icon-only');
    expect(headerButtons[1].getAttribute('aria-label')).toBe('检查更新');
    expect(headerButtons[1].textContent).toBe('');
    expect(headerButtons[2].getAttribute('aria-label')).toBe('更多工具');
    expect(screen.queryByText('有新版本可用')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: '更新' }));
    await waitFor(() => expect(onApplyUpdate).toHaveBeenCalledWith('neovim/neovim'));

    fireEvent.click(screen.getByRole('button', { name: '全部更新' }));
    fireEvent.click(screen.getByRole('button', { name: '开始更新' }));
    await waitFor(() => expect(onBatchUpdateAll).toHaveBeenCalledExactlyOnceWith(UPDATES));

    // 「更新」筛选签仅留可更新行
    fireEvent.click(screen.getByRole('tab', { name: '更新 1' }));
    expect(screen.queryByText('scrcpy')).toBeNull();
    expect(screen.getByText('Neovim')).toBeTruthy();
  });

  it('lists the apps and waits for confirmation before updating all', async () => {
    const onBatchUpdateAll = vi.fn(async () => {});
    const view = (isChecking = false) => (
      <InstalledView
        installedApps={INSTALLED_LIST}
        updates={UPDATES}
        isChecking={isChecking}
        onApplyUpdate={async () => {}}
        onBatchUpdateAll={onBatchUpdateAll}
        onLaunch={() => {}}
        onPreviewUninstall={() => {}}
      />
    );
    const { rerender } = render(view());
    const trigger = screen.getByRole('button', { name: '全部更新' });
    const panel = () => screen.queryByRole('dialog');

    // 面板列出应用与新版本，焦点落在「取消」
    fireEvent.click(trigger);
    expect(panel()!.textContent).toContain('更新以下应用 1');
    expect(panel()!.textContent).toContain('Neovim');
    expect(panel()!.textContent).toContain('v0.13.0');
    expect(panel()!.querySelectorAll('li .app-icon-frame')).toHaveLength(1);
    const cancel = screen.getByRole('button', { name: '取消' });
    expect(document.activeElement).toBe(cancel);

    fireEvent.click(cancel);
    expect(panel()).toBeNull();
    expect(document.activeElement).toBe(trigger);

    fireEvent.click(trigger);
    fireEvent.keyDown(screen.getByRole('button', { name: '取消' }), { key: 'Escape' });
    expect(panel()).toBeNull();
    expect(document.activeElement).toBe(trigger);

    // 连点两下只是打开再关上
    fireEvent.click(trigger);
    fireEvent.click(trigger);
    expect(panel()).toBeNull();

    // 检查更新会改动清单，面板随之收起，结束后也不会自己弹回来
    fireEvent.click(trigger);
    rerender(view(true));
    expect(panel()).toBeNull();
    rerender(view());
    expect(panel()).toBeNull();
    expect(onBatchUpdateAll).not.toHaveBeenCalled();

    fireEvent.click(trigger);
    fireEvent.click(screen.getByRole('button', { name: '开始更新' }));
    await waitFor(() => expect(onBatchUpdateAll).toHaveBeenCalledExactlyOnceWith(UPDATES));
    expect(panel()).toBeNull();
  });

  it('expands the changelog drawer and offers launch and skip in the more menu', async () => {
    const onSkipVersion = vi.fn(async () => {});
    const onLaunch = vi.fn();
    render(
      <InstalledView
        installedApps={[INSTALLED_LIST[0]]}
        updates={[UPDATES[0], { ...UPDATES[0], app_id: 'other/app', changelog: '' }]}
        onApplyUpdate={async () => {}}
        onSkipVersion={onSkipVersion}
        onLaunch={onLaunch}
        onPreviewUninstall={() => {}}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /查看日志/ }));
    // 抽屉按需分块加载：首次展开需等待分块就绪。
    expect(await screen.findByText('Faster startup')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '更多操作' }));
    fireEvent.click(screen.getByText('启动'));
    expect(onLaunch).toHaveBeenCalledWith('neovim/neovim');

    fireEvent.click(screen.getByRole('button', { name: '更多操作' }));
    fireEvent.click(screen.getByText('跳过此版本'));
    await waitFor(() => expect(onSkipVersion).toHaveBeenCalledWith('neovim/neovim', 'v0.13.0'));
  });

  it('shows the up-to-date state on the Updates tab and the streaming progress banner while checking', () => {
    const { container, rerender } = render(
      <InstalledView installedApps={INSTALLED_LIST} updates={[]} onLaunch={() => {}} onPreviewUninstall={() => {}} />,
    );
    fireEvent.click(screen.getByRole('tab', { name: '更新 0' }));
    expect(screen.getByText('已是最新版本')).toBeTruthy();

    rerender(
      <InstalledView
        installedApps={INSTALLED_LIST}
        updates={UPDATES}
        isChecking={true}
        checkProgress={{ checked: 3, total: 6, app_id: 'neovim/neovim', app_name: 'Neovim' }}
        onLaunch={() => {}}
        onPreviewUninstall={() => {}}
      />,
    );
    expect(screen.getByText('50%')).toBeTruthy();
    const fill = container.querySelector('.manage-progress-fill') as HTMLElement;
    expect(fill.style.width).toBe('50%');
  });

  it('launches with an explicit working folder and reviews PATH independently before applying', async () => {
    const options = vi.spyOn(tauriApi, 'toolOptions').mockResolvedValue({ terminal: true, actions: ['path_add'] });
    const launch = vi.spyOn(tauriApi, 'launchTerminal').mockResolvedValue(undefined);
    const preview = vi.spyOn(tauriApi, 'previewAction').mockResolvedValue({
      target: 'D:/bin/jg.exe', detail: 'command priority', token: 'once',
    });
    const apply = vi.spyOn(tauriApi, 'applyAction').mockResolvedValue(undefined);
    function List() {
      const { head, enqueueReview, claim, dismissReview } = useReviewQueue();
      return <ReviewContext.Provider value={enqueueReview}>
        <InstalledView installedApps={[INSTALLED_LIST[0]]} onLaunch={() => {}} />
        {head && <UninstallReviewDialog review={head} dismiss={dismissReview} claim={claim}
          uninstall={vi.fn()} changePurge={vi.fn()} />}
      </ReviewContext.Provider>;
    }
    try {
      render(<List />);
      const open = () => {
        fireEvent.click(screen.getByRole('button', { name: '更多操作' }));
        fireEvent.click(screen.getByText('终端与工具选项'));
      };
      open();
      fireEvent.change(await screen.findByLabelText(/工作目录/), { target: { value: 'D:/仓 库 & git' } });
      fireEvent.click(screen.getByText('在终端启动'));
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      expect(launch).toHaveBeenCalledWith('neovim/neovim', 'D:/仓 库 & git');
      expect(preview).not.toHaveBeenCalled();
      open();
      const add = await screen.findByText('添加命令');
      expect(screen.queryByText('移除命令')).toBeNull();
      expect(screen.queryByText('单文件管理')).toBeNull();
      fireEvent.click(add);
      expect(await screen.findByText('command priority')).toBeTruthy();
      expect(preview).toHaveBeenCalledWith('neovim/neovim', 'path_add');
      expect(screen.getByText('D:/bin/jg.exe')).toBeTruthy();
      expect(apply).not.toHaveBeenCalled();
      fireEvent.click(screen.getByText('添加至用户 PATH'));
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      expect(apply).toHaveBeenCalledWith('once');
    } finally {
      options.mockRestore();
      launch.mockRestore();
      preview.mockRestore();
      apply.mockRestore();
    }
  });

  it('steps through enabled row actions only and ignores arrow keys outside the menu', () => {
    render(<InstalledView installedApps={[INSTALLED_LIST[0]]}
      installingIds={new Set([INSTALLED_LIST[0].app_id])} onLaunch={() => {}} />);
    const trigger = screen.getByRole('button', { name: '更多操作' });
    trigger.focus();
    fireEvent.click(trigger);
    const actions = [...document.querySelectorAll<HTMLButtonElement>('button.flyout-item:enabled')];
    expect(actions.length).toBeGreaterThan(0);
    expect(document.querySelector('button.flyout-item:disabled')).toBeTruthy();
    fireEvent.keyDown(trigger, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(actions[0]);
    fireEvent.keyDown(actions[0], { key: 'ArrowUp' });
    expect(document.activeElement).toBe(actions.at(-1));
    const outside = screen.getByPlaceholderText('筛选应用...');
    outside.focus();
    fireEvent.keyDown(outside, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(outside);
  });

  it('disables conflicting menu actions during an update', () => {
    render(<InstalledView installedApps={[INSTALLED_LIST[0]]}
      installingIds={new Set([INSTALLED_LIST[0].app_id])} onLaunch={() => {}} />);
    fireEvent.click(screen.getByRole('button', { name: '更多操作' }));
    for (const label of ['终端与工具选项', '卸载', '取消管理']) {
      expect(screen.getByText(label).closest('button')?.disabled).toBe(true);
    }
  });

  it('ignores a late tool lookup after closing and exposes only applicable actions on reopen', async () => {
    let resolve!: (value: Awaited<ReturnType<typeof tauriApi.toolOptions>>) => void;
    const lookup = vi.spyOn(tauriApi, 'toolOptions')
      .mockImplementationOnce(() => new Promise(done => { resolve = done; }))
      .mockResolvedValueOnce({ terminal: false, actions: ['revoke_removal'] })
      .mockRejectedValueOnce(new Error('lookup failed'));
    const preview = vi.spyOn(tauriApi, 'previewAction').mockRejectedValue(new Error('file changed'));
    try {
      render(<ReviewContext.Provider value={vi.fn()}>
        <InstalledView installedApps={[INSTALLED_LIST[0]]} onLaunch={() => {}} />
      </ReviewContext.Provider>);
      const open = () => {
        fireEvent.click(screen.getByRole('button', { name: '更多操作' }));
        expect(screen.queryByText('在终端启动')).toBeNull();
        expect(screen.queryByText('允许卸载此文件')).toBeNull();
        fireEvent.click(screen.getByText('终端与工具选项'));
      };
      open();
      expect(screen.getByText('正在检查可用操作…')).toBeTruthy();
      fireEvent.click(screen.getByRole('button', { name: '关闭' }));
      open();
      const revoke = await screen.findByText('撤销卸载授权');
      await act(async () => resolve({ terminal: true, actions: ['allow_removal'] }));
      expect(screen.queryByLabelText(/工作目录/)).toBeNull();
      expect(screen.queryByText('允许卸载此文件')).toBeNull();
      expect(preview).not.toHaveBeenCalled();
      fireEvent.click(revoke);
      expect(await screen.findByText(/file changed/)).toBeTruthy();
      expect(preview).toHaveBeenCalledWith('neovim/neovim', 'revoke_removal');
      fireEvent.click(screen.getByRole('button', { name: '关闭' }));
      open();
      expect(await screen.findByText(/lookup failed/)).toBeTruthy();
      expect(screen.queryByText('撤销卸载授权')).toBeNull();
    } finally {
      lookup.mockRestore();
      preview.mockRestore();
    }
  });

  it('requests a bound uninstall preview on first click and keeps the file name of long paths', async () => {
    const onPreviewUninstall = vi.fn();
    const { container } = render(
      <InstalledView installedApps={[INSTALLED_LIST[0]]} onLaunch={() => {}} onPreviewUninstall={onPreviewUninstall} />,
    );

    // 路径拆成可截断的目录段与完整保留的文件名段
    expect(container.querySelector('.manage-path-head')?.textContent).toBe('C:\\Program Files\\Neovim\\bin\\');
    expect(container.querySelector('.manage-path-tail')?.textContent).toBe('nvim.exe');

    // 行内不展示「卸载」，入口在更多菜单
    expect(screen.queryByRole('button', { name: '卸载' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: '更多操作' }));
    fireEvent.click(screen.getByText('卸载'));

    expect(screen.queryByRole('button', { name: '确认卸载' })).toBeNull();
    expect(onPreviewUninstall).toHaveBeenCalledTimes(1);
    expect(onPreviewUninstall).toHaveBeenCalledWith('neovim/neovim');
    expect(screen.getByRole('button', { name: '启动' })).toBeTruthy();
  });

  it('offers 探测版本 only for unknown-version non-npm apps and runs it immediately', async () => {
    const onProbeVersion = vi.fn(async () => true);
    const unknown: InstalledApp = {
      ...INSTALLED_LIST[2],
      version: '',
      install_method: 'system_import',
    };
    const nodePm: InstalledApp = {
      ...unknown,
      app_id: 'openai/codex',
      app_name: 'Codex',
      version: '',
      install_method: 'npm',
      install_path: 'C:\\npm\\node_modules\\@openai\\codex',
    };
    const { rerender } = render(
      <InstalledView installedApps={[unknown]} onLaunch={() => {}} onProbeVersion={onProbeVersion} />,
    );

    fireEvent.click(screen.getByRole('button', { name: '更多操作' }));
    fireEvent.click(screen.getByText('探测版本'));
    expect(screen.queryByRole('button', { name: '确认探测' })).toBeNull();
    expect(onProbeVersion).toHaveBeenCalledWith('alex/alpha');
    await waitFor(() => expect(screen.getByRole('button', { name: '启动' })).toBeTruthy());

    // 版本自动识别或由包管理器托管的应用不提供探测入口
    rerender(
      <InstalledView
        installedApps={[{ ...unknown, version: '1.0.0', version_source: 'auto' }, nodePm]}
        onLaunch={() => {}}
        onProbeVersion={onProbeVersion}
      />,
    );
    for (const menu of screen.getAllByRole('button', { name: '更多操作' })) {
      fireEvent.click(menu);
      expect(screen.queryByText('探测版本')).toBeNull();
      expect(screen.queryByText('重新探测版本')).toBeNull();
      fireEvent.click(menu);
    }
  });

  it('supports inline version editing for unknown/probed/manual apps and blocks auto/nodePm apps', async () => {
    const onSetVersion = vi.fn(async () => true);
    const onProbeVersion = vi.fn(async () => true);
    const onOpenDetail = vi.fn();
    const probed: InstalledApp = {
      ...INSTALLED_LIST[2],
      app_id: 'xfangfang/macast',
      app_name: 'Macast',
      version: '192.168.1.20',
      version_source: 'probed',
      installed_at: 1795000000,
      install_method: 'system_import',
    };
    const autoDetected: InstalledApp = {
      ...INSTALLED_LIST[0],
      installed_at: 1794000000,
      version_source: 'auto',
    };
    const nodePm: InstalledApp = {
      ...INSTALLED_LIST[2],
      app_id: 'openai/codex',
      app_name: 'Codex',
      version: '',
      installed_at: 1793000000,
      install_method: 'npm',
    };

    render(
      <InstalledView
        installedApps={[probed, autoDetected, nodePm]}
        onLaunch={() => {}}
        onOpenDetail={onOpenDetail}
        onSetVersion={onSetVersion}
        onProbeVersion={onProbeVersion}
      />,
    );

    // 点击可编辑版本胶囊原地展开输入框，不误触整行详情弹窗
    const editableChip = screen.getByRole('button', { name: '点击修改版本' });
    fireEvent.click(editableChip);
    expect(onOpenDetail).not.toHaveBeenCalled();

    const input = screen.getByLabelText('版本号') as HTMLInputElement;
    expect(input.value).toBe('192.168.1.20');

    // IME 组合输入期间按 Enter 不触发提交
    fireEvent.change(input, { target: { value: '0.7.0' } });
    fireEvent.keyDown(input, { key: 'Enter', isComposing: true });
    fireEvent.keyDown(input, { key: 'Enter', keyCode: 229 });
    expect(onSetVersion).not.toHaveBeenCalled();

    // Esc 取消并恢复胶囊
    fireEvent.keyDown(input, { key: 'Escape' });
    expect(onSetVersion).not.toHaveBeenCalled();
    expect(screen.queryByLabelText('版本号')).toBeNull();

    // 从更多菜单打开编辑并提交新版本
    const menus = screen.getAllByRole('button', { name: '更多操作' });
    fireEvent.click(menus[0]);
    expect(screen.getByText('重新探测版本')).toBeTruthy();
    fireEvent.click(screen.getByText('修改版本'));
    const input2 = screen.getByLabelText('版本号') as HTMLInputElement;
    fireEvent.change(input2, { target: { value: '0.7.0' } });
    fireEvent.keyDown(input2, { key: 'Enter' });
    await waitFor(() => expect(onSetVersion).toHaveBeenCalledWith('xfangfang/macast', '0.7.0'));
    await waitFor(() => expect(screen.queryByLabelText('版本号')).toBeNull());

    // 自动识别版本与 NodePm 应用不提供「设置版本 / 修改版本」
    fireEvent.click(menus[1]);
    expect(screen.queryByText('修改版本')).toBeNull();
    expect(screen.queryByText('设置版本')).toBeNull();
    fireEvent.click(menus[2]);
    expect(screen.queryByText('修改版本')).toBeNull();
    expect(screen.queryByText('设置版本')).toBeNull();
  });

  it('lands on the Updates tab when a focus request arrives and reports it consumed', () => {
    const onFocusConsumed = vi.fn();
    render(
      <InstalledView
        focusUpdates
        onFocusConsumed={onFocusConsumed}
        installedApps={INSTALLED_LIST}
        updates={UPDATES}
        onLaunch={() => {}}
        onPreviewUninstall={() => {}}
      />,
    );
    expect(screen.getByRole('tab', { name: '更新 1' }).getAttribute('aria-selected')).toBe('true');
    expect(screen.queryByText('scrcpy')).toBeNull();
    expect(onFocusConsumed).toHaveBeenCalledTimes(1);
  });
});

describe('InstalledView counts follow the in-page search and platform filter', () => {
  const LIST: InstalledApp[] = [
    ...INSTALLED_LIST,
    { ...INSTALLED_LIST[0], app_id: 'neo/neo-frozen', app_name: 'NeoFrozen', install_path: '' },
    { ...INSTALLED_LIST[0], app_id: 'neo/neo-hidden', app_name: 'NeoHidden', install_path: '' },
  ];
  const LIST_RULES: UpdateRule[] = [
    ...RULES,
    { app_id: 'neo/neo-frozen', is_frozen: true, is_hidden: false, updated_at: 1 },
    { app_id: 'neo/neo-hidden', is_frozen: false, is_hidden: true, updated_at: 1 },
  ];
  const LIST_UPDATES: UpdateItem[] = [
    UPDATES[0],
    { ...UPDATES[0], app_id: 'genymobile/scrcpy', app_name: 'scrcpy' },
    { ...UPDATES[0], app_id: 'neo/neo-frozen', app_name: 'NeoFrozen' },
  ];

  it('every tab badge equals the rows shown when that tab is picked, with and without a search term', () => {
    const { container } = render(
      <InstalledView
        installedApps={LIST}
        updateRules={LIST_RULES}
        updates={LIST_UPDATES}
        onLaunch={() => {}}
        onPreviewUninstall={() => {}}
      />,
    );
    const rowCount = () => container.querySelectorAll('.manage-row').length;
    const check = (expected: Record<string, number>) => {
      for (const [label, count] of Object.entries(expected)) {
        const tab = screen.getByRole('tab', { name: `${label} ${count}` });
        fireEvent.click(tab);
        expect(rowCount()).toBe(count);
      }
    };

    check({ 全部: 3, 更新: 1, 锁定: 2, 已隐藏: 2 });
    fireEvent.click(screen.getByRole('tab', { name: '下载 0' }));
    expect(rowCount()).toBe(0);

    fireEvent.change(screen.getByPlaceholderText('筛选应用...'), { target: { value: 'neo' } });
    check({ 全部: 2, 更新: 1, 锁定: 1, 已隐藏: 1 });
  });

  it('shows a platform-filter empty state with a reset action when every installed app is filtered out', () => {
    const onReset = vi.fn();
    render(
      <InstalledView
        installedApps={[]}
        totalInstalledCount={5}
        onResetPlatformFilter={onReset}
        onScanSystemApps={() => {}}
        onLaunch={() => {}}
        onPreviewUninstall={() => {}}
      />,
    );
    expect(screen.queryByText('暂未安装任何应用')).toBeNull();
    expect(screen.getByPlaceholderText('筛选应用...')).toBeTruthy();
    expect(screen.getByRole('tab', { name: '全部 0' })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '重置筛选' }));
    expect(onReset).toHaveBeenCalledTimes(1);
  });

  it('reports the platform spread of non-hidden installed apps to the sidebar', () => {
    const onCounts = vi.fn();
    const { unmount } = render(
      <InstalledView
        installedApps={INSTALLED_LIST}
        installedPlatformRows={[
          { id: 'neovim/neovim', platforms: ['windows', 'linux'] },
          { id: 'genymobile/scrcpy', platforms: ['windows'] },
          { id: 'alex/alpha', platforms: ['macos'] },
        ]}
        updateRules={RULES}
        onDisplayPlatformCounts={onCounts}
        onLaunch={() => {}}
        onPreviewUninstall={() => {}}
      />,
    );
    expect(onCounts).toHaveBeenLastCalledWith({ windows: 2, macos: 0, linux: 1, ios: 0, android: 0, other: 0 });
    unmount();
    expect(onCounts).toHaveBeenLastCalledWith(null);
  });
});

describe('installed platform filter covers apps outside the catalog', () => {
  const installed = (app_id: string, install_method: string): InstalledApp => ({
    ...INSTALLED_LIST[0],
    app_id,
    app_name: app_id,
    install_method,
  });
  const cataloged = { ...makeApp({ id: 'acme/linux-tool', name: 'LinuxTool', platforms: ['linux'] }) };
  const hiddenCard = { ...makeApp({ id: 'acme/hidden-mac', name: 'HiddenMac', platforms: ['macos'] }) };
  const apps = [
    installed('acme/linux-tool', 'portable_tarball'),
    installed('ACME/Hidden-Mac', 'portable_zip'),
    installed('ghost/uncataloged', 'msi'),
  ];
  const rows = resolveInstalledPlatformRows(
    apps,
    new Map([['acme/linux-tool', cataloged]]),
    new Map([['acme/hidden-mac', hiddenCard]]),
    'windows',
  );

  it('empty selection excludes installed entries even when their platform rows are missing', () => {
    expect(selectPlatformFilteredInstalled(apps, [], new Set(), new Set())).toEqual([]);
  });

  it('resolves platforms from catalog, then hydrated card, then install method', () => {
    expect(rows).toEqual([
      { id: 'acme/linux-tool', platforms: ['linux'] },
      { id: 'ACME/Hidden-Mac', platforms: ['macos'] },
      { id: 'ghost/uncataloged', platforms: ['windows'] },
    ]);
  });

  it.each<[string[], string[]]>([
    [[], []],
    [['android'], []],
    [['windows'], ['ghost/uncataloged']],
    [['macos', 'linux'], ['acme/linux-tool', 'ACME/Hidden-Mac']],
  ])('selected %j keeps %j', (selected, expected) => {
    const out = selectPlatformFilteredInstalled(apps, rows, new Set(selected), new Set());
    expect(out.map((a) => a.app_id)).toEqual(expected);
    const updates = apps.map((a) => ({ ...UPDATES[0], app_id: a.app_id }));
    const outUpdates = selectPlatformFilteredUpdates(updates, rows, new Set(selected), new Set());
    expect(outUpdates.map((u) => u.app_id)).toEqual(expected);
  });
});

describe('manageModel installed counting rules', () => {
  it('selectUpdatableInstalled skips frozen and hidden apps', () => {
    const updates: UpdateItem[] = INSTALLED_LIST.map((a) => ({
      app_id: a.app_id,
      app_name: a.app_name,
      current_version: '1',
      latest_version: '2',
      changelog: '',
    }));
    const out = selectUpdatableInstalled(INSTALLED_LIST, buildRulesMap(RULES), buildUpdatesMap(updates));
    expect(out.map((u) => u.app_id)).toEqual(['neovim/neovim']);
  });

  it.each([
    ['msi', ['windows']],
    ['setup_exe', ['windows']],
    ['winget', ['windows']],
    ['dmg', ['macos']],
    ['pkg', ['macos']],
    ['deb', ['linux']],
    ['rpm', ['linux']],
    ['appimage', ['linux']],
    ['portable_zip', ['linux']],
    ['portable_binary', ['linux']],
    [undefined, ['linux']],
  ])('inferInstalledFallbackPlatforms(%s) on a linux host → %j', (method, expected) => {
    expect(inferInstalledFallbackPlatforms(method, 'linux')).toEqual(expected);
  });

  it('inferInstalledFallbackPlatforms defaults unknown methods to windows', () => {
    expect(inferInstalledFallbackPlatforms('scanned')).toEqual(['windows']);
  });
});

describe('InstalledView share collection entry', () => {
  beforeEach(() => {
    vi.spyOn(tauriApi, 'buildCollectionDeepLink').mockImplementation(async (input) => build(input));
  });
  afterEach(() => { vi.restoreAllMocks(); });

  async function copyReadyMarkdown() {
    const copy = screen.getByTestId('collection-copy-markdown') as HTMLButtonElement;
    await waitFor(() => expect(copy.disabled).toBe(false));
    fireEvent.click(copy);
  }

  it('盘点删除已选项后分享候选、预览和导出的清单都使用新列表', async () => {
    await i18n.changeLanguage('zh-CN');
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    const props = { updateRules: RULES, onLaunch: () => {}, onPreviewUninstall: () => {} };
    const { rerender } = render(<InstalledView {...props} installedApps={INSTALLED_LIST} />);
    fireEvent.click(screen.getByRole('button', { name: '更多工具' }));
    fireEvent.click(screen.getByRole('button', { name: '分享清单' }));
    expect(await screen.findByRole('checkbox', { name: 'scrcpy' })).toBeTruthy();
    rerender(<InstalledView {...props} installedApps={[INSTALLED_LIST[0]]} />);
    expect(screen.queryByRole('checkbox', { name: 'scrcpy' })).toBeNull();
    await copyReadyMarkdown();
    expect(tauriApi.buildCollectionDeepLink).toHaveBeenLastCalledWith(
      expect.objectContaining({ appIds: ['neovim/neovim'] }),
    );
    await waitFor(() => expect(writeText).toHaveBeenCalledTimes(1));
    expect(writeText.mock.calls[0][0]).toContain('https://github.com/neovim/neovim');
    expect(writeText.mock.calls[0][0]).not.toContain('scrcpy');
  });

  it('opens CollectionShareModal with non-hidden installed apps when clicking Share List', async () => {
    await i18n.changeLanguage('zh-CN');
    render(
      <InstalledView
        installedApps={INSTALLED_LIST}
        updateRules={RULES}
        onLaunch={() => {}}
        onPreviewUninstall={() => {}}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: '更多工具' }));
    const shareBtn = screen.getByRole('button', { name: '分享清单' });
    fireEvent.click(shareBtn);
    expect(await screen.findByRole('heading', { name: '分享应用合集' })).toBeTruthy();
    expect(screen.getByRole('checkbox', { name: 'Neovim' })).toBeTruthy();
    expect(screen.queryByRole('checkbox', { name: 'AlphaTool' })).toBeNull();
  });

  it('exports valid forge repo URLs in Markdown for uncataloged non-GitHub installed apps', async () => {
    await i18n.changeLanguage('zh-CN');
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    });
    const nonGithubInstalled: InstalledApp[] = [
      { ...INSTALLED_LIST[0], app_id: 'codeberg:acme/cb-tool', app_name: 'CB Tool' },
      { ...INSTALLED_LIST[1], app_id: 'gitea:git.example.com/org/self-app', app_name: 'Self App' },
    ];
    render(
      <InstalledView
        installedApps={nonGithubInstalled}
        onLaunch={() => {}}
        onPreviewUninstall={() => {}}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: '更多工具' }));
    fireEvent.click(screen.getByRole('button', { name: '分享清单' }));
    expect(await screen.findByRole('heading', { name: '分享应用合集' })).toBeTruthy();
    await copyReadyMarkdown();

    await waitFor(() => {
      expect(writeText).toHaveBeenCalledTimes(1);
    });
    const md = writeText.mock.calls[0][0] as string;
    expect(md).toContain('https://codeberg.org/acme/cb-tool');
    expect(md).toContain('https://git.example.com/org/self-app');
    expect(md).not.toContain('https://github.com/codeberg:');
    expect(md).not.toContain('https://github.com/gitea:');
  });
});

describe('InstalledView myApps domain prop contract', () => {
  it('reads installed list, updates, rules, actions, load error, and platform total from myApps without flat overrides', async () => {
    await i18n.changeLanguage('zh-CN');
    const handleLaunchApp = vi.fn();
    const checkUpdatesAndRefresh = vi.fn(async () => {});
    const loadInstalledApps = vi.fn(async () => {});

    const myApps = {
      filteredInstalledApps: [INSTALLED_LIST[0]],
      uninstallingAppIds: new Set<string>(),
      filteredUpdates: UPDATES,
      isCheckingUpdates: false,
      updateCheckProgress: null,
      checkUpdatesAndRefresh,
      handleApplyUpdate: vi.fn(async () => {}),
      handleBatchUpdateAll: vi.fn(async () => {}),
      handleSkipVersion: vi.fn(async () => {}),
      handleLaunchApp,
      requestUninstallPreview: vi.fn(async () => {}),
      handleUnmanageApp: vi.fn(async () => {}),
      updateRules: RULES,
      handleToggleRuleFrozen: vi.fn(async () => {}),
      handleToggleRuleHidden: vi.fn(async () => {}),
      installLoadError: null,
      loadInstalledApps,
      installedApps: INSTALLED_LIST,
      installedPlatformRows: [],
    } as unknown as Parameters<typeof InstalledView>[0]['myApps'];

    render(<InstalledView myApps={myApps} apps={[makeApp({ id: 'neovim/neovim', name: 'Neovim' })]} />);

    expect(screen.getByText('Neovim')).toBeTruthy();
    expect(screen.getByText('v0.13.0')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '更多操作' }));
    fireEvent.click(screen.getByText('启动'));
    expect(handleLaunchApp).toHaveBeenCalledWith('neovim/neovim');
    fireEvent.click(screen.getByRole('button', { name: '检查更新' }));
    expect(checkUpdatesAndRefresh).toHaveBeenCalledTimes(1);

    cleanup();
    render(
      <InstalledView
        myApps={{
          ...myApps!,
          filteredInstalledApps: [],
          installedApps: [],
          installLoadError: 'domain err',
        }}
      />,
    );
    expect(screen.getByText(/domain err/)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '重试加载' }));
    expect(loadInstalledApps).toHaveBeenCalledTimes(1);
    cleanup();
    render(<InstalledView myApps={{ ...myApps!, installLoadError: 'stale inventory' }} />);
    expect(screen.getByRole('alert').textContent).toContain('stale inventory');
    fireEvent.click(screen.getByRole('button', { name: '重试加载' }));
    expect(loadInstalledApps).toHaveBeenCalledTimes(2);
  });

  it('切出视图重挂后仍保留 myApps 提升的 isUpdatingAll 与 installingAppIds 禁用态', async () => {
    await i18n.changeLanguage('zh-CN');
    const handleBatchUpdateAll = vi.fn(async () => {});
    const handleApplyUpdate = vi.fn(async () => {});
    const myApps = {
      filteredInstalledApps: [INSTALLED_LIST[0]],
      installingAppIds: new Set<string>(['neovim/neovim']),
      uninstallingAppIds: new Set<string>(),
      filteredUpdates: UPDATES,
      isCheckingUpdates: false,
      isUpdatingAll: true,
      updateCheckProgress: null,
      checkUpdatesAndRefresh: vi.fn(async () => {}),
      handleApplyUpdate,
      handleBatchUpdateAll,
      handleSkipVersion: vi.fn(async () => {}),
      handleLaunchApp: vi.fn(),
      requestUninstallPreview: vi.fn(async () => {}),
      handleUnmanageApp: vi.fn(async () => {}),
      updateRules: [],
      handleToggleRuleFrozen: vi.fn(async () => {}),
      handleToggleRuleHidden: vi.fn(async () => {}),
      installLoadError: null,
      loadInstalledApps: vi.fn(async () => {}),
      installedApps: [INSTALLED_LIST[0]],
      installedPlatformRows: [],
    } as unknown as Parameters<typeof InstalledView>[0]['myApps'];

    const first = render(<InstalledView myApps={myApps} apps={[makeApp({ id: 'neovim/neovim', name: 'Neovim' })]} />);
    first.unmount();

    // 模拟切换侧栏后重新挂载 InstalledView：按钮仍处于更新中禁用态
    render(<InstalledView myApps={myApps} apps={[makeApp({ id: 'neovim/neovim', name: 'Neovim' })]} />);
    const updateAllBtn = screen.getByRole('button', { name: '正在更新中...' }) as HTMLButtonElement;
    const checkBtn = screen.getByRole('button', { name: '检查更新' }) as HTMLButtonElement;
    const rowUpdateBtn = screen.getByRole('button', { name: '更新中...' }) as HTMLButtonElement;
    expect(updateAllBtn.disabled).toBe(true);
    expect(checkBtn.disabled).toBe(true);
    expect(rowUpdateBtn.disabled).toBe(true);
  });
});

describe('InstalledView 下载分页', () => {
  it('即使暂未安装任何应用，有下载任务时也展示筛选栏并在下载分页显示进度与取消操作', () => {
    const onCancelDownload = vi.fn();
    const onRetryDownloadTask = vi.fn();
    const onDismissDownloadTask = vi.fn();
    const onClearFinishedDownloads = vi.fn();
    const onRevealDownloadFile = vi.fn();

    render(
      <InstalledView
        installedApps={[]}
        downloadTasks={[
          {
            appId: 'eugeny/tabby',
            rawAppId: 'Eugeny/Tabby',
            appName: 'Tabby',
            assetName: 'tabby-1.0.238-setup-x64.exe',
            mode: 'install',
            status: 'downloading',
            downloadedBytes: 1024 * 1024,
            totalBytes: 10 * 1024 * 1024,
            speedBytesPerSec: 1024 * 1024,
            startedAt: 1000,
          },
          {
            appId: 'acme/apk',
            rawAppId: 'acme/apk',
            appName: 'AcmeApk',
            assetName: 'acme.apk',
            mode: 'download_only',
            status: 'completed',
            downloadedBytes: 2048,
            totalBytes: 2048,
            speedBytesPerSec: 0,
            filePath: 'C:\\Downloads\\acme.apk',
            startedAt: 900,
            finishedAt: 950,
          },
          {
            appId: 'acme/fail',
            rawAppId: 'acme/fail',
            appName: 'AcmeFail',
            assetName: 'fail.zip',
            mode: 'update',
            status: 'cancelled',
            downloadedBytes: 512,
            totalBytes: 4096,
            speedBytesPerSec: 0,
            startedAt: 800,
            finishedAt: 850,
          },
        ]}
        onCancelDownload={onCancelDownload}
        onRetryDownloadTask={onRetryDownloadTask}
        onDismissDownloadTask={onDismissDownloadTask}
        onClearFinishedDownloads={onClearFinishedDownloads}
        onRevealDownloadFile={onRevealDownloadFile}
      />,
    );

    const downloadsTab = screen.getByRole('tab', { name: '下载 3' });
    fireEvent.click(downloadsTab);
    expect(screen.getByText('Tabby')).toBeTruthy();
    expect(screen.getByText('tabby-1.0.238-setup-x64.exe')).toBeTruthy();
    expect(screen.getByText(/1\.0 MB\/s/)).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '取消下载' }));
    expect(onCancelDownload).toHaveBeenCalledWith('Eugeny/Tabby');

    fireEvent.click(screen.getByRole('button', { name: '打开文件夹' }));
    expect(onRevealDownloadFile).toHaveBeenCalledWith('C:\\Downloads\\acme.apk');

    fireEvent.click(screen.getByRole('button', { name: '重试' }));
    expect(onRetryDownloadTask).toHaveBeenCalledWith(expect.objectContaining({ appId: 'acme/fail' }));

    fireEvent.click(screen.getByRole('button', { name: '清空已结束' }));
    expect(onClearFinishedDownloads).toHaveBeenCalledTimes(1);
  });

  it('未知下载大小时从零开始，收到总量后显示真实进度，失败只显示一条错误', () => {
    const task = {
      appId: 'acme/tool', rawAppId: 'acme/tool', appName: 'Tool', assetName: 'tool.pkg',
      mode: 'install' as const, status: 'downloading' as const, downloadedBytes: 0,
      totalBytes: 0, speedBytesPerSec: 0, startedAt: 1000,
    };
    const view = render(<InstalledView installedApps={[]} downloadTasks={[task]} />);
    fireEvent.click(screen.getByRole('tab', { name: '下载 1' }));
    const bar = () => view.container.querySelector<HTMLElement>('.install-progress-bar');
    expect(bar()?.style.width).toBe('0%');
    view.rerender(<InstalledView installedApps={[]} downloadTasks={[{ ...task, downloadedBytes: 10, totalBytes: 40 }]} />);
    expect(bar()?.style.width).toBe('25%');
    view.rerender(<InstalledView installedApps={[]}
      onCancelDownload={vi.fn()} onRetryDownloadTask={vi.fn()} onDismissDownloadTask={vi.fn()}
      downloadTasks={[{ ...task, isTampered: true, message: 'SHA-256 mismatch' }]} />);
    expect(screen.getAllByText('SHA-256 mismatch')).toHaveLength(1);
    expect(bar()).toBeNull();
    expect(view.container.querySelector('.manage-row-actions button')).toBeNull();
    view.rerender(<InstalledView installedApps={[]} downloadTasks={[{ ...task, status: 'error', message: '安装失败详情' }]} />);
    expect(screen.getAllByText('安装失败详情')).toHaveLength(1);
    expect(bar()).toBeNull();
  });

  it('进入 installing 阶段不显示取消下载按钮，且页内搜索同步收窄下载分页角标', () => {
    render(
      <InstalledView
        installedApps={INSTALLED_LIST}
        downloadTasks={[
          {
            appId: 'eugeny/tabby',
            rawAppId: 'Eugeny/Tabby',
            appName: 'Tabby',
            assetName: 'tabby-setup.exe',
            mode: 'install',
            status: 'installing',
            downloadedBytes: 1024,
            totalBytes: 1024,
            speedBytesPerSec: 0,
            startedAt: 1000,
          },
        ]}
        onCancelDownload={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('tab', { name: '下载 1' }));
    expect(screen.queryByRole('button', { name: '取消下载' })).toBeNull();
    expect(screen.getAllByText('正在安装...').length).toBeGreaterThan(0);

    fireEvent.change(screen.getByPlaceholderText('筛选应用...'), { target: { value: 'neovim' } });
    expect(screen.getByRole('tab', { name: '下载 0' })).toBeTruthy();
  });
});

it('restores a hidden row without changing its frozen rule or offering hidden updates', async () => {
  const app = { ...INSTALLED_LIST[0], app_id: 'fixture/hidden', app_name: 'Hidden Fixture' };
  const rule = { app_id: 'Fixture/Hidden', is_hidden: true, is_frozen: true, updated_at: 1 };
  const change = vi.fn().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  const renderView = (updateRules: UpdateRule[]) => (
    <InstalledView
      installedApps={[app]} updateRules={updateRules}
      updates={[{ ...UPDATES[0], app_id: app.app_id }]}
      onApplyUpdate={async () => {}} onLaunch={() => {}} onPreviewUninstall={() => {}}
      onToggleRuleHidden={change}
    />
  );
  const view = render(renderView([rule]));
  expect(screen.queryByText('Hidden Fixture')).toBeNull();
  fireEvent.click(screen.getByRole('tab', { name: '已隐藏 1' }));
  const row = screen.getByText('Hidden Fixture').closest('.manage-row') as HTMLElement;
  expect(row).toBeTruthy();
  expect(within(row).queryByRole('button', { name: /^更新$/ })).toBeNull();
  const restore = async () => {
    fireEvent.click(within(row).getByRole('button', { name: '更多操作' }));
    const action = await screen.findByRole('button', { name: /恢复显示/ });
    await act(async () => fireEvent.click(action));
  };
  await restore();
  expect(change).toHaveBeenNthCalledWith(1, app.app_id, false);
  expect(screen.getByText('Hidden Fixture')).toBeTruthy();
  await restore();
  expect(change).toHaveBeenNthCalledWith(2, app.app_id, false);
  view.rerender(renderView([{ ...rule, is_hidden: false }]));
  expect(screen.queryByText('Hidden Fixture')).toBeNull();
  fireEvent.click(screen.getByRole('tab', { name: '锁定 1' }));
  expect(screen.getByText('Hidden Fixture')).toBeTruthy();
});
