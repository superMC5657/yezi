/** 测试详情顶栏移入收录按钮：精选收录不渲染，已移入为按下态，未收录可移入。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import i18n from '../../i18n';
import type { AppDetailViewModel } from '../../types';

vi.mock('../../lib/z-log', () => ({
  zlogInfo: () => {},
  zlogWarn: () => {},
  zlogError: () => {},
  initZLog: () => {},
}));

vi.mock('../../services/api', () => {
  const tauriApi = new Proxy(
    {},
    {
      get(_t, prop: string) {
        if (prop === 'then') return undefined;
        if (prop === 'fetchStarredStatus') return async () => false;
        if (prop === 'restoreOrFetchIconCycle') return async () => null;
        if (prop.startsWith('on')) return async () => () => {};
        return async () => undefined;
      },
    },
  );
  return { tauriApi };
});

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

/** 详情投影上的收录来源标记（`AppDetail` 类型外的运行期字段）。 */
type SourceMarks = { source?: string; status?: string };

function fixture(overrides: Partial<AppDetailViewModel> & SourceMarks = {}): AppDetailViewModel {
  return {
    id: 'test/demo-app',
    name: 'Demo App',
    owner: 'test',
    repo: 'demo-app',
    icon: '',
    icon_bg: '#333333',
    description: 'A test demo app',
    stars: 10,
    forks: 1,
    license: 'MIT',
    latest_version: '1.2.0',
    changelog: '',
    is_verified: false,
    readme_markdown: '',
    releases: [],
    category: 'external',
    category_name: '',
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: ['windows'],
    isLoading: false,
    ...overrides,
  };
}

let Header: typeof import('./Header').Header;

beforeEach(async () => {
  vi.resetModules();
  ({ Header } = await import('./Header'));
  await i18n.changeLanguage('zh-CN');
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

function renderHeader(
  app: AppDetailViewModel,
  props: { isCustomExisting?: boolean; isMovingIn?: boolean; onMoveIn?: () => void } = {},
) {
  return render(
    <Header
      app={app}
      displayName={app.name}
      displayDesc={app.description}
      displayCategory={app.category_name}
      platformLoading={false}
      onClose={() => {}}
      {...props}
    />,
  );
}

describe('Header 移入收录按钮', () => {
  it('未收录：渲染可点击按钮，点击触发移入', () => {
    const onMoveIn = vi.fn();
    renderHeader(fixture({ is_cataloged: false }), { onMoveIn });
    const btn = screen.getByTestId('detail-move-in-btn');
    expect(btn.getAttribute('aria-pressed')).toBe('false');
    expect(btn.getAttribute('aria-label')).toBe('收录');
    fireEvent.click(btn);
    expect(onMoveIn).toHaveBeenCalledTimes(1);
  });

  it('草稿已存在：按下态且点击不再移入', () => {
    const onMoveIn = vi.fn();
    renderHeader(fixture({ is_cataloged: false }), { onMoveIn, isCustomExisting: true });
    const btn = screen.getByTestId('detail-move-in-btn');
    expect(btn.getAttribute('aria-pressed')).toBe('true');
    expect(btn.getAttribute('aria-label')).toBe('已移入收录');
    fireEvent.click(btn);
    expect(onMoveIn).not.toHaveBeenCalled();
  });

  it('本地库黄标：按下态', () => {
    renderHeader(fixture({ is_cataloged: true, source: 'local' }), { onMoveIn: vi.fn() });
    expect(screen.getByTestId('detail-move-in-btn').getAttribute('aria-pressed')).toBe('true');
  });

  it('移入进行中：禁用', () => {
    const onMoveIn = vi.fn();
    renderHeader(fixture({ is_cataloged: false }), { onMoveIn, isMovingIn: true });
    const btn = screen.getByTestId('detail-move-in-btn') as HTMLButtonElement;
    expect(btn.getAttribute('aria-label')).toBe('收录中…');
    expect(btn.disabled).toBe(true);
  });

  it.each([
    ['蓝标', fixture({ is_cataloged: true, is_verified: true }), false],
    ['远端目录行（转正归档草稿仍在草稿集）', fixture({ is_cataloged: true, source: 'remote' }), true],
  ])('精选收录不渲染：%s', (_label, app, existing) => {
    renderHeader(app, { onMoveIn: vi.fn(), isCustomExisting: existing });
    expect(screen.queryByTestId('detail-move-in-btn')).toBeNull();
  });

  it('加载中且收录位未落定时不渲染', () => {
    const app = fixture({ isLoading: true });
    delete (app as { is_cataloged?: unknown }).is_cataloged;
    renderHeader(app, { onMoveIn: vi.fn() });
    expect(screen.queryByTestId('detail-move-in-btn')).toBeNull();
  });

  it('未传 onMoveIn 不渲染', () => {
    renderHeader(fixture({ is_cataloged: false }));
    expect(screen.queryByTestId('detail-move-in-btn')).toBeNull();
  });
});
