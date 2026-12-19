/** 测试详情弹窗的 README Markdown 渲染与 GitHub 风格警示块转换。 */
import { describe, expect, it, vi, afterEach } from 'vitest';
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from '@testing-library/react';
import type { AppDetailViewModel, DownloadProgressPayload, ReleaseAsset } from '../types';
// Header 文案经 i18n：渲染 AppDetailModal 须初始化 i18n
import '../i18n';

const hooks = vi.hoisted(() => ({
  fetchStarredStatus: vi.fn(async (_id: string) => false),
  fetchOrCacheAssetUrl: vi.fn(),
  onDownloadProgress: vi.fn(async (_fn: (progress: DownloadProgressPayload) => void) => () => {}),
  openUrl: vi.fn(async (_url: string) => {}),

  getReadmeVariants: vi.fn(async (_id: string, _forceRefresh?: boolean) => ({
    variants: [] as { lang: string; path: string; markdown: string }[],
  })),
}));

vi.mock('../services/api', () => {
  const tauriApi = new Proxy(
    {},
    {
      get(_t, prop: string) {
        if (prop === 'then') return undefined;
        if (prop === 'repositoryStar') return async (id: string) => ({ starred: await hooks.fetchStarredStatus(id), stars: null });
        if (prop === 'getReadmeVariants')
          return (id: string, forceRefresh?: boolean) => hooks.getReadmeVariants(id, forceRefresh);
        if (prop === 'openUrl') return hooks.openUrl;
        if (prop === 'fetchOrCacheAssetUrl') return hooks.fetchOrCacheAssetUrl;
        if (prop === 'onDownloadProgress') return hooks.onDownloadProgress;
        if (prop.startsWith('on')) return async () => () => {};
        return async () => undefined;
      },
    },
  );
  return { tauriApi };
});

import { AppDetailModal } from './AppDetailModal';
import * as appHelper from '../utils/appHelper';
import { clearReadmeVariantsCache, useDetailReadme } from './AppDetailModal/useDetailReadme';

import { ReadmeSection } from './AppDetailModal/ReadmeSection';
import { ASSET_PLACEHOLDER_SRC, __resetAssetCacheForTests } from '../services/assetCache';
import { DiscussionMarkdown } from '../views/LaunchpadView/DiscussionMarkdown';
import { ChangelogDrawer } from '../views/InstalledView/ChangelogDrawer';
import type { ReadmeVariant } from '../services/api';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

afterEach(() => {
  cleanup();
  clearReadmeVariantsCache();
  __resetAssetCacheForTests();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.clearAllMocks();
});

function fixtureApp(readme: string): AppDetailViewModel {
  return {
    id: 'testowner/testrepo',
    name: 'Readme Fixture',
    owner: 'testowner',
    repo: 'testrepo',
    icon: '📦',
    icon_bg: 'linear-gradient(135deg, #475569, #334155)',
    description: 'fixture for readme characterization',
    stars: 3,
    forks: 0,
    license: 'MIT',
    latest_version: '1.0.0',
    changelog: '',
    is_verified: true,
    readme_markdown: readme,
    releases: [],
    category: 'system',
    category_name: '应用',
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: ['windows'],
    isLoading: false,
  };
}

function renderModal(readme: string): HTMLElement {
  const { container } = render(
    <AppDetailModal
      app={fixtureApp(readme)}
      isInstalled={false}
      platformLoading={false}
      onClose={() => {}}
      onInstall={async () => {}}
      onLaunch={() => {}}
    />,
  );
  return container;
}

