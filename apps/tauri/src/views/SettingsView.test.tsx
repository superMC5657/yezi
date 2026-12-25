/** 测试 `SettingsView` 保存自定义应用收录源时的二次确认与持久化交互。 */
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import i18n from '../i18n';

vi.mock('../services/api', () => {
  const tauriApi = {
    saveSetting: async () => true,
    syncCatalog: async () => ({ updated: false, count: 0, message: 'ok' }),
    selectFolder: async () => null,
    listCustomScanDirs: async () => [],
    saveCustomScanDirs: async (dirs: string[]) => dirs.map((path) => ({ path, exists: true })),
    testProxy: async () => ({ success: true, latency_ms: 10, message: 'ok' }),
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
    exportBackupTo: async (fileName: string) => ({
      path: `C:\\Users\\Demo\\logs\\${fileName}`,
      installed: 1,
      favorites: 1,
      watched: 0,
    }),
    exportLogBundle: async () => 'C:\\Users\\Demo\\logs\\yezi-logs-123.zip',
  };
  return { tauriApi };
});
vi.mock('../components/ClientUpdateRow', () => ({ ClientUpdateRow: () => null }));
vi.mock('../components/OAuthAccountCard', () => ({ OAuthAccountCard: () => null }));

import { tauriApi } from '../services/api';
import { useCatalogSync } from '../app/hooks/useCatalogSync';
import { SettingsView } from './SettingsView';
import type { AppSettings } from '../types';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

afterEach(async () => {
  cleanup();
  vi.restoreAllMocks();
  await i18n.changeLanguage('zh-CN');
});

