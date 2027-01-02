// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, renderHook, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { useAppearance, type Appearance } from '../src/appearance';
import { useStartup } from '../src/useStartup';
import { commands } from '../src/commands';
import { t } from '../src/i18n';
import { browseAndroid, installAndroid, ios } from './platforms';
import { App } from '../src/App';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
const call = vi.mocked(invoke);
const save = vi.fn<(...args: unknown[]) => Promise<void>>();
const startup = vi.fn<() => Promise<unknown>>();
function seed(): Appearance {
  return {
    theme: { value: 'system', options: ['light', 'dark', 'system'] },
    language: { value: 'zh-CN', options: ['zh-CN', 'en-US'] },
    font_size: { value: '14', options: ['12', '14', '16'] },
    ui_scale: { value: '100', options: ['100', '110', '125', '150'] },
  };
}

beforeEach(() => {
  vi.resetAllMocks();
  save.mockResolvedValue(undefined);
  call.mockImplementation(async (name, args) => {
    if (name === 'save_appearance') return save(args);
    if (name === 'get_startup_snapshot') return startup();
    if (name !== 'apply_theme') throw Error(name);
  });
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it('orders rapid changes per key, ignores an earlier failure and restores the last confirmed choice', async () => {
  const initial = seed();
  const { result } = renderHook(() => useAppearance(initial));
  let fail!: () => void;
  save.mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
  await act(async () => { result.current.select('theme', 'light'); });
  await act(async () => {
    result.current.select('theme', 'dark');
    result.current.select('language', 'en-US');
  });
  expect(save).toHaveBeenCalledTimes(2);
  expect(t('设置', 'Settings')).toBe('Settings');
  expect(document.documentElement.lang).toBe('en-US');
  expect(document.documentElement.dataset.theme).toBe('dark');
  await act(async () => fail());
  expect(save).toHaveBeenLastCalledWith({ key: 'theme', value: 'dark' });
  expect(result.current.errors.theme).toBe(false);
  save.mockRejectedValueOnce('database');
  await act(async () => { result.current.select('theme', 'system'); });
  expect(result.current.errors.theme).toBe(true);
  expect(document.documentElement.dataset.theme).toBe('dark');
  expect(document.documentElement.lang).toBe('en-US');
});

it('preserves independent writes during snapshot refresh and rolls back only the failed key', async () => {
  const { result, rerender } = renderHook(useAppearance, { initialProps: seed() });
  let fail!: () => void;
  save.mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
  await act(async () => { result.current.select('font_size', '16'); });
  const snapshot = seed();
  snapshot.ui_scale.value = '150';
  rerender(snapshot);
  const root = document.documentElement;
  expect(root.dataset.fontSize).toBe('16');
  expect(root.style.getPropertyValue('--app-zoom')).toBe('1.5');
  await act(async () => fail());
  expect(root.dataset.fontSize).toBe('14');
  expect(root.style.getPropertyValue('--app-zoom')).toBe('1.5');
  expect(result.current.errors.font_size).toBe(true);
  await act(async () => result.current.select('ui_scale', '500'));
  expect(save).toHaveBeenCalledTimes(1);
});

it('discards settings from reads issued before the write receipt, retaining catalog results', async () => {
  let finish!: (value: unknown) => void;
  startup.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  const read = commands.startup();
  await commands.saveAppearance('theme', 'dark');
  finish({ generation: 2, apps: [], appearance: seed() });
  expect(await read).toEqual({ generation: 2, apps: [] });
});

it('follows system theme only while selected and releases the listener', async () => {
  const scheme = Object.assign(new EventTarget(), { matches: false });
  vi.stubGlobal('matchMedia', () => scheme);
  const settings = seed();
  const { result, unmount } = renderHook(() => useAppearance(settings, true));
  const root = document.documentElement;
  expect(root.dataset.theme).toBe('light');
  scheme.matches = true;
  scheme.dispatchEvent(new Event('change'));
  expect(root.dataset.theme).toBe('dark');
  await act(async () => result.current.select('theme', 'light'));
  scheme.dispatchEvent(new Event('change'));
  expect(root.dataset.theme).toBe('light');
  expect(call).toHaveBeenLastCalledWith('apply_theme', { dark: false });
  unmount();
  call.mockClear();
  scheme.dispatchEvent(new Event('change'));
  expect(call).not.toHaveBeenCalled();
});

it('retires in-flight and queued edits when an import replaces the settings snapshot', async () => {
  const { result, rerender } = renderHook(useAppearance, { initialProps: seed() });
  let finish!: () => void;
  save.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  await act(async () => result.current.select('theme', 'dark'));
  await act(async () => result.current.select('theme', 'system'));
  act(() => {
    window.dispatchEvent(new Event('yezi://settings-changed'));
    commands.settingsImported();
  });
  const imported = seed();
  imported.theme.value = 'light';
  rerender(imported);
  await act(async () => finish());
  expect(save).toHaveBeenCalledTimes(1);
  expect(document.documentElement.dataset.theme).toBe('light');
  save.mockRejectedValueOnce('local_failed');
  await act(async () => result.current.select('theme', 'dark'));
  expect(result.current.display?.theme.value).toBe('light');
});

it('uses live Android night mode on a WebView with a frozen media query and retires delayed replies', async () => {
  const settings = seed();
  const root = document.documentElement;
  const { result } = renderHook(() => useAppearance(settings, true));
  const notify = () => window.dispatchEvent(new Event('yezi://theme-changed'));
  call.mockResolvedValueOnce(true);
  await act(async () => { notify(); });
  expect(call).toHaveBeenLastCalledWith('apply_theme', { dark: false, followSystem: true });
  expect(root.dataset.theme).toBe('dark');
  call.mockResolvedValueOnce(false);
  await act(async () => { notify(); });
  expect(root.dataset.theme).toBe('light');
  let finish!: (dark: boolean) => void;
  call.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  await act(async () => { notify(); });
  await act(async () => result.current.select('theme', 'dark'));
  await act(async () => finish(false));
  expect(root.dataset.theme).toBe('dark');
});

it.each([true, false])('reconciles an imported snapshot after a competing theme write succeeds=%s', async success => {
  const imported = seed();
  imported.language.value = 'en-US';
  imported.theme.value = 'light';
  imported.font_size.value = '16';
  let finish!: () => void;
  startup.mockResolvedValueOnce({ generation: 1, apps: [], appearance: seed() })
    .mockImplementationOnce(() => new Promise(resolve => {
      finish = () => resolve({ generation: 2, apps: [], appearance: imported });
    }))
    .mockResolvedValue({ generation: 3, apps: [], appearance: {
      ...imported, theme: { ...imported.theme, value: success ? 'dark' : 'light' },
    } });
  const { result } = renderHook(() => useAppearance(useStartup().snapshot?.appearance));
  await act(async () => {});
  await act(async () => { window.dispatchEvent(new Event('yezi://settings-changed')); });
  if (!success) save.mockRejectedValueOnce('database');
  await act(async () => result.current.select('theme', 'dark'));
  await act(async () => finish());
  expect(document.documentElement.lang).toBe('en-US');
  expect(document.documentElement.dataset.fontSize).toBe('16');
  expect(document.documentElement.dataset.theme).toBe(success ? 'dark' : 'light');
  expect(result.current.errors.theme).toBe(!success);
  expect(save).toHaveBeenCalledTimes(1);
});

it.each([installAndroid, browseAndroid, ios])(
  'applies manual choices without a native night-mode callback on $platform ($install)', async capabilities => {
    const snapshot = seed();
    snapshot.language.value = 'en-US';
    snapshot.theme.value = 'dark';
    vi.stubGlobal('matchMedia', undefined);
    const { result } = renderHook(() => useAppearance(snapshot, capabilities.system_theme));
    const root = document.documentElement;
    expect(root.lang).toBe('en-US');
    expect(root.dataset.theme).toBe('dark');
    await act(async () => result.current.select('theme', 'light'));
    expect(root.dataset.theme).toBe('light');
    expect(save).toHaveBeenCalledWith({ key: 'theme', value: 'light' });
    await act(async () => {
      window.dispatchEvent(new Event('pagehide'));
      window.dispatchEvent(new Event('pageshow'));
      window.dispatchEvent(new Event('pageshow'));
      window.dispatchEvent(new Event('yezi://theme-changed'));
    });
    expect(call.mock.calls.filter(([name]) => name === 'apply_theme')).toHaveLength(capabilities.system_theme ? 3 : 0);
    expect(root.dataset.theme).toBe('light');
  });

it.each([installAndroid, browseAndroid, ios])(
  'restores saved appearance, network and sources together on $platform ($install)', async capabilities => {
    history.replaceState({ tab: 'mine', settings: true }, '');
    const appearance = seed();
    appearance.theme.value = 'dark';
    appearance.language.value = 'en-US';
    const url = 'https://fixture.invalid/catalog.json';
    call.mockImplementation(async name => {
      switch (name) {
        case 'get_startup_snapshot': return { generation: 1, apps: [], capabilities, appearance };
        case 'settings_anchor': return 'network';
        case 'mobile_account': return { status: 'anonymous', generation: 1, attempt: 0, flow: 'idle' };
        case 'favorite_apps': return [];
        case 'refresh_catalog':
        case 'apply_theme':
        case 'device_info': return null;
        case 'apk_downloads': return { revision: 1, tasks: [] };
        case 'apk_installs': return { enabled: true, revision: 1, installs: [], installed: [] };
        case 'network_settings': return { generation: '2', active_mirror: 'https://mirror.example', quotas: [],
          proxy: capabilities.system_proxy ? 'direct' : undefined };
        case 'catalog_sources': return { revision: 4, primary: 'official', sources: [url] };
        default: throw Error(name);
      }
    });
    render(<App />);
    await screen.findByText('https://mirror.example');
    expect(document.documentElement.lang).toBe('en-US');
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(!!screen.queryByText('System proxy')).toBe(capabilities.system_proxy);
    fireEvent.click(screen.getByRole('button', { name: /Expand Catalog/ }));
    await screen.findByDisplayValue(url);
    expect(!!screen.queryByText('Pick document')).toBe(capabilities.documents);
    if (capabilities === ios) {
      expect(call.mock.calls.filter(([name]) => name === 'mobile_account'))
        .toEqual([['mobile_account', { request: { action: 'read' } }]]);
      expect(call.mock.calls.map(([name]) => name).filter(name =>
        !['get_startup_snapshot', 'settings_anchor', 'favorite_apps', 'refresh_catalog', 'network_settings', 'catalog_sources', 'mobile_account',
          'recent_views'].includes(name))).toEqual([]);
    }
  });
