/** 测试侧边栏导航分组顺序及设备平台多选筛选交互。 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import React from 'react';
import { Sidebar } from './Sidebar';
import { parseSelectedPlatformArray, togglePlatformSet } from '../lib/platformFilter';
import { VIEW_TYPES } from '../types';
import { openPlatformFilter } from '../test-utils/platformFilter';

afterEach(() => {
  cleanup();
});

function renderSidebar(extraProps?: Partial<React.ComponentProps<typeof Sidebar>>) {
  return render(
    <Sidebar
      currentView="home"
      onSelectView={() => {}}
      onOpenAccount={() => {}}
      {...extraProps}
    />,
  );
}

function viewIds(root: Element | null): Array<string | null> {
  return Array.from(root?.querySelectorAll('[data-view-id]') ?? []).map((el) => el.getAttribute('data-view-id'));
}

describe('Sidebar layout', () => {
  it('splits the views into discovery and my own content, named for screen readers only', () => {
    const { container } = renderSidebar();
    expect(viewIds(screen.getByRole('group', { name: '发现' }))).toEqual([
      'home',
      'latest',
      'categories',
      'trends',
      'launchpad',
    ]);
    expect(viewIds(screen.getByRole('group', { name: '管理' }))).toEqual(['installed', 'favorites', 'pending', 'plugins']);
    expect(container.textContent).not.toContain('管理');
  });

  it('puts the platform filter above one row holding the account and the settings icon', () => {
    const { container } = renderSidebar();
    const footer = container.querySelector('.sidebar-footer') as HTMLElement;
    expect(footer.children[0].classList.contains('platform-filter')).toBe(true);
    const row = Array.from(footer.children[1].children);
    expect(row[0].classList.contains('network-pill')).toBe(true);
    expect(row[1].getAttribute('data-view-id')).toBe('settings');
    expect(row[1].textContent).toBe('');
    expect(row[1].getAttribute('title')).toBe('设置');
  });
});

describe('Sidebar header', () => {
  it('shows the brand and toggles the collapsed state', () => {
    const onToggleCollapsed = vi.fn();
    const { container, rerender } = renderSidebar({ onToggleCollapsed });
    expect(container.querySelector('.sidebar-header .app-brand-badge')?.textContent).toBe('YeZi');

    const collapse = screen.getByRole('button', { name: '折叠导航' });
    expect(collapse.getAttribute('aria-expanded')).toBe('true');
    fireEvent.click(collapse);
    expect(onToggleCollapsed).toHaveBeenCalledTimes(1);

    rerender(
      <Sidebar
        currentView="home"
        onSelectView={() => {}}
        onOpenAccount={() => {}}
        onToggleCollapsed={onToggleCollapsed}
        isCollapsed
      />,
    );
    const expand = screen.getByRole('button', { name: '展开导航' });
    expect(expand.getAttribute('aria-expanded')).toBe('false');
  });
});

const EXPECTED_PLATFORMS: Array<{ id: string; label: string }> = [
  { id: 'windows', label: 'Windows' },
  { id: 'macos', label: 'macOS' },
  { id: 'linux', label: 'Linux' },
  { id: 'ios', label: 'iOS' },
  { id: 'android', label: 'Android' },
  { id: 'other', label: '其他' },
];

describe('Sidebar: 设备平台 filter', () => {
  it('stays one row until opened, then lists 6 checkbox items with labels and counts', () => {
    const { container } = renderSidebar({
      selectedPlatforms: new Set(['windows', 'android', 'macos', 'linux', 'ios', 'other']),
      onTogglePlatform: () => {},
      platformCounts: { windows: 12, android: 7, macos: 5, linux: 9, ios: 3, other: 4 },
    });
    expect(screen.queryAllByRole('checkbox')).toHaveLength(0);
    const trigger = openPlatformFilter(container);
    expect(trigger.getAttribute('aria-expanded')).toBe('true');
    for (const { id, label } of EXPECTED_PLATFORMS) {
      const item = screen.getByRole('checkbox', { name: new RegExp(label) });
      expect(item.getAttribute('data-platform-id')).toBe(id);
      expect(item.getAttribute('aria-checked')).toBe('true');
    }
    expect(screen.getByText('12')).toBeTruthy();
    expect(screen.getByText('3')).toBeTruthy();
  });

  it.each([
    { selected: ['windows', 'macos', 'linux', 'ios', 'android', 'other'], text: '全部平台', filtered: false },
    { selected: ['linux'], text: 'Linux', filtered: true },
    { selected: ['other', 'windows'], text: 'Windows, 其他', filtered: true },
    { selected: [], text: '未选平台', filtered: true },
  ])('names the selection on the closed row: $text', ({ selected, text, filtered }) => {
    const { container } = renderSidebar({ selectedPlatforms: parseSelectedPlatformArray(selected) });
    const trigger = container.querySelector('.platform-trigger') as HTMLElement;
    expect(trigger.textContent).toBe(text);
    expect(trigger.getAttribute('aria-label')).toBe(`平台: ${text}`);
    expect(trigger.classList.contains('is-filtered')).toBe(filtered);
  });

  it('keeps the panel open while toggling, and 全部平台 restores every platform', () => {
    const onTogglePlatform = vi.fn();
    const onResetPlatforms = vi.fn();
    const { container } = renderSidebar({
      selectedPlatforms: new Set(['windows']),
      onTogglePlatform,
      onResetPlatforms,
    });
    openPlatformFilter(container);
    fireEvent.click(screen.getByRole('checkbox', { name: /Linux/ }));
    fireEvent.click(screen.getByRole('checkbox', { name: /iOS/ }));
    expect(onTogglePlatform.mock.calls).toEqual([['linux'], ['ios']]);
    fireEvent.click(screen.getByRole('button', { name: '全部平台' }));
    expect(onResetPlatforms).toHaveBeenCalledTimes(1);
    expect(screen.getAllByRole('checkbox')).toHaveLength(6);
  });

  it('closes on Escape, on an outside press, and when focus moves on', () => {
    const { container } = renderSidebar();
    const trigger = openPlatformFilter(container);
    const first = screen.getByRole('checkbox', { name: /Windows/ });
    first.focus();
    fireEvent.keyDown(first, { key: 'Escape' });
    expect(screen.queryAllByRole('checkbox')).toHaveLength(0);
    expect(document.activeElement).toBe(trigger);

    openPlatformFilter(container);
    fireEvent.mouseDown(document.body);
    expect(screen.queryAllByRole('checkbox')).toHaveLength(0);

    openPlatformFilter(container);
    screen.getByRole('checkbox', { name: /Windows/ }).focus();
    fireEvent.blur(screen.getByRole('checkbox', { name: /Windows/ }), {
      relatedTarget: container.querySelector('.network-pill'),
    });
    expect(screen.queryAllByRole('checkbox')).toHaveLength(0);
  });

  it('reflects selection via aria-checked', () => {
    renderSidebar({
      selectedPlatforms: new Set(['windows', 'linux']),
      onTogglePlatform: () => {},
    });
    openPlatformFilter();
    expect(
      screen.getByRole('checkbox', { name: /Windows/ }).getAttribute('aria-checked'),
    ).toBe('true');
    expect(
      screen.getByRole('checkbox', { name: /Linux/ }).getAttribute('aria-checked'),
    ).toBe('true');
    expect(
      screen.getByRole('checkbox', { name: /Android/ }).getAttribute('aria-checked'),
    ).toBe('false');
    expect(
      screen.getByRole('checkbox', { name: /macOS/ }).getAttribute('aria-checked'),
    ).toBe('false');
    expect(
      screen.getByRole('checkbox', { name: /iOS/ }).getAttribute('aria-checked'),
    ).toBe('false');
  });

  it('calls back on toggle, even for the last remaining checked item (guard lives in App)', () => {
    const onTogglePlatform = vi.fn();
    renderSidebar({
      selectedPlatforms: new Set(['windows']),
      onTogglePlatform,
    });
    openPlatformFilter();
    fireEvent.click(screen.getByRole('checkbox', { name: /Windows/ }));
    expect(onTogglePlatform).toHaveBeenCalledTimes(1);
    expect(onTogglePlatform).toHaveBeenCalledWith('windows');
  });

  it('items are keyboard-focusable native buttons', () => {
    renderSidebar({
      selectedPlatforms: new Set(['windows']),
      onTogglePlatform: () => {},
    });
    openPlatformFilter();
    const item = screen.getByRole('checkbox', { name: /Android/ });
    expect(item.tagName).toBe('BUTTON');
    (item as HTMLElement).focus();
    expect(document.activeElement).toBe(item);
  });

  it('names the filter in a tooltip when the sidebar is collapsed', () => {
    const { container } = renderSidebar({
      selectedPlatforms: new Set(['windows']),
      onTogglePlatform: () => {},
      isCollapsed: true,
    });
    expect(container.querySelector('.sidebar.collapsed')).toBeTruthy();
    const trigger = openPlatformFilter(container);
    expect(trigger.getAttribute('title')).toBe('平台: Windows');
    expect(screen.getAllByRole('checkbox')).toHaveLength(6);
  });
});

describe('Sidebar: Decision B select-nothing (empty is valid, never falls back to all)', () => {
  it('empty selection renders every platform unchecked', () => {
    renderSidebar({
      selectedPlatforms: parseSelectedPlatformArray([]),
      onTogglePlatform: () => {},
    });
    openPlatformFilter();
    expect(screen.getAllByRole('checkbox')).toHaveLength(6);
    for (const { label } of EXPECTED_PLATFORMS) {
      expect(
        screen.getByRole('checkbox', { name: new RegExp(label) }).getAttribute('aria-checked'),
      ).toBe('false');
    }
  });

  it('unknown-only persisted selection restores to all-unchecked (no fallback-to-all)', () => {
    renderSidebar({
      selectedPlatforms: parseSelectedPlatformArray(['amigaos']),
      onTogglePlatform: () => {},
    });
    openPlatformFilter();
    expect(screen.getAllByRole('checkbox')).toHaveLength(6);
    for (const { label } of EXPECTED_PLATFORMS) {
      expect(
        screen.getByRole('checkbox', { name: new RegExp(label) }).getAttribute('aria-checked'),
      ).toBe('false');
    }
  });

  it('toggling off the last checked item yields the empty set via togglePlatformSet', () => {
    const onTogglePlatform = vi.fn();
    renderSidebar({
      selectedPlatforms: parseSelectedPlatformArray(['windows']),
      onTogglePlatform,
    });
    openPlatformFilter();
    fireEvent.click(screen.getByRole('checkbox', { name: /Windows/ }));
    expect(onTogglePlatform).toHaveBeenCalledWith('windows');
    // 提交的下一状态为代表不选任何平台的空 Set，绝非拒绝操作
    expect(togglePlatformSet(parseSelectedPlatformArray(['windows']), 'windows').size).toBe(0);
  });
});

describe('Sidebar: nav items follow VIEW_TYPES', () => {
  it('导航项逐项来自 VIEW_TYPES（数量与顺序一致）', () => {
    const { container } = renderSidebar();
    expect(viewIds(container)).toEqual([...VIEW_TYPES]);
  });

  it('点击任意导航项回调对应 ViewType', () => {
    const onSelectView = vi.fn();
    const { container } = renderSidebar({ onSelectView });
    for (const id of VIEW_TYPES) {
      fireEvent.click(container.querySelector(`[data-view-id="${id}"]`) as HTMLElement);
    }
    expect(onSelectView.mock.calls.map((call) => call[0])).toEqual([...VIEW_TYPES]);
  });
});

describe('Sidebar: updates and favorites numerical badges', () => {
  it('renders the update count on My Apps and favorites badge, without blue dot', () => {
    const { container } = renderSidebar({
      updatesCount: 7,
      favoritesCount: 15,
      pendingCount: 5,
    });

    const favoritesItem = container.querySelector('[data-view-id="favorites"]');
    const installedItem = container.querySelector('[data-view-id="installed"]');
    const pendingItem = container.querySelector('[data-view-id="pending"]');

    // 可用更新数挂在「我的应用」上，侧栏没有单独的更新入口
    expect(container.querySelector('[data-view-id="updates"]')).toBeNull();
    expect(installedItem?.querySelector('.count-badge')?.textContent).toBe('7');
    expect(favoritesItem?.querySelector('.count-badge')?.textContent).toBe('15');
    expect(pendingItem?.querySelector('.count-badge')?.textContent).toBe('5');

    // 验证不渲染圆点指示器
    expect(container.querySelector('.nav-badge-dot')).toBeNull();
    expect(container.querySelector('.nav-icon-badge-dot')).toBeNull();
  });

  it('does not render badge when updatesCount or favoritesCount is 0', () => {
    const { container } = renderSidebar({
      updatesCount: 0,
      favoritesCount: 0,
    });

    const installedItem = container.querySelector('[data-view-id="installed"]');
    const favoritesItem = container.querySelector('[data-view-id="favorites"]');

    expect(installedItem?.querySelector('.count-badge')).toBeNull();
    expect(favoritesItem?.querySelector('.count-badge')).toBeNull();
    expect(container.querySelector('.nav-badge-dot')).toBeNull();
  });
});