describe('readme characterization (real AppDetailModal path)', () => {
  it('renders markdown headings and links as HTML', async () => {
    const container = renderModal('# Char Readme Title\n\n[docs](https://example.com/docs)');
    await waitFor(() => {
      expect(hooks.fetchStarredStatus).toHaveBeenCalled();
    });
    const body = container.querySelector('.readme-markdown-body');
    expect(body?.innerHTML).toContain('Char Readme Title');
    const link = body?.querySelector('a[href="https://example.com/docs"]');
    expect(link?.textContent).toBe('docs');
  });

  it('preprocesses GitHub alert blocks into alert divs', async () => {
    const container = renderModal('> [!NOTE]\n> char alert body');
    await waitFor(() => {
      expect(hooks.fetchStarredStatus).toHaveBeenCalled();
    });
    const body = container.querySelector('.readme-markdown-body');
    expect(body?.querySelector('.markdown-alert-note')).toBeTruthy();
    expect(body?.innerHTML).toContain('char alert body');
  });

  it('shows loading description when readme is absent while loading', () => {
    const app = { ...fixtureApp(''), isLoading: true };
    render(
      <AppDetailModal
        app={app}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
      />,
    );
    expect(screen.getAllByText('fixture for readme characterization').length).toBeGreaterThan(0);
  });

  it('handles malformed percent-encoded and metacharacter #anchors safely', async () => {
    const scrollSpy = vi.fn();
    const container = renderModal(
      [
        '[bad](#bad%E0%A4%A)',
        '[special](#sec%22quote%5Dbracket)',
        '<a name=\'sec"quote]bracket\'>Target</a>',
      ].join('\n\n'),
    );
    await waitFor(() => {
      expect(hooks.fetchStarredStatus).toHaveBeenCalled();
    });

    const body = container.querySelector('.readme-markdown-body')!;
    const badLink = body.querySelector('a[href="#bad%E0%A4%A"]')!;
    const specialLink = body.querySelector('a[href="#sec%22quote%5Dbracket"]')!;
    const namedTarget = body.querySelector('[name]') as HTMLElement | null;
    if (namedTarget) {
      namedTarget.scrollIntoView = scrollSpy;
    }

    expect(() => fireEvent.click(badLink)).not.toThrow();
    expect(() => fireEvent.click(specialLink)).not.toThrow();
    if (namedTarget) {
      expect(scrollSpy).toHaveBeenCalledTimes(1);
    }
  });

  it('does not cache transient empty readme variants and retries on next open', async () => {
    hooks.getReadmeVariants
      .mockResolvedValueOnce({ variants: [] })
      .mockResolvedValueOnce({
        variants: [
          { lang: 'zh-CN', path: 'README.zh-CN.md', markdown: '# 中文自述' },
          { lang: 'en-US', path: 'README.md', markdown: '# English Readme' },
        ],
      });

    const app = { ...fixtureApp('# English Readme'), id: 'superMC5657/yezi' };
    const first = render(
      <AppDetailModal
        app={app}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
      />,
    );
    await waitFor(() => {
      expect(hooks.getReadmeVariants).toHaveBeenCalledTimes(1);
    });
    expect(first.container.querySelector('.readme-markdown-body')?.innerHTML).toContain('English Readme');
    first.unmount();

    const second = render(
      <AppDetailModal
        app={app}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
      />,
    );
    await waitFor(() => {
      expect(hooks.getReadmeVariants).toHaveBeenCalledTimes(2);
      expect(second.container.querySelector('.readme-markdown-body')?.innerHTML).toContain('中文自述');
    });
  });

  it('bypasses cached variants and re-fetches after manual refresh completes', async () => {
    hooks.getReadmeVariants
      .mockResolvedValueOnce({
        variants: [{ lang: 'en-US', path: 'README.md', markdown: '# Old English' }],
      })
      .mockResolvedValueOnce({
        variants: [
          { lang: 'zh-CN', path: 'README.zh-CN.md', markdown: '# 刷新后的中文自述' },
          { lang: 'en-US', path: 'README.md', markdown: '# New English' },
        ],
      });

    const baseApp = { ...fixtureApp('# Old English'), id: 'superMC5657/yezi' };
    const view = render(
      <AppDetailModal
        app={baseApp}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
      />,
    );
    await waitFor(() => {
      expect(hooks.getReadmeVariants).toHaveBeenCalledTimes(1);
      expect(hooks.getReadmeVariants).toHaveBeenLastCalledWith('supermc5657/yezi', false);
    });

    // 刷新进行中不抢跑
    view.rerender(
      <AppDetailModal
        app={{ ...baseApp, isRefreshing: true }}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
      />,
    );
    expect(hooks.getReadmeVariants).toHaveBeenCalledTimes(1);

    // 刷新完成且 readmeRefreshSeq 递增：穿透旧缓存重拉
    view.rerender(
      <AppDetailModal
        app={{ ...baseApp, isRefreshing: false, readmeRefreshSeq: 1 }}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
      />,
    );
    await waitFor(() => {
      expect(hooks.getReadmeVariants).toHaveBeenCalledTimes(2);
      expect(hooks.getReadmeVariants).toHaveBeenLastCalledWith('supermc5657/yezi', true);
      expect(view.container.querySelector('.readme-markdown-body')?.innerHTML).toContain('刷新后的中文自述');
    });
  });

  it('does not bleed refreshSeq force-bypass across apps when switching in modal', async () => {
    hooks.getReadmeVariants.mockResolvedValue({
      variants: [{ lang: 'en-US', path: 'README.md', markdown: '# First' }],
    });
    const appA = { ...fixtureApp('# First'), id: 'owner/app-a', readmeRefreshSeq: 2 };
    const appB = {
      ...fixtureApp('# Second'),
      id: 'owner/app-b',
      readmeRefreshSeq: 1,
      readme_variants: [{ lang: 'en-US' as const, path: 'README.md', markdown: '# Second Preset' }],
    };
    const view = render(
      <AppDetailModal
        app={appA}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
      />,
    );
    await waitFor(() => {
      expect(hooks.getReadmeVariants).toHaveBeenCalledTimes(1);
    });

    view.rerender(
      <AppDetailModal
        app={appB as unknown as AppDetailViewModel}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
      />,
    );
    // appB 自带 readme_variants 且 refreshSeq 未在本 app 内递增：应直接复用 preset，不误触发强制重拉
    expect(hooks.getReadmeVariants).toHaveBeenCalledTimes(1);
    expect(view.container.querySelector('.readme-markdown-body')?.innerHTML).toContain('Second Preset');
  });
});