function baseSettings(overrides?: Partial<AppSettings>): AppSettings {
  return {
    theme: 'dark',
    language: 'zh-CN',
    ui_scale: '100',
    font_size: '14',
    portable_dir: '%LOCALAPPDATA%\\Programs\\yezi-apps',
    shared_dir: '~/.local/bin',
    download_dir: '~/Downloads',
    active_mirror: 'direct',
    launch_on_startup: false,
    update_frequency: 'startup',
    detail_cache_ttl_minutes: 30,
    catalog_source_urls: '[]',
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
  function Harness({ theme }: { theme: AppSettings['theme'] }) {
    const [raw, setRaw] = useState(settings.catalog_source_urls);
    const [mirror, setMirror] = useState(settings.active_mirror);
    const catalogSync = useCatalogSync(true, setRaw);
    return (
      <SettingsView
        catalogSync={catalogSync}
        onSelectMirror={async (id) => {
          await onSelectMirror(id);
          setMirror(id);
        }}
        theme={theme}
        onSetTheme={() => undefined}
        settings={{ ...settings, theme, active_mirror: mirror, catalog_source_urls: raw }}
        onUpdateSetting={onUpdateSetting}
        updateRulesCount={0}
        onOpenRules={() => undefined}
      />
    );
  }
  const { rerender } = render(<Harness theme="dark" />);
  return { calls, changeTheme: () => rerender(<Harness theme="light" />) };
}

function expandCustomSource() {
  fireEvent.click(within(rowOf('收录清单')).getByRole('button', { name: '展开' }));
}

const urlA = 'https://example.org/one.json';
const urlB = 'https://example.org/two.json';
const click = (name: string) => fireEvent.click(screen.getByRole('button', { name }));
/** 从下拉菜单中选择：先按「设置名: 当前值」打开，再点目标选项。 */
const choose = (trigger: string, option: string) => {
  click(trigger);
  fireEvent.click(screen.getByRole('option', { name: option }));
};
const rowOf = (title: string) => screen.getByText(title).closest('.settings-row') as HTMLElement;
const input = (index: number) => screen.getByLabelText('额外源地址 ' + index) as HTMLInputElement;
const change = (index: number, value: string) => fireEvent.change(input(index), { target: { value } });
const remove = (index: number) => fireEvent.click(screen.getByLabelText('移除第 ' + index + ' 个额外源'));

describe('SettingsView additional catalog sources', () => {
  it('empty list never populates a default; add, collapse and unrelated changes keep the draft', async () => {
    const save = vi.spyOn(tauriApi, 'saveSetting');
    const sync = vi.spyOn(tauriApi, 'syncCatalog');
    const { changeTheme } = renderSettings(baseSettings());
    expect(screen.queryByText('添加源')).toBeNull();
    expandCustomSource();
    expect(screen.getByText('暂无额外源')).toBeTruthy();
    expect(screen.queryByPlaceholderText('https://.../catalog.json')).toBeNull();
    click('添加源');
    expect(input(1).value).toBe('');
    change(1, '  ' + urlB + ' ');
    click('添加源');
    change(2, urlA);
    click('收起');
    changeTheme();
    expandCustomSource();
    expect(input(1).value.trim()).toBe(urlB);
    click('保存并同步');
    expect(save).not.toHaveBeenCalled();
    expect(sync).not.toHaveBeenCalled();
    expect(screen.getByText(/请确认所有新增或修改的源都可信/)).toBeTruthy();
    click('确认保存');
    await screen.findByText('额外源已保存。同步完成，共 0 个应用。');
    expect(save).toHaveBeenCalledWith('catalog_source_urls', JSON.stringify([urlB, urlA]));
    expect(sync).toHaveBeenCalledWith(true);
    expect(input(1).value).toBe(urlB);
  });

  it('edit disarms a previous confirmation; cancel restores all saved rows', async () => {
    const save = vi.spyOn(tauriApi, 'saveSetting');
    renderSettings(baseSettings({ catalog_source_urls: JSON.stringify([urlA, urlB]) }));
    expandCustomSource();
    change(1, urlB);
    expect(screen.getByText(/源地址重复/)).toBeTruthy();
    click('保存并同步');
    expect(screen.queryByText('确认保存')).toBeNull();
    change(1, ' ');
    expect(screen.getByText(/请填写或移除空白地址/)).toBeTruthy();
    change(1, urlA + '?v=2');
    click('保存并同步');
    expect(screen.getByText('确认保存')).toBeTruthy();
    remove(2);
    expect(screen.queryByText('确认保存')).toBeNull();
    click('保存并同步');
    click('取消');
    expect(input(1).value).toBe(urlA);
    await act(async () => {});
    expect(input(2).value).toBe(urlB);
    expect(save).not.toHaveBeenCalled();
  });

  it('removal only, including the last entry, needs no warning; failed sync still refreshes the catalog', async () => {
    const save = vi.spyOn(tauriApi, 'saveSetting');
    vi.spyOn(tauriApi, 'syncCatalog').mockRejectedValueOnce(new Error('offline: https://private.example'));
    const events = vi.spyOn(window, 'dispatchEvent');
    renderSettings(baseSettings({ catalog_source_urls: JSON.stringify([urlA]) }));
    expandCustomSource();
    remove(1);
    click('保存并同步');
    expect(save).toHaveBeenCalledWith('catalog_source_urls', '[]');
    await screen.findByText(/额外源已保存。同步失败/);
    expect(screen.queryByText(/private.example/)).toBeNull();
    expect(events.mock.calls.map(([e]) => e.type)).toEqual(expect.arrayContaining([
      'yezi:catalog-synced', 'yezi:custom-apps-changed',
    ]));
    click('添加源');
    click('取消');
    expect(screen.getByText('暂无额外源')).toBeTruthy();
  });

  it('removing an earlier row keeps the remaining source and does not require a trust prompt', async () => {
    const save = vi.spyOn(tauriApi, 'saveSetting');
    renderSettings(baseSettings({ catalog_source_urls: JSON.stringify([urlA, urlB]) }));
    expandCustomSource();
    remove(1);
    click('保存并同步');
    await screen.findByText(/额外源已保存/);
    expect(save).toHaveBeenCalledExactlyOnceWith('catalog_source_urls', JSON.stringify([urlB]));
    expect(input(1).value).toBe(urlB);
    expect(screen.queryByLabelText('额外源地址 2')).toBeNull();
  });

  it('manual sync uses saved sources without consuming a pending draft', async () => {
    const save = vi.spyOn(tauriApi, 'saveSetting');
    renderSettings(baseSettings({ catalog_source_urls: JSON.stringify([urlA]) }));
    expandCustomSource();
    change(1, urlB);
    click('立即同步');
    await screen.findByText('同步完成，共 0 个应用。');
    expect(input(1).value).toBe(urlB);
    expect(save).not.toHaveBeenCalled();
  });

  it('retains edits after rejected persistence and skips sync for both rejection and false', async () => {
    const save = vi.spyOn(tauriApi, 'saveSetting').mockRejectedValueOnce(new Error('db')).mockResolvedValueOnce(false);
    const sync = vi.spyOn(tauriApi, 'syncCatalog');
    renderSettings(baseSettings({ catalog_source_urls: JSON.stringify([urlA]) }));
    expandCustomSource();
    change(1, urlB);
    for (let i = 0; i < 2; ++i) {
      click('保存并同步');
      click('确认保存');
      await screen.findByText(/未保存。/);
      expect(input(1).value).toBe(urlB);
    }
    expect(save).toHaveBeenCalledTimes(2);
    expect(sync).not.toHaveBeenCalled();
    click('取消');
    expect(input(1).value).toBe(urlA);
  });

  it('awaits the write, serializes manual sync and edits, and reports partial success plus archived apps', async () => {
    let complete!: (value: boolean) => void;
    const save = vi.spyOn(tauriApi, 'saveSetting').mockImplementationOnce(() => new Promise((resolve) => { complete = resolve; }));
    let finish!: () => void;
    const sync = vi.spyOn(tauriApi, 'syncCatalog').mockImplementationOnce(() => new Promise((resolve) => {
      finish = () => resolve({ updated: true, count: 12, failed_sources: 1, graduated: ['owner/app'], message: '' });
    }));
    renderSettings(baseSettings({ catalog_source_urls: JSON.stringify([urlA]) }));
    expandCustomSource();
    change(1, urlB);
    click('保存并同步');
    click('确认保存');
    click('立即同步');
    expect(input(1).disabled).toBe(true);
    expect(sync).not.toHaveBeenCalled();
    await act(async () => complete(true));
    expect(save).toHaveBeenCalledExactlyOnceWith('catalog_source_urls', JSON.stringify([urlB]));
    expect(input(1).disabled).toBe(true);
    click('同步中...');
    click('添加源');
    expect(sync).toHaveBeenCalledExactlyOnceWith(true);
    await act(async () => finish());
    expect(screen.getByText(/额外源已保存。部分同步失败：1 个源.*12 个应用.*owner\/app/)).toBeTruthy();
    expect(input(1).disabled).toBe(false);
    expect(input(1).value).toBe(urlB);
  });

  it('all-source failure uses an error and shows primary and extra rows without exposing addresses', async () => {
    vi.spyOn(tauriApi, 'syncCatalog').mockResolvedValueOnce({
      updated: false, count: 7, failed_sources: 2, all_failed: true, message: 'https://private.example/catalog',
      failures: [{ index: 0, reason: 'address' }, { index: 1, reason: 'license' }],
    });
    renderSettings(baseSettings({ catalog_source_urls: JSON.stringify([urlA]) }));
    click('立即同步');
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain(i18n.t('settings.catalog_sync_failed'));
    expect(alert.textContent).toContain(i18n.t('settings.catalog_failure_primary'));
    expect(alert.textContent).toContain(i18n.t('settings.catalog_failure_address'));
    expect(alert.textContent).toContain(i18n.t('settings.catalog_failure_row', { index: 1 }));
    expect(alert.textContent).toContain(i18n.t('settings.catalog_failure_license'));
    expect(alert.textContent).not.toContain('https://');
  });

  it('the explicit corrupt sentinel can reset extras without exposing or changing the primary source', async () => {
    const save = vi.spyOn(tauriApi, 'saveSetting');
    const sync = vi.spyOn(tauriApi, 'syncCatalog');
    renderSettings(baseSettings({ catalog_source_urls: 'null' }));
    expandCustomSource();
    await screen.findByText(i18n.t('settings.catalog_corrupt'));
    expect(screen.queryByText('添加源')).toBeNull();
    click(i18n.t('settings.catalog_recover'));
    await screen.findByText('暂无额外源');
    expect(save).toHaveBeenCalledExactlyOnceWith('catalog_source_urls', '[]');
    expect(sync).toHaveBeenCalledExactlyOnceWith(true);
  });

  it('does not allow a malformed settings payload to be overwritten as an empty list', async () => {
    renderSettings(baseSettings({ catalog_source_urls: 'bad data' }));
    expandCustomSource();
    expect(await screen.findByText(/暂时无法读取额外源/)).toBeTruthy();
    expect(screen.queryByText('保存并同步')).toBeNull();
    expect(screen.queryByText(i18n.t('settings.catalog_recover'))).toBeNull();
  });

  it('allows switching interface language between zh-CN and en-US', () => {
    const { calls } = renderSettings(baseSettings({ language: 'zh-CN' }));
    choose('语言: 简体中文', 'English');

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
    fireEvent.click(within(rowOf('Catalog')).getByRole('button', { name: 'Expand' }));
    expect(screen.getByText('No additional sources')).toBeTruthy();
    click('Add source');
    expect(screen.getByLabelText('Additional source address 1')).toBeTruthy();
    expect(screen.getByText('Save and sync')).toBeTruthy();

    // 数据与备份设置行：按钮只显示动作，完整名称供读屏使用
    for (const [title, buttons] of [
      ['User Data', ['Import User Data', 'Export User Data']],
      ['Diagnostic Logs', ['Open Folder', 'Export Logs']],
    ] as const) {
      expect(within(rowOf(title)).getAllByRole('button').map((b) => b.getAttribute('aria-label'))).toEqual(buttons);
    }

    // 更新与通知设置行
    expect(screen.getByRole('switch', { name: 'Check for Updates on Startup' })).toBeTruthy();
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
    // 记录与备份是存储与安装的末行，排在常用路径配置之后
    expect(
      screen.getByText('自定义扫描路径').compareDocumentPosition(screen.getByText('记录与备份'))
        & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(screen.getByText('网络')).toBeTruthy();
    expect(screen.getByText('用户画像')).toBeTruthy();
    expect(screen.getByText('数据与备份')).toBeTruthy();

    // 用户画像分组包含 #settings-affinity，数据与备份按对象分行
    expect(document.getElementById('settings-affinity')).toBeTruthy();
    for (const [title, buttons] of [
      ['用户数据', ['导入用户数据', '导出用户数据']],
      ['诊断日志', ['打开目录', '导出日志']],
    ] as const) {
      expect(within(rowOf(title)).getAllByRole('button').map((b) => b.getAttribute('aria-label'))).toEqual(buttons);
    }
    // 应用列表并入用户数据，不再单独成行
    expect(screen.queryByText('应用列表')).toBeNull();

    // 不展示图标缓存与通用图片缓存项
    expect(screen.queryByText('图标缓存')).toBeNull();
    expect(screen.queryByText('通用图片缓存')).toBeNull();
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
      click('立即同步');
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

describe('SettingsView search', () => {
  it.each(['zh-CN', 'en-US'] as const)('finds the history title in recovery guidance (%s)', async (language) => {
    await i18n.changeLanguage(language);
    renderSettings(baseSettings({ language }));
    const title = i18n.t('uninstall_review.history');
    const search = screen.getByPlaceholderText(i18n.t('settings.search_placeholder'));
    fireEvent.change(search, { target: { value: `  ${title.toUpperCase()}  ` } });
    expect(screen.getByText(title)).toBeTruthy();
  });

  it('finds Interests by the title and the existing Interest directions query', async () => {
    await i18n.changeLanguage('en-US');
    renderSettings(baseSettings({ language: 'en-US' }));
    const search = screen.getByPlaceholderText(i18n.t('settings.search_placeholder'));
    for (const query of ['Interests', '  Interest directions  ']) {
      fireEvent.change(search, { target: { value: query } });
      const affinity = document.getElementById('settings-affinity');
      expect(affinity, query).not.toBeNull();
      expect(within(affinity as HTMLElement).getByText('Interests')).toBeTruthy();
    }
    fireEvent.change(search, { target: { value: 'unmatched interest term' } });
    expect(document.getElementById('settings-affinity')).toBeNull();
    expect(screen.getByText(i18n.t('settings.search_no_results'))).toBeTruthy();
  });
});

describe('SettingsView proxy save', () => {
  it('测速与保存使用相同的 HTTPS 镜像地址，但测速本身不保存', async () => {
    const { tauriApi } = await import('../services/api');
    const test = vi.spyOn(tauriApi, 'testProxy');
    const save = vi.fn().mockResolvedValue(undefined);
    try {
      const { calls } = renderSettings(baseSettings(), save);
      expect(screen.queryByRole('button', { name: '保存' })).toBeNull();
      const input = screen.getByLabelText('下载加速镜像');
      fireEvent.change(input, { target: { value: '  mirror.example.org  ' } });
      fireEvent.click(screen.getByRole('button', { name: '测速' }));
      await screen.findByText('10 ms (连接正常)');
      expect(test).toHaveBeenCalledWith('https://mirror.example.org');
      expect(save).not.toHaveBeenCalled();
      expect(calls).toEqual([]);
      click('保存');
      await screen.findByTestId('proxy-saved');
      expect(screen.queryByRole('button', { name: '保存' })).toBeNull();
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
      screen.getByLabelText('下载加速镜像'),
      { target: { value: 'https://bad.example.com' } },
    );
    click('保存');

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
      const input = screen.getByLabelText('下载加速镜像');

      fireEvent.change(input, { target: { value: 'good.example.com' } });
      click('保存');
      await waitFor(() => {
        expect(screen.getByTestId('proxy-saved').textContent).toContain('已保存');
        expect(onSelectMirror).toHaveBeenCalledWith('https://good.example.com');
        expect(calls).toEqual([]);
      });
      expect(screen.queryByTestId('proxy-error')).toBeNull();

      fireEvent.change(input, { target: { value: 'https://bad.example.com' } });
      click('保存');
      await waitFor(() => {
        expect(screen.getByTestId('proxy-error').textContent).toContain('代理保存失败');
      });

      fireEvent.change(input, { target: { value: '' } });
      click('保存');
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
  it('切换主题、缩放等设置项不弹出 Toast', async () => {
    const toasts: unknown[] = [];
    const onToast = (e: Event): void => {
      toasts.push((e as CustomEvent).detail);
    };
    window.addEventListener('yezi:toast', onToast);
    try {
      renderSettings(baseSettings());
      choose('主题: 暗黑', '明亮');
      choose('缩放: 100%', '125%');
      expect(toasts).toEqual([]);
    } finally {
      window.removeEventListener('yezi:toast', onToast);
    }
  });
});

describe('SettingsView startup update check', () => {
  it.each([
    ['startup', 'true', 'manual'],
    ['manual', 'false', 'startup'],
  ] as const)('从 %s 切换开关后写入相反的取值', (current, checked, next) => {
    const { calls } = renderSettings(baseSettings({ update_frequency: current }));
    const toggle = screen.getByRole('switch', { name: '启动时检查更新' });
    expect(toggle.getAttribute('aria-checked')).toBe(checked);
    fireEvent.click(toggle);
    expect(calls).toEqual([{ key: 'update_frequency', value: next }]);
  });
});

describe('SettingsView unified export feedback', () => {
  it('共享目录仅在确认完整值时保存，回车后的失焦不会重复写入', async () => {
    const { calls } = renderSettings(baseSettings());
    await act(async () => {});
    const field = screen.getByLabelText('共享目录');
    fireEvent.change(field, { target: { value: 'D:\\mine' } });
    fireEvent.change(field, { target: { value: 'D:\\mine2' } });
    expect(calls).toEqual([]);
    fireEvent.keyDown(field, { key: 'Enter' });
    fireEvent.blur(field);
    expect(calls).toEqual([{ key: 'shared_dir', value: 'D:\\mine2' }]);
    fireEvent.change(field, { target: { value: 'D:\\another' } });
    fireEvent.blur(field);
    expect(calls.at(-1)).toEqual({ key: 'shared_dir', value: 'D:\\another' });
  });

  it('选择共享目录时不提交输入前缀，取消和页面卸载均不写入草稿', async () => {
    const { calls } = renderSettings(baseSettings());
    const field = screen.getByLabelText('共享目录');
    const button = screen.getByLabelText('选择共享目录');
    const select = vi.spyOn(tauriApi, 'selectFolder')
      .mockImplementationOnce(async () => { button.blur(); return null; })
      .mockResolvedValueOnce('D:\\picked');
    const openPicker = async () => {
      field.focus();
      fireEvent.change(field, { target: { value: 'D:\\mine' } });
      button.focus();
      await act(async () => { fireEvent.click(button); });
    };
    await openPicker();
    expect(calls).toEqual([]);
    await openPicker();
    expect(calls).toEqual([{ key: 'shared_dir', value: 'D:\\picked' }]);
    fireEvent.change(field, { target: { value: 'D:\\draft' } });
    cleanup();
    expect(calls).toHaveLength(1);
    select.mockRestore();
  });

  it('同页恢复备份后刷新扫描目录，过期的初始读取不能覆盖新列表', async () => {
    let resolve!: (dirs: { path: string; exists: boolean }[]) => void;
    vi.spyOn(tauriApi, 'listCustomScanDirs')
      .mockReturnValueOnce(new Promise((done) => { resolve = done; }))
      .mockResolvedValue([{ path: 'D:\\B', exists: true }]);
    renderSettings(baseSettings());
    fireEvent.click(within(rowOf('自定义扫描路径')).getByRole('button', { name: '展开' }));
    await act(async () => { window.dispatchEvent(new CustomEvent('yezi:data-imported')); });
    await act(async () => resolve([{ path: 'D:\\A', exists: true }]));
    expect(screen.queryByText('D:\\A')).toBeNull();
    expect(screen.getByText('D:\\B')).toBeTruthy();
  });

  it('导出用户数据后展示包含目标路径的行内反馈，且不弹出 Toast', async () => {
    const toasts: unknown[] = [];
    const onToast = (e: Event): void => {
      toasts.push((e as CustomEvent).detail);
    };
    window.addEventListener('yezi:toast', onToast);
    try {
      renderSettings(baseSettings());
      click('导出用户数据');
      await waitFor(() => {
        expect(screen.getByText(/已装 1 个 · 收藏 1 个 · 关注 0 个）: C:\\Users\\Demo\\logs\\yezi-backup-\d{8}-\d{6}\.json/)).toBeTruthy();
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
      click('导出日志');
      await waitFor(() => {
        expect(screen.getByText(/C:\\Users\\Demo\\logs\\yezi-logs-123\.zip/)).toBeTruthy();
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
      const row = rowOf('自定义扫描路径');
      expect((await within(row).findByText('1')).className).toContain('count-badge');
      const toggleBtn = within(row).getByRole('button', { name: '展开' });
      expect(toggleBtn.getAttribute('aria-expanded')).toBe('false');
      expect(screen.queryByText('D:\\MissingTools')).toBeNull();

      fireEvent.click(toggleBtn);
      await waitFor(() => expect(screen.getByText('D:\\MissingTools')).toBeTruthy());
      expect(within(row).getByRole('button', { name: '收起' }).getAttribute('aria-expanded')).toBe('true');
      expect(screen.getByText('路径不存在')).toBeTruthy();

      click('添加目录');
      await waitFor(() =>
        expect(saveSpy).toHaveBeenCalledWith(['D:\\MissingTools', 'D:\\PortableApps'], ['D:\\MissingTools']),
      );
      await waitFor(() => expect(screen.getByText('D:\\PortableApps')).toBeTruthy());

      saveSpy.mockResolvedValueOnce([{ path: 'D:\\PortableApps', exists: true }]);
      fireEvent.click(screen.getByLabelText('移除目录 D:\\MissingTools'));
      await waitFor(() => expect(saveSpy).toHaveBeenCalledWith(['D:\\PortableApps'], ['D:\\MissingTools', 'D:\\PortableApps']));

      expect(within(row).getByText('1')).toBeTruthy();
      fireEvent.click(within(row).getByRole('button', { name: '收起' }));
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

      click('添加目录');
      await waitFor(() => expect(saveSpy).toHaveBeenCalledWith(['D:\\PortableApps'], []));
      await waitFor(() => expect(screen.getByText('D:\\PortableApps')).toBeTruthy());
      expect(within(rowOf('自定义扫描路径')).getByRole('button', { name: '收起' }).getAttribute('aria-expanded')).toBe('true');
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
