/** 测试详情顶栏收录按钮：官方收录隐藏，本地收录/草稿为按下态，未收录可移入。 */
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

function fixture(overrides: Partial<AppDetailViewModel> & Record<string, unknown> = {}): AppDetailViewModel {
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
  } as AppDetailViewModel;
}

let Header: typeof import('./Header').Header;
let resolveDetailCollectState: typeof import('./Header').resolveDetailCollectState;

beforeEach(async () => {
  vi.resetModules();
  ({ Header, resolveDetailCollectState } = await import('./Header'));
  await i18n.changeLanguage('zh-CN');
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

function renderHeader(
  app: AppDetailViewModel,
  props: { isDraftExisting?: boolean; isMovingIn?: boolean; onMoveIn?: () => void } = {},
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

describe('resolveDetailCollectState', () => {
  it.each([
    ['官方蓝标', { is_cataloged: true, is_verified: true }, false, 'hidden'],
    ['官方蓝标即使草稿存在仍隐藏', { is_cataloged: true, is_verified: true }, true, 'hidden'],
    ['远端目录行', { is_cataloged: true, source: 'remote' }, false, 'hidden'],
    ['本地收录黄标', { is_cataloged: true, source: 'local' }, false, 'collected'],
    ['已提交本地收录', { is_cataloged: true, status: 'submitted' }, false, 'collected'],
    ['草稿行', { is_cataloged: true, source: 'custom' }, false, 'collected'],
    ['未收录但草稿已存在', { is_cataloged: false }, true, 'collected'],
    ['未收录', { is_cataloged: false }, false, 'available'],
    ['收录位缺席按未收录', {}, false, 'available'],
  ] as const)('%s', (_label, app, draft, expected) => {
    expect(resolveDetailCollectState(app, draft)).toBe(expected);
  });
});

describe('Header 收录按钮', () => {
  it('未收录：渲染可点击按钮，点击触发移入', () => {
    const onMoveIn = vi.fn();
    renderHeader(fixture({ is_cataloged: false }), { onMoveIn });
    const btn = screen.getByTestId('detail-collect-btn');
    expect(btn.getAttribute('aria-pressed')).toBe('false');
    expect(btn.getAttribute('aria-label')).toBe('收录');
    fireEvent.click(btn);
    expect(onMoveIn).toHaveBeenCalledTimes(1);
  });

  it('草稿已存在：按下态且点击不再移入', () => {
    const onMoveIn = vi.fn();
    renderHeader(fixture({ is_cataloged: false }), { onMoveIn, isDraftExisting: true });
    const btn = screen.getByTestId('detail-collect-btn');
    expect(btn.getAttribute('aria-pressed')).toBe('true');
    expect(btn.getAttribute('aria-label')).toBe('已收录');
    fireEvent.click(btn);
    expect(onMoveIn).not.toHaveBeenCalled();
  });

  it('移入进行中：点击被忽略', () => {
    const onMoveIn = vi.fn();
    renderHeader(fixture({ is_cataloged: false }), { onMoveIn, isMovingIn: true });
    const btn = screen.getByTestId('detail-collect-btn');
    expect(btn.getAttribute('aria-label')).toBe('收录中…');
    fireEvent.click(btn);
    expect(onMoveIn).not.toHaveBeenCalled();
  });

  it('官方收录不渲染', () => {
    renderHeader(fixture({ is_cataloged: true, is_verified: true }), { onMoveIn: vi.fn() });
    expect(screen.queryByTestId('detail-collect-btn')).toBeNull();
  });

  it('加载中且收录位未落定时不渲染', () => {
    const app = fixture({ isLoading: true });
    delete (app as { is_cataloged?: unknown }).is_cataloged;
    renderHeader(app, { onMoveIn: vi.fn() });
    expect(screen.queryByTestId('detail-collect-btn')).toBeNull();
  });

  it('未传 onMoveIn 不渲染', () => {
    renderHeader(fixture({ is_cataloged: false }));
    expect(screen.queryByTestId('detail-collect-btn')).toBeNull();
  });
});
