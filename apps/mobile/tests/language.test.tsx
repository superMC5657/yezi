// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { App } from '../src/App';
import { installAndroid } from './platforms';
import { description, setLanguage, shared, type Language } from '../src/i18n';
import type { Appearance } from '../src/appearance';
import type { DownloadTask } from '../src/useDownloads';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const app = { id: 'test/source', name: 'Sample', source: 'remote', platforms: ['android', 'other'],
  description: '用于测试', description_en: 'For testing' };
const task: DownloadTask = {
  app_id: app.id, release_repo: 'test/release', version: 'v2', selection_key: 'selected',
  file_name: 'sample.apk', package_name: 'test.sample', attempt_id: 'a'.repeat(32),
  status: 'completed_unverified', digest: 'completed_unverified', sha256: 'b'.repeat(64),
  received: 4096, total: 4096, reason: null,
  facts: { package_name: 'test.sample', version_name: '2', version_code: 2, signer_sha256: [],
    min_sdk: 24, split: false, native_abis: [], device_abis: ['x86_64'], device_sdk: 36, system_version: '16' },
};

let language: Language;
const anchor = vi.fn<() => Promise<string | null>>();
const network = vi.fn<() => Promise<unknown>>();
function appearance(): Appearance {
  return {
    language: { value: language, options: ['zh-CN', 'en-US'] },
    theme: { value: 'system', options: ['system', 'light', 'dark'] },
    font_size: { value: '14', options: ['12', '14', '16'] },
    ui_scale: { value: '100', options: ['100', '110', '125', '150'] },
  };
}

const click = async (name: string | RegExp) => fireEvent.click(await screen.findByRole('button', { name }));
const calls = (command: string) => vi.mocked(invoke).mock.calls.filter(([name]) => name === command);

beforeEach(() => {
  language = 'en-US';
  history.replaceState({ tab: 'home' }, '');
  vi.resetAllMocks();
  anchor.mockResolvedValue(null);
  network.mockResolvedValue({ generation: '1', proxy: 'direct', active_mirror: 'direct', quotas: [] });
  vi.mocked(invoke).mockImplementation(async (name, args) => {
    switch (name) {
      case 'get_startup_snapshot': return { capabilities: installAndroid, generation: 1, appearance: appearance(), apps: [app] };
      case 'settings_anchor': return anchor();
      case 'network_settings': return network();
      case 'catalog_sources': return { revision: 1, sources: [] };
      case 'save_appearance': language = (args as { value: Language }).value; return;
      case 'device_info': return { system_version: '16', abis: ['x86_64'] };
      case 'apply_theme':
      case 'refresh_catalog': return;
      case 'browse_home': return { featured: [app], recent: [], fallback: false };
      case 'browse_apps': return { items: [app], total: 1, has_more: false, matched: 1, platform_counts: {}, unconfirmed: 0 };
      case 'favorite_apps': return [app];
      case 'browse_detail': return {
        app_id: app.id, status: 'available', description: '项目详情', description_en: 'Test project',
        release_repo: task.release_repo, version: task.version, cached_at: 1, is_stale: false,
        has_apk: true, changelog: '原文', apk: {
          revision: 'release', system_version: '16', abis: ['x86_64'], recommended: null,
          candidates: [], excluded: [{ name: 'split.apk', reason: 'split' }], incomplete: false,
        },
      };
      case 'apk_downloads': return { revision: 1, tasks: [task] };
      case 'apk_installs': return {
        revision: 1, enabled: true, installs: [], installed: [{
          id: 'other', app_id: 'test/another', app_name: 'Another', visibility: 'confirmed',
          version_code: 1, package_name: 'test.another', update: { status: 'frozen' },
        }],
      };
      case 'preview_apk_install': return { id: 'preview', previous: null, source_changed: false };
      case 'install_apk': throw 'signature';
      default: throw Error(name);
    }
  });
});

afterEach(() => {
  cleanup();
  setLanguage('zh-CN');
});

it('restores the network anchor after its rows arrive, keeping the user in control', async () => {
  history.replaceState({ tab: 'mine', settings: true }, '');
  anchor.mockResolvedValue('network');
  let finish!: () => void;
  network.mockImplementationOnce(() => new Promise(resolve => {
    finish = () => resolve({ generation: '2', proxy: 'direct', active_mirror: 'direct', quotas: [] });
  }));
  render(<App />);
  const heading = await screen.findByRole('heading', { name: 'Network' });
  const group = heading.closest('section')!;
  const scroll = vi.fn();
  group.scrollIntoView = scroll;
  expect(scroll).not.toHaveBeenCalled();
  await act(async () => finish());
  expect(scroll).toHaveBeenCalledTimes(1);
  await act(async () => window.dispatchEvent(new Event('yezi://network-changed')));
  expect(scroll).toHaveBeenCalledTimes(1);
});