describe('ticket 17 Markdown and detail hot paths', () => {
  const a = 'https://fixture.invalid/image-a.png';
  const b = 'https://fixture.invalid/image-b.png';
  const payloadA = 'data:image/png;base64,iVBO';
  const payloadB = 'data:image/png;base64,iVBQ';

  it('keeps mounted README text, link, images and selection while independent batches settle', async () => {
    const held = new Map<string, (uri: string) => void>();
    vi.stubGlobal('__TAURI_INTERNALS__', { invoke: vi.fn() });
    hooks.fetchOrCacheAssetUrl.mockImplementation((url: string) =>
      new Promise<string>(resolve => held.set(url, resolve)),
    );
    const app = fixtureApp(`Select this line and [link](https://fixture.invalid/help).

![A](${a})

![B](${b})`);
    const view = render(<ReadmeSection app={app} displayDesc="" showSkeleton={false} />);
    const container = view.container.querySelector('.readme-markdown-body')!;
    const text = container.querySelector('p')!.firstChild!;
    const link = container.querySelector('a')!;
    const imageA = container.querySelector('img[alt="A"]')!;
    const imageB = container.querySelector('img[alt="B"]')!;
    expect(imageA.getAttribute('src')).toBe(ASSET_PLACEHOLDER_SRC);
    expect(imageB.getAttribute('src')).toBe(ASSET_PLACEHOLDER_SRC);
    const selection = window.getSelection()!;
    selection.setBaseAndExtent(text, 0, text, 6);
    const sameDocument = () => {
      expect(container.querySelector('p')!.firstChild).toBe(text);
      expect(container.querySelector('a')).toBe(link);
      expect(container.querySelector('img[alt="A"]')).toBe(imageA);
      expect(container.querySelector('img[alt="B"]')).toBe(imageB);
      expect(selection.anchorNode).toBe(text);
      expect(selection.focusNode).toBe(text);
      expect(selection.focusOffset).toBe(6);
      expect(selection.toString()).toBe('Select');
    };
    await act(async () => { held.get(a)!(payloadA); });
    sameDocument();
    expect(imageA.getAttribute('src')).toBe(payloadA);
    expect(imageB.getAttribute('src')).toBe(ASSET_PLACEHOLDER_SRC);
    view.rerender(<ReadmeSection app={{ ...app }} displayDesc="" showSkeleton={false} />);
    sameDocument();
    await act(async () => { held.get(b)!(payloadB); });
    sameDocument();
    expect(imageB.getAttribute('src')).toBe(payloadB);
  });

  it('discussion uses just the scrub and initial preparation passes, opening the original URL without DOM replacement', async () => {
    vi.stubGlobal('__TAURI_INTERNALS__', { invoke: vi.fn() });
    const parse = vi.spyOn(DOMParser.prototype, 'parseFromString');
    let reply!: (uri: string) => void;
    hooks.fetchOrCacheAssetUrl.mockImplementation(() => new Promise<string>(resolve => { reply = resolve; }));
    const view = render(<DiscussionMarkdown body={`Some text

![preview](${a})`} />);
    expect(parse).toHaveBeenCalledTimes(2);
    const image = view.container.querySelector('img')!;
    expect(image.getAttribute('src')).toBe(ASSET_PLACEHOLDER_SRC);
    fireEvent.click(image);
    expect(hooks.openUrl).toHaveBeenLastCalledWith(a);
    await act(async () => { reply(payloadA); });
    expect(view.container.querySelector('img')).toBe(image);
    expect(parse).toHaveBeenCalledTimes(2);
    expect(image.getAttribute('src')).toBe(payloadA);
    fireEvent.click(image);
    expect(hooks.openUrl).toHaveBeenCalledTimes(2);
    expect(hooks.openUrl).toHaveBeenLastCalledWith(a);
  });

  it('changelog patches the mounted image without replacing the accompanying paragraph', async () => {
    vi.stubGlobal('__TAURI_INTERNALS__', { invoke: vi.fn() });
    let reply!: (uri: string) => void;
    hooks.fetchOrCacheAssetUrl.mockImplementation(() => new Promise<string>(resolve => { reply = resolve; }));
    const update = { app_id: 'fixture/changelog', current_version: '1', latest_version: '2',
      changelog: `Release notes

![demo](${a})`, app_name: 'Fixture' };
    const view = render(<ChangelogDrawer update={update} />);
    const paragraph = view.container.querySelector('.readme-markdown-body p')!;
    const image = view.container.querySelector('img')!;
    expect(image.getAttribute('src')).toBe(ASSET_PLACEHOLDER_SRC);
    await act(async () => { reply(payloadA); });
    expect(view.container.querySelector('.readme-markdown-body p')).toBe(paragraph);
    expect(view.container.querySelector('img')).toBe(image);
    expect(image.getAttribute('src')).toBe(payloadA);
  });

  it('touches README cache hits and limits eighty applications to forty-eight variants', async () => {
    hooks.getReadmeVariants.mockResolvedValue({ variants: [] });
    const input = (i: number, preset = true) => ({
      appId: `fixture/cache${i}`, owner: 'fixture', repo: `cache${i}`, forgeHost: 'github.com', readmeMarkdown: '',
      readmeVariants: preset ? [{ lang: 'en-US', markdown: `Localized ${i}`, path: 'README.md' }] as ReadmeVariant[] : undefined,
    });
    const view = renderHook(props => useDetailReadme(props), { initialProps: input(0) });
    for (let i = 1; i < 80; i++) {
      view.rerender(input(i));
      if (i === 47) {
        view.rerender(input(0, false));
        expect(view.result.current.hasEnVariant).toBe(true);
      }
    }
    expect(hooks.getReadmeVariants).not.toHaveBeenCalled();
    view.rerender(input(0, false));
    expect(view.result.current.hasEnVariant).toBe(true);
    view.rerender(input(1, false));
    expect(hooks.getReadmeVariants).toHaveBeenLastCalledWith('fixture/cache1', false);
    let hits = 0;
    for (let i = 0; i < 80; i++) {
      const callsBefore = hooks.getReadmeVariants.mock.calls.length;
      view.rerender(input(i, false));
      if (hooks.getReadmeVariants.mock.calls.length === callsBefore) hits++;
    }
    expect(hits).toBe(48);
    await act(async () => {});
  });

  it('standalone byte frames update the button without rerendering detail choice or documentation', async () => {
    hooks.getReadmeVariants.mockResolvedValue({ variants: [] });
    renderModal('Download progress does not edit this document.');
    await waitFor(() => expect(hooks.onDownloadProgress).toHaveBeenCalledTimes(1));
    const [emit] = hooks.onDownloadProgress.mock.calls[0];
    const readme = document.querySelector('.readme-markdown-body p')!.firstChild;
    const keySerialization = vi.spyOn(JSON, 'stringify');
    for (const downloaded of [20, 40, 65]) {
      await act(async () => emit({
        task_id: 'testowner/testrepo', state: 'downloading', downloaded_bytes: downloaded,
        total_bytes: 100, speed_bytes_per_sec: 2,
      }));
      expect(screen.getByRole('progressbar').getAttribute('aria-valuenow')).toBe(String(downloaded));
      expect(document.querySelector('.readme-markdown-body p')!.firstChild).toBe(readme);
    }
    expect(keySerialization.mock.calls.filter(([value]) =>
      Array.isArray(value) && value[0] === 'testowner/testrepo')).toHaveLength(0);
  });
});

