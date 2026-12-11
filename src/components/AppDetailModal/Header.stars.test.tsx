/** 详情顶栏星数标签与富卡共用 formatStars：小仓库显示原数，千级起用 k。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render } from '@testing-library/react';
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

function fixture(stars: number): AppDetailViewModel {
  return {
    id: 'test/demo-app',
    name: 'Demo App',
    owner: 'test',
    repo: 'demo-app',
    icon: 'https://cdn.example.com/icon.png',
    icon_bg: '#333333',
    description: 'A test demo app',
    stars,
    forks: 1,
    license: 'MIT',
    latest_version: '1.2.0',
    changelog: '',
    is_verified: false,
    readme_markdown: '',
    releases: [],
    category: 'dev',
    category_name: '开发工具',
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: ['windows'],
    isLoading: false,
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

function renderStarTag(stars: number): Element | null {
  const app = fixture(stars);
  const { container } = render(
    <Header
      app={app}
      displayName={app.name}
      displayDesc={app.description}
      displayCategory={app.category_name}
      platformLoading={false}
      onClose={() => {}}
    />,
  );
  return container.querySelector('.modal-tags .modal-tag');
}

function starText(stars: number): string {
  return renderStarTag(stars)?.textContent ?? '';
}

describe('Header 星数标签', () => {
  it.each([
    [0, '0'],
    [7, '7'],
    [42, '42'],
    [999, '999'],
    [1500, '1.5k'],
    [12000, '12.0k'],
  ])('%i stars → %s', (stars, expected) => {
    expect(starText(stars)).toBe(expected);
  });

  it('星数前带星形图标', () => {
    const tag = renderStarTag(42);
    expect(tag?.classList.contains('modal-tag-star')).toBe(true);
    expect(tag?.querySelector('svg')).not.toBeNull();
  });
});
