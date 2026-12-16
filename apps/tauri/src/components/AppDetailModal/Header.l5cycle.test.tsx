/** 测试详情 Header 图标轮换到 L5 空态时经 `admitIconCycleResult` 准入（徽章定格）并展示徽章。 */
import { describe, expect, it, vi, afterEach, beforeEach } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { act } from 'react';
import type { AppDetailViewModel } from '../../types';
// Header 文案经 i18n：测试断言 zh 文案前须初始化 i18n
import '../../i18n';

const APP_ID = 'o/r';
const REAL_ICON = 'https://cdn.simpleicons.org/r';

const hooks = vi.hoisted(() => ({
  restoreOrFetchIconCycle: vi.fn(async (_id: string) => ({
    url: REAL_ICON,
    remote_url: REAL_ICON,
    level: 2,
    source: 'simple-icons',
    is_fallback: false,
    total_levels: 5,
    is_cataloged: false,
  })),
  cycleAppIcon: vi.fn(async (_id: string) => ({
    url: '',
    remote_url: '',
    level: 5,
    source: 'none',
    is_fallback: true,
    total_levels: 5,
    is_cataloged: false,
  })),
  fetchStarredStatus: vi.fn(async (_id: string) => false),
  admitIconCycleResult: vi.fn(),
}));

vi.mock('../../services/api', () => {
  const tauriApi = new Proxy(
    {},
    {
      get(_t, prop: string) {
        if (prop === 'then') return undefined;
        if (prop === 'restoreOrFetchIconCycle') return (...a: unknown[]) => hooks.restoreOrFetchIconCycle(...(a as [string]));
        if (prop === 'cycleAppIcon') return (...a: unknown[]) => hooks.cycleAppIcon(...(a as [string]));
        if (prop === 'fetchStarredStatus') return (id: string) => hooks.fetchStarredStatus(id);
        if (prop === 'openUrl') return async () => undefined;
        if (prop.startsWith('on')) return async () => () => {};
        return async () => undefined;
      },
    },
  );
  return { tauriApi };
});

vi.mock('../../services/iconStore', async (importOriginal) => {
  const mod = await importOriginal<typeof import('../../services/iconStore')>();
  return {
    ...mod,
    admitIconCycleResult: (...a: Parameters<typeof mod.admitIconCycleResult>) => {
      hooks.admitIconCycleResult(...a);
      return mod.admitIconCycleResult(...a);
    },
  };
});

type HeaderModule = typeof import('./Header');
let Header: HeaderModule['Header'];

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

function fixtureApp(): AppDetailViewModel {
  return {
    id: APP_ID,
    name: 'L5 Fixture',
    owner: 'o',
    repo: 'r',
    icon: REAL_ICON,
    icon_bg: 'linear-gradient(135deg, #475569, #334155)',
    description: 'l5 cycle fixture',
    stars: 10,
    forks: 1,
    license: 'MIT',
    latest_version: '1.0.0',
    changelog: '',
    is_verified: false,
    readme_markdown: '',
    releases: [],
    category: 'external',
    category_name: '跨平台开源',
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: [],
    isLoading: false,
  };
}

beforeEach(async () => {
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
  vi.resetModules();
  const mod = await import('./Header');
  Header = mod.Header;
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
});

describe('Header L5 cycle goes through the sole write', () => {
  it('切到 L5 时把轮换结果交给 admitIconCycleResult（富卡/列表才能跟进）', async () => {
    render(
      <Header
        app={fixtureApp()}
        displayName="L5 Fixture"
        displayDesc="l5 cycle fixture"
        displayCategory="跨平台开源"
        platformLoading={false}
        onClose={() => {}}
      />,
    );
    const cycleBtn = await screen.findByTitle(/下一档/);
    await act(async () => {
      fireEvent.click(cycleBtn);
    });
    await waitFor(() => {
      expect(hooks.cycleAppIcon).toHaveBeenCalledWith(APP_ID);
    });
    // 核心断言：L5 结果必须走轮换准入入口（徽章定格由 iconStore 单测覆盖）。
    await waitFor(() => {
      expect(hooks.admitIconCycleResult).toHaveBeenCalledWith(
        APP_ID,
        expect.objectContaining({ url: '', level: 5 }),
        expect.anything(),
      );
    });
  });

  it('弹窗自身切 L5 即时变徽章', async () => {
    const { container } = render(
      <Header
        app={fixtureApp()}
        displayName="L5 Fixture"
        displayDesc="l5 cycle fixture"
        displayCategory="跨平台开源"
        platformLoading={false}
        onClose={() => {}}
      />,
    );
    const cycleBtn = await screen.findByTitle(/下一档/);
    await act(async () => {
      fireEvent.click(cycleBtn);
    });
    await waitFor(() => {
      expect(container.querySelector('.app-icon-fallback-badge')).toBeTruthy();
    });
  });
});

describe('Header fail-closed：dev 猜分类 + iconCycle null 仍未收录可切图', () => {
  it("category 'dev' + iconCycle null + is_cataloged=false ⇒ 未收录徽标 + 切图按钮可用", async () => {
    const { isAppCataloged } = await import('../../utils/appHelper');
    const app = {
      ...fixtureApp(),
      category: 'dev',
      category_name: '开发工具',
      is_cataloged: false,
    };
    // 未收录徽标口径：显式 false 即未收录。
    expect(isAppCataloged(app)).toBe(false);
    render(
      <Header
        app={app}
        displayName="L5 Fixture"
        displayDesc="l5 cycle fixture"
        displayCategory="开发工具"
        platformLoading={false}
        onClose={() => {}}
      />,
    );
    // category 为 'dev' 且 is_cataloged 显式为 false 时，仍判定为未收录并渲染可用切图按钮。
    const cycleBtn = await screen.findByTitle(/下一档/);
    expect(cycleBtn.hasAttribute('disabled')).toBe(false);
    await act(async () => {
      fireEvent.click(cycleBtn);
    });
    await waitFor(() => {
      expect(hooks.cycleAppIcon).toHaveBeenCalledWith(APP_ID);
    });
  });
});