it('keeps Core wire order without rescoring native draws and retains an explicit asset choice', async () => {
  const sort = vi.spyOn(appHelper, 'sortAssetsByRelevance');
  const actions = { install: 'available', update: 'available', download: 'available', uninstall: 'available' } as const;
  const makeAsset = (name: string, kind: string, recommended = false): ReleaseAsset => ({
    name, kind, recommended, actions,
    upstream_id: '9007199254740993',
    size_bytes: 24 * 1024 ** 2,
    download_url: `https://assets.example.invalid/${name}`,
    os: 'all',
    arch: 'universal',
  });
  const first = makeAsset('z-tool-portable.tar.gz', 'portable_tarball');
  const chosen = makeAsset('a-tool-portable.zip', 'portable_zip', true);
  const sidecar = makeAsset('SHA256SUMS.txt', 'other');
  const snapshot = { ...fixtureApp('# Detail'), releases: [first, chosen, sidecar] };
  const draw = (app: AppDetailViewModel) => (
    <AppDetailModal app={app} platformLoading={false} isInstalled={false}
      onClose={() => {}} onInstall={async () => {}} onLaunch={() => {}} />
  );
  const view = render(draw(snapshot));
  fireEvent.click(screen.getByRole('button', { name: /资产|Assets/i }));
  const rows = () => Array.from(view.container.querySelectorAll<HTMLElement>('.asset-list-scroll .settings-row'));
  const names = () => rows().map(row => row.querySelector('span')?.textContent);
  const selected = () => rows().find(row => row.querySelector('.modal-tag-success'))?.querySelector('span')?.textContent;
  expect(names()).toEqual([first.name, chosen.name]);
  expect(selected()).toBe(chosen.name);
  fireEvent.click(rows()[0].querySelector('button')!);
  expect(selected()).toBe(first.name);
  for (let i = 0; i < 6; i++) view.rerender(draw({ ...snapshot, stars: i }));
  view.rerender(draw({ ...snapshot, releases: [chosen, first, sidecar] }));
  expect(names()).toEqual([chosen.name, first.name]);
  expect(selected()).toBe(first.name);
  expect(sort).not.toHaveBeenCalled();
  const beforeFallback = sort.mock.calls.length;
  const legacy = { ...snapshot, releases: [first, chosen].map(({ actions: _, ...asset }) => asset) };
  view.rerender(draw(legacy));
  expect(sort.mock.calls.length - beforeFallback).toBe(1);
  expect(names()).toEqual([chosen.name, first.name]);
  await waitFor(() => expect(hooks.onDownloadProgress).toHaveBeenCalled());
});