it('changes language without resetting discovery, restores both focus targets and reloads from the saved choice', async () => {
  language = 'zh-CN';
  const first = render(<App />);
  await screen.findByRole('heading', { name: '精选' });
  await click('发现');
  await click('搜索应用');
  const field = screen.getByRole('searchbox', { name: '搜索应用' });
  fireEvent.change(field, { target: { value: '原文' } });
  await click('我的');
  const settings = await screen.findByRole('button', { name: '设置' });
  settings.focus();
  fireEvent.click(settings);
  await click('语言 · 简体中文');
  await click('English');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  const selector = await screen.findByRole('button', { name: 'Language · English' });
  expect(document.activeElement).toBe(selector);
  expect(calls('save_appearance')).toEqual([['save_appearance', { key: 'language', value: 'en-US' }]]);
  await click('Back');
  expect(await screen.findByRole('button', { name: 'Settings' })).toBe(settings);
  expect(document.activeElement).toBe(settings);
  await click('Discover');
  expect(screen.getByRole('searchbox', { name: 'Search apps' })).toBe(field);
  expect((field as HTMLInputElement).value).toBe('原文');
  first.unmount();
  history.replaceState({ tab: 'home' }, '');
  render(<App />);
  await screen.findByRole('heading', { name: 'Featured' });
  expect(calls('save_appearance')).toHaveLength(1);
});

it('uses the persisted language for navigation, filters, descriptions, APKs and accessible names', async () => {
  render(<App />);
  await screen.findByRole('heading', { name: 'Featured' });
  expect(document.documentElement.lang).toBe('en-US');
  expect(within(screen.getByRole('main', { name: 'Home' })).getByText('For testing')).toBeTruthy();
  expect(screen.getByRole('navigation', { name: 'Main navigation' })).toBeTruthy();
  await click('Discover');
  await click('Search apps');
  expect(screen.getByRole('searchbox', { name: 'Search apps' })).toBeTruthy();
  await click('Category, currently All categories');
  await click('Network');
  await screen.findByRole('button', { name: 'Category, currently Network' });
  await click('Platforms, currently Android');
  expect(screen.getByRole('checkbox', { name: 'Other' })).toBeTruthy();
  await click('Close');
  await screen.findByRole('main', { name: 'Discover' });
  await click('View details for Sample');
  const details = within(await screen.findByRole('main', { name: app.name }));
  await details.findByText('Test project');
  expect(details.getByText('Android, Other')).toBeTruthy();
  expect(details.getByText('原文')).toBeTruthy();
  expect(details.getByRole('button', { name: 'Remove favorite' })).toBeTruthy();
  await click(/Excluded files/);
  expect(details.getByText('Split package, requires other files')).toBeTruthy();
  await click('Back');
  await screen.findByRole('button', { name: 'Category, currently Network' });
  await click('Me');
  expect(await screen.findByRole('img', { name: 'Locked' })).toBeTruthy();
  expect(screen.getByRole('button', { name: 'Manage Another' })).toBeTruthy();
  await click('Device');
  expect(screen.getByRole('heading', { name: 'Device info' })).toBeTruthy();
});

it('relocalizes an open dialog, verification facts and a retained error without resubmitting', async () => {
  history.replaceState({ tab: 'mine', downloads: true }, '');
  render(<App />);
  await click('Verification details');
  expect(screen.getByText('Actual package')).toBeTruthy();
  await click('Install');
  const dialog = within(await screen.findByRole('dialog', { name: 'Confirm install' }));
  fireEvent.click(await dialog.findByRole('checkbox', { name: 'I accept the risk of an unverified file' }));
  await click('Confirm install');
  await dialog.findByText(/confirm signature compatibility/);
  language = 'zh-CN';
  await act(async () => { window.dispatchEvent(new Event('orientationchange')); });
  expect(document.documentElement.lang).toBe('zh-CN');
  expect(screen.getByRole('dialog', { name: '确认安装' })).toBeTruthy();
  expect(dialog.getByText('无法确认签名兼容，已停止操作。')).toBeTruthy();
  expect(dialog.getByRole('checkbox', { name: '我了解未校验的风险' }).getAttribute('aria-checked')).toBe('false');
  expect(screen.getByText('实际包名')).toBeTruthy();
  expect(calls('install_apk')).toHaveLength(1);
});

it('falls back to the original catalog text when the English field is missing or blank', () => {
  setLanguage('en-US');
  expect(description({ ...app, description_en: '  ' })).toBe(app.description);
  expect(description(app, { description: '' })).toBe(app.description_en);
  expect(shared('settings', 'theme_light')).toBe('Light');
  setLanguage('zh-CN');
  expect(description(app)).toBe(app.description);
  expect(shared('settings', 'theme_light')).toBe('明亮');
});

it('suspends settings IPC on pagehide and renews subscriptions once on pageshow', async () => {
  history.replaceState({ tab: 'mine', settings: true }, '');
  render(<App />);
  await screen.findByText('None');
  let finish!: () => void;
  network.mockImplementationOnce(() => new Promise(resolve => {
    finish = () => resolve({ generation: '2', proxy: 'system', active_mirror: 'direct', quotas: [] });
  }));
  const send = (name: string) => window.dispatchEvent(new Event(name));
  await act(async () => { send('yezi://network-changed'); });
  send('pagehide');
  vi.mocked(invoke).mockClear();
  await act(async () => {
    send('yezi://theme-changed');
    send('yezi://network-changed');
    send('yezi://catalog-changed');
    send('yezi://settings-changed');
    finish();
  });
  expect(invoke).not.toHaveBeenCalled();
  expect(screen.getByText('None')).toBeTruthy();
  await act(async () => { send('pageshow'); send('pageshow'); });
  for (const name of ['apply_theme', 'network_settings', 'get_startup_snapshot', 'catalog_sources']) {
    expect(calls(name), name).toHaveLength(1);
  }
  await act(async () => { send('yezi://network-changed'); });
  expect(calls('network_settings')).toHaveLength(2);
});
