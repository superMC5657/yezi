/** 测试 `SettingsView` 保存自定义应用收录源时的二次确认与持久化交互。 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import i18n from '../i18n';

vi.mock('../services/api', () => {
  const tauriApi = {
    syncCatalog: async () => ({ updated: false, count: 0, message: 'ok' }),
    selectFolder: async () => null,
    listCustomScanDirs: async () => [],
    saveCustomScanDirs: async (dirs: string[]) => dirs.map((path) => ({ path, exists: true })),
    testProxy: async () => ({ success: true, latency_ms: 10, message: 'ok' }),
    installedInventoryJson: async () => JSON.stringify({ installed_count: 1 }),
    getInstalledApps: async () => [
      {
        app_id: 'owner/repo',
        app_name: 'Repo',
        version: '1.0.0',
        installed_at: 1700000000,
        install_path: 'C:\\Apps\\Repo',
        install_method: 'direct_zip',
        asset_name: 'repo.zip',
        asset_sha256: 'abc',
      },
    ],
    getFavorites: async () => ['owner/repo'],
    getWatchedApps: async () => [],
    getSettings: async () => ({ theme: 'dark' }),
    listCustomApps: async () => [],
    exportBackupFile: async (fileName: string) => `C:\\Users\\Demo\\logs\\${fileName}`,
    exportLogBundle: async () => 'C:\\Users\\Demo\\logs\\yezi-logs-123.zip',
  };
  return { tauriApi };
});
vi.mock('../components/ClientUpdateRow', () => ({ ClientUpdateRow: () => null }));
vi.mock('../components/OAuthAccountCard', () => ({ OAuthAccountCard: () => null }));

import { SettingsView } from './SettingsView';
import type { AppSettings } from '../types';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

afterEach(async () => {
  cleanup();
  await i18n.changeLanguage('zh-CN');
});

function baseSettings(overrides?: Partial<AppSettings>): AppSettings {
  return {
    theme: 'dark',
    language: 'zh-CN',
    ui_scale: '100',
    font_size: '14',
    portable_dir: '%LOCALAPPDATA%\\Programs\\yezi-apps',
    download_dir: '~/Downloads',
    active_mirror: 'direct',
    launch_on_startup: false,
    update_frequency: 'startup',
    detail_cache_ttl_minutes: 30,
    catalog_source_url: '',
    watch_notify_frequency: 'daily',
    ...overrides,
  };
}

interface SavedCall {
  key: keyof AppSettings;
  value: unknown;
}

function renderSettings(
  settings: AppSettings,
  onSelectMirror: (id: string) => Promise<void> = async () => undefined,
) {
  const calls: SavedCall[] = [];
  const onUpdateSetting = <K extends keyof AppSettings>(key: K, value: AppSettings[K]): void => {
    calls.push({ key, value });
  };
  render(
    <SettingsView
      onSelectMirror={onSelectMirror}
      theme="dark"
      onSetTheme={() => undefined}
      settings={settings}
      onUpdateSetting={onUpdateSetting}
      installedCount={0}
      updateRulesCount={0}
      onOpenRules={() => undefined}
    />,
  );
  return { calls };
}

function expandCustomSource() {
  const catalogRow = screen.getByText('收录清单').closest('.settings-row') as HTMLElement;
  fireEvent.click(within(catalogRow).getByRole('button', { name: '展开' }));
  return screen.getByPlaceholderText('https://.../catalog.json');
}

describe('SettingsView custom catalog source confirm', () => {
  it('custom URL arms a destructive confirm first and persists only on confirm', () => {
    const { calls } = renderSettings(baseSettings());
    const input = expandCustomSource();
    fireEvent.change(input, { target: { value: 'https://evil.example.com/catalog.json' } });
    fireEvent.click(screen.getByText('保存源'));

    expect(calls).toHaveLength(0);
    expect(screen.getByText('确认切换')).toBeTruthy();
    expect(screen.getByText(/自定义源将替换官方收录清单/)).toBeTruthy();

    fireEvent.click(screen.getByText('确认切换'));
    expect(calls).toHaveLength(1);
    expect(calls[0].key).toBe('catalog_source_url');
    expect(calls[0].value).toBe('https://evil.example.com/catalog.json');
  });

  it('empty input (official default flow) saves immediately with no confirm', () => {
    const { calls } = renderSettings(baseSettings());
    expandCustomSource();
    fireEvent.click(screen.getByText('保存源'));

    expect(calls).toHaveLength(1);
    expect(calls[0].value).toBe('');
    expect(screen.queryByText('确认切换')).toBeNull();
  });

  it('cancelling the confirm discards without persisting', () => {
    const { calls } = renderSettings(baseSettings());
    const input = expandCustomSource();
    fireEvent.change(input, { target: { value: 'https://evil.example.com/catalog.json' } });
    fireEvent.click(screen.getByText('保存源'));
    expect(screen.getByText('确认切换')).toBeTruthy();

    fireEvent.click(screen.getByText('取消'));
    expect(calls).toHaveLength(0);
    expect(screen.queryByText('确认切换')).toBeNull();
  });

  it('re-saving the already-active custom URL applies immediately (no change)', () => {
    const custom = 'https://mirror.example.com/catalog.json';
    const { calls } = renderSettings(baseSettings({ catalog_source_url: custom }));
    expandCustomSource();
    fireEvent.click(screen.getByText('保存源'));

    expect(calls).toHaveLength(1);
    expect(calls[0].value).toBe(custom);
    expect(screen.queryByText('确认切换')).toBeNull();
  });

  it('allows switching interface language between zh-CN and en-US', () => {
    const { calls } = renderSettings(baseSettings({ language: 'zh-CN' }));
    const enBtn = screen.getByText('English');
    fireEvent.click(enBtn);

    expect(calls).toHaveLength(1);
    expect(calls[0].key).toBe('language');
    expect(calls[0].value).toBe('en-US');
  });

  it('renders section group titles and rows in English when en-US is active', async () => {
    await i18n.changeLanguage('en-US');
    renderSettings(baseSettings({ language: 'en-US', active_mirror: 'https://gh-proxy.com' }));

    // 大标题英文断言
    expect(screen.getByText('Appearance')).toBeTruthy();
    expect(screen.getByText('Updates & Rules')).toBeTruthy();
    expect(screen.getByText('Storage & Installation')).toBeTruthy();
    expect(screen.getByText('Network')).toBeTruthy();
    expect(screen.getByText('User Profile')).toBeTruthy();
    expect(screen.getByText('Data & Backup')).toBeTruthy();

    // 外观设置行
    expect(screen.getByText('Theme')).toBeTruthy();

    // 网络与代理设置行
    expect(screen.getByText('Download Mirror')).toBeTruthy();

    // 导出与备份设置行
    expect(screen.getByText('Export & Backup')).toBeTruthy();
    expect(screen.getByText('Export Apps')).toBeTruthy();
    expect(screen.getByText('Export User Data')).toBeTruthy();
    expect(screen.getByText('Import User Data')).toBeTruthy();
    expect(screen.getByText('Export Logs')).toBeTruthy();
    expect(screen.getByText('Open Folder')).toBeTruthy();

    // 更新与通知设置行
    expect(screen.getByText('Auto Check Updates')).toBeTruthy();
    expect(screen.getByText('Version & Ignore Rules')).toBeTruthy();

    // 不展示图标缓存与通用图片缓存项
    expect(screen.queryByText('Icon Cache')).toBeNull();
    expect(screen.queryByText('Asset Cache')).toBeNull();
    expect(screen.queryByText('图标缓存')).toBeNull();
    expect(screen.queryByText('通用图片缓存')).toBeNull();
  });

  it('renders section group titles in Chinese when zh-CN is active and does not display cache items', async () => {
    await i18n.changeLanguage('zh-CN');
    renderSettings(baseSettings({ language: 'zh-CN' }));

    // 大标题中文断言
    expect(screen.getByText('外观')).toBeTruthy();
    expect(screen.getByText('更新与规则')).toBeTruthy();
    expect(screen.getByText('存储与安装')).toBeTruthy();
    expect(screen.getByText('卸载记录与备份')).toBeTruthy();
    expect(screen.getByText('网络')).toBeTruthy();
    expect(screen.getByText('用户画像')).toBeTruthy();
    expect(screen.getByText('数据与备份')).toBeTruthy();

    // 用户画像分组包含 #settings-affinity，数据与备份展示导出与备份行
    expect(document.getElementById('settings-affinity')).toBeTruthy();
    expect(screen.getByTestId('data-export-unified-row')).toBeTruthy();
    expect(screen.getByText('导出与备份')).toBeTruthy();
    expect(screen.getByText('导出应用列表')).toBeTruthy();
    expect(screen.getByText('导出用户数据')).toBeTruthy();
    expect(screen.getByText('导入用户数据')).toBeTruthy();
    expect(screen.getByText('导出日志')).toBeTruthy();
    expect(screen.getByText('打开目录')).toBeTruthy();

    // 不展示图标缓存与通用图片缓存项，且设置项不渲染静态说明文字
    expect(screen.queryByText('图标缓存')).toBeNull();
    expect(screen.queryByText('通用图片缓存')).toBeNull();
    expect(document.querySelector('.settings-row-desc')).toBeNull();
  });

  it('同步成功后同时通知 catalog-synced 与 custom-apps-changed（转正立即刷新）', async () => {
    const fired: string[] = [];
    const onCatalog = (): void => {
      fired.push('catalog-synced');
    };
    const onCustom = (): void => {
      fired.push('custom-apps-changed');
    };
    window.addEventListener('yezi:catalog-synced', onCatalog);
    window.addEventListener('yezi:custom-apps-changed', onCustom);
    try {
      renderSettings(baseSettings());
      fireEvent.click(screen.getByText('立即同步'));
      await waitFor(() => {
        expect(fired).toContain('catalog-synced');
        expect(fired).toContain('custom-apps-changed');
      });
    } finally {
      window.removeEventListener('yezi:catalog-synced', onCatalog);
      window.removeEventListener('yezi:custom-apps-changed', onCustom);
    }
  });
});

describe('SettingsView proxy save', () => {
  it('测速与保存使用相同的 HTTPS 镜像地址，但测速本身不保存', async () => {
    const { tauriApi } = await import('../services/api');
    const test = vi.spyOn(tauriApi, 'testProxy');
    const save = vi.fn().mockResolvedValue(undefined);
    try {
      const { calls } = renderSettings(baseSettings(), save);
      const input = screen.getByPlaceholderText(/留空.*系统代理/);
      fireEvent.change(input, { target: { value: '  mirror.example.org  ' } });
      fireEvent.click(screen.getByRole('button', { name: '测速' }));
      await screen.findByText('10 ms (连接正常)');
      expect(test).toHaveBeenCalledWith('https://mirror.example.org');
      expect(save).not.toHaveBeenCalled();
      expect(calls).toEqual([]);
      fireEvent.click(screen.getByText('保存'));
      await screen.findByTestId('proxy-saved');
      expect(save).toHaveBeenCalledWith('https://mirror.example.org');
    } finally {
      test.mockRestore();
    }
  });

  it('镜像切换失败：不持久化 active_mirror，错误留在行内', async () => {
    const onSelectMirror = vi.fn(async () => {
      throw new Error('switchMirror rejected');
    });
    const { calls } = renderSettings(baseSettings(), onSelectMirror);
    fireEvent.change(
      screen.getByPlaceholderText(/留空.*系统代理/),
      { target: { value: 'https://bad.example.com' } },
    );
    fireEvent.click(screen.getByText('保存'));

    await waitFor(() => {
      expect(screen.getByTestId('proxy-error').textContent).toMatch(/代理保存失败/);
    });
    expect(onSelectMirror).toHaveBeenCalledWith('https://bad.example.com');
    expect(calls).toEqual([]);
  });

  it('镜像保存成功或失败都在行内提示，清空保存恢复系统代理策略', async () => {
    const toasts: unknown[] = [];
    const onToast = (e: Event): void => {
      toasts.push((e as CustomEvent).detail);
    };
    window.addEventListener('yezi:toast', onToast);
    try {
      const onSelectMirror = vi
        .fn()
        .mockResolvedValueOnce(undefined)
        .mockRejectedValueOnce(new Error('bad mirror'))
        .mockResolvedValueOnce(undefined);
      const { calls } = renderSettings(baseSettings(), onSelectMirror);
      const input = screen.getByPlaceholderText(/留空.*系统代理/);
      const saveBtn = screen.getByText('保存').closest('button')!;

      fireEvent.change(input, { target: { value: 'good.example.com' } });
      fireEvent.click(saveBtn);
      await waitFor(() => {
        expect(screen.getByTestId('proxy-saved').textContent).toContain('已保存');
        expect(onSelectMirror).toHaveBeenCalledWith('https://good.example.com');
        expect(calls).toEqual([]);
      });
      expect(saveBtn.querySelector('svg')).toBeNull();
      expect(screen.queryByTestId('proxy-error')).toBeNull();

      fireEvent.change(input, { target: { value: 'https://bad.example.com' } });
      fireEvent.click(saveBtn);
      await waitFor(() => {
        expect(screen.getByTestId('proxy-error').textContent).toContain('代理保存失败');
      });

      fireEvent.change(input, { target: { value: '' } });
      fireEvent.click(saveBtn);
      await waitFor(() => {
        expect(screen.queryByTestId('proxy-error')).toBeNull();
      });
      expect(await screen.findByTestId('proxy-saved')).toBeTruthy();
      expect(onSelectMirror).toHaveBeenLastCalledWith('direct');
      expect(calls).toEqual([]);
      expect(toasts).toEqual([]);
    } finally {
      window.removeEventListener('yezi:toast', onToast);
    }
  });
});

describe('SettingsView setting changes', () => {
  it('切换主题 / 语言等设置项不出现任何「已应用」徽标或 Toast', async () => {
    const toasts: unknown[] = [];
    const onToast = (e: Event): void => {
      toasts.push((e as CustomEvent).detail);
    };
    window.addEventListener('yezi:toast', onToast);
    try {
      renderSettings(baseSettings());
      const container = document.body;
      fireEvent.click(screen.getByText('明亮'));
      fireEvent.click(screen.getByText('125%'));
      const badges = Array.from(container.querySelectorAll('.setting-applied-badge')).map((el) => el.textContent);
      expect(badges.some((text) => /明亮|125%/.test(text ?? ''))).toBe(false);
      expect(toasts).toEqual([]);
    } finally {
      window.removeEventListener('yezi:toast', onToast);
    }
  });
});

describe('SettingsView unified export feedback', () => {
  it('导出用户数据后展示包含目标路径的行内反馈，且不弹出 Toast', async () => {
    const toasts: unknown[] = [];
    const onToast = (e: Event): void => {
      toasts.push((e as CustomEvent).detail);
    };
    window.addEventListener('yezi:toast', onToast);
    try {
      renderSettings(baseSettings());
      fireEvent.click(screen.getByText('导出用户数据'));
      await waitFor(() => {
        expect(screen.getByText(/C:\\Users\\Demo\\logs\\yezi-backup-\d{8}-\d{6}\.json/)).toBeTruthy();
      });
      expect(toasts).toEqual([]);
    } finally {
      window.removeEventListener('yezi:toast', onToast);
    }
  });

  it('导出日志后展示行内反馈，且不弹出 Toast', async () => {
    const toasts: unknown[] = [];
    const onToast = (e: Event): void => {
      toasts.push((e as CustomEvent).detail);
    };
    window.addEventListener('yezi:toast', onToast);
    try {
      renderSettings(baseSettings());
      fireEvent.click(screen.getByText('导出日志'));
      await waitFor(() => {
        expect(screen.getByText(/C:\\Users\\Demo\\logs\\yezi-logs-123\.zip/)).toBeTruthy();
      });
      expect(toasts).toEqual([]);
    } finally {
      window.removeEventListener('yezi:toast', onToast);
    }
  });

  it('导出应用列表展示导出路径行内反馈，且不弹出 Toast', async () => {
    const toasts: unknown[] = [];
    const onToast = (e: Event): void => {
      toasts.push((e as CustomEvent).detail);
    };
    window.addEventListener('yezi:toast', onToast);
    try {
      render(
        <SettingsView
          onSelectMirror={async () => undefined}
          theme="dark"
          onSetTheme={() => undefined}
          settings={baseSettings()}
          onUpdateSetting={() => undefined}
          installedCount={1}
          updateRulesCount={0}
          onOpenRules={() => undefined}
        />,
      );
      fireEvent.click(screen.getByText('导出应用列表'));
      await waitFor(() => {
        expect(
          screen.getByText(/应用列表已导出: C:\\Users\\Demo\\logs\\yezi-installed-backup-\d{8}-\d{6}\.json/),
        ).toBeTruthy();
      });
      expect(toasts).toEqual([]);
    } finally {
      window.removeEventListener('yezi:toast', onToast);
    }
  });

  it('在存储与安装区渲染自定义扫描路径管理，默认折叠并支持展开、添加与移除', async () => {
    const { tauriApi } = await import('../services/api');
    const listSpy = vi
      .spyOn(tauriApi, 'listCustomScanDirs')
      .mockResolvedValue([{ path: 'D:\\MissingTools', exists: false }]);
    const selectSpy = vi.spyOn(tauriApi, 'selectFolder').mockResolvedValue('D:\\PortableApps');
    const saveSpy = vi.spyOn(tauriApi, 'saveCustomScanDirs').mockResolvedValue([
      { path: 'D:\\MissingTools', exists: false },
      { path: 'D:\\PortableApps', exists: true },
    ]);

    try {
      renderSettings(baseSettings());
      const toggleBtn = await screen.findByRole('button', { name: /展开\s*1$/ });
      expect(toggleBtn.getAttribute('aria-expanded')).toBe('false');
      expect(screen.queryByText('D:\\MissingTools')).toBeNull();

      fireEvent.click(toggleBtn);
      await waitFor(() => expect(screen.getByText('D:\\MissingTools')).toBeTruthy());
      expect(screen.getByRole('button', { name: /收起\s*1$/ }).getAttribute('aria-expanded')).toBe('true');
      expect(screen.getByText('路径不存在')).toBeTruthy();

      fireEvent.click(screen.getByText('添加目录'));
      await waitFor(() =>
        expect(saveSpy).toHaveBeenCalledWith(['D:\\MissingTools', 'D:\\PortableApps']),
      );
      await waitFor(() => expect(screen.getByText('D:\\PortableApps')).toBeTruthy());

      saveSpy.mockResolvedValueOnce([{ path: 'D:\\PortableApps', exists: true }]);
      fireEvent.click(screen.getByLabelText('移除目录 D:\\MissingTools'));
      await waitFor(() => expect(saveSpy).toHaveBeenCalledWith(['D:\\PortableApps']));

      fireEvent.click(screen.getByRole('button', { name: /收起\s*1$/ }));
      expect(screen.queryByText('D:\\PortableApps')).toBeNull();
    } finally {
      listSpy.mockRestore();
      selectSpy.mockRestore();
      saveSpy.mockRestore();
    }
  });

  it('在折叠状态下点击添加目录并选中路径后自动展开展示新增路径', async () => {
    const { tauriApi } = await import('../services/api');
    const listSpy = vi.spyOn(tauriApi, 'listCustomScanDirs').mockResolvedValue([]);
    const selectSpy = vi.spyOn(tauriApi, 'selectFolder').mockResolvedValue('D:\\PortableApps');
    const saveSpy = vi
      .spyOn(tauriApi, 'saveCustomScanDirs')
      .mockResolvedValue([{ path: 'D:\\PortableApps', exists: true }]);

    try {
      renderSettings(baseSettings());
      await waitFor(() => expect(listSpy).toHaveBeenCalled());
      expect(screen.queryByText('D:\\PortableApps')).toBeNull();

      fireEvent.click(screen.getByText('添加目录'));
      await waitFor(() => expect(saveSpy).toHaveBeenCalledWith(['D:\\PortableApps']));
      await waitFor(() => expect(screen.getByText('D:\\PortableApps')).toBeTruthy());
      expect(screen.getByRole('button', { name: /收起\s*1$/ }).getAttribute('aria-expanded')).toBe('true');
    } finally {
      listSpy.mockRestore();
      selectSpy.mockRestore();
      saveSpy.mockRestore();
    }
  });

  it('测速成功但延迟 >= 400ms 时显示 warning 态与“延迟较高”文案，< 400ms 时显示 success 态与“连接正常”文案', async () => {
    const { tauriApi } = await import('../services/api');
    const listSpy = vi.spyOn(tauriApi, 'listCustomScanDirs').mockResolvedValue([]);
    const testProxySpy = vi
      .spyOn(tauriApi, 'testProxy')
      .mockResolvedValueOnce({
        success: true,
        latency_ms: 500,
        message: 'ok',
      })
      .mockResolvedValueOnce({
        success: true,
        latency_ms: 120,
        message: 'ok',
      });

    try {
      renderSettings(baseSettings({ active_mirror: 'https://gh-proxy.com' }));
      const testBtn = screen.getByRole('button', { name: '测速' });

      fireEvent.click(testBtn);
      await waitFor(() => expect(screen.getByText('500 ms (延迟较高)')).toBeTruthy());
      expect(document.querySelector('.status-dot-warning')).not.toBeNull();
      expect(document.querySelector('.status-dot-error')).toBeNull();

      fireEvent.click(testBtn);
      await waitFor(() => expect(screen.getByText('120 ms (连接正常)')).toBeTruthy());
      expect(document.querySelector('.status-dot-success')).not.toBeNull();
      expect(document.querySelector('.status-dot-warning')).toBeNull();
      expect(document.querySelector('.status-dot-error')).toBeNull();
    } finally {
      listSpy.mockRestore();
      testProxySpy.mockRestore();
    }
  });
});
