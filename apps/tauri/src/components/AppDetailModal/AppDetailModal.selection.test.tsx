/** 测试应用详情弹窗文本划选样式契约、禁用链接拖拽、作者/外链防误触与完整 SHA-256 复制。 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import type { AppDetailViewModel } from '../../types';
import { AppDetailModal } from './index';
import { initBrowserLockdown } from '../../utils/browserLockdown';

const mocks = vi.hoisted(() => ({
  openUrl: vi.fn(async (_url: string) => true),
  variants: vi.fn<() => Promise<unknown>>(async () => []),
}));

vi.mock('../../services/api', () => {
  const tauriApi = new Proxy(
    {},
    {
      get(_t, prop: string) {
        if (prop === 'then') return undefined;
        if (prop === 'openUrl') return (url: string) => mocks.openUrl(url);
        if (prop === 'fetchStarredStatus') return async () => false;
        if (prop === 'restoreOrFetchIconCycle') return async () => null;
        if (prop === 'getReadmeVariants') return mocks.variants;
        if (prop === 'getSimilarApps') return async () => ({ items: [], target_alternatives: [] });
        if (prop.startsWith('on')) return async () => () => {};
        return async () => undefined;
      },
    },
  );
  return { tauriApi };
});

const here = path.dirname(fileURLToPath(import.meta.url));
const stylesDir = path.resolve(here, '../../styles');
const readCss = (name: string) => fs.readFileSync(path.join(stylesDir, name), 'utf8');

const FULL_SHA = 'ab'.repeat(32);

const FIXTURE_APP: AppDetailViewModel = {
  id: 'acme/demo-app',
  name: 'Demo App',
  owner: 'acme',
  repo: 'demo-app',
  icon: '',
  icon_bg: '#333333',
  description: 'Selectable app description',
  stars: 42,
  forks: 3,
  license: 'MIT',
  latest_version: 'v1.4.0',
  changelog: '',
  is_verified: false,
  readme_markdown: 'Visit [Project Docs](https://docs.example.dev) for details.\n\n```sh\necho hello\n```',
  releases: [
    {
      name: 'demo-app-1.4.0-x64.msi',
      download_url: 'https://github.com/acme/demo-app/releases/download/v1.4.0/demo-app-1.4.0-x64.msi',
      size_bytes: 1024 * 1024,
      sha256: FULL_SHA,
      os: 'windows',
      arch: 'x86_64',
      kind: 'msi',
    },
    {
      name: 'demo-app-1.4.0-x64.zip',
      download_url: 'https://github.com/acme/demo-app/releases/download/v1.4.0/demo-app-1.4.0-x64.zip',
      size_bytes: 900 * 1024,
      os: 'windows',
      arch: 'x86_64',
      kind: 'zip',
    },
  ],
  category: 'dev',
  category_name: '开发工具',
  forge: 'github',
  forge_host: 'github.com',
  homepage: 'https://demo.example.dev',
  platforms: ['windows'],
  isLoading: false,
};

function detail(app = FIXTURE_APP, onOpenDeveloperProfile = vi.fn()) {
  return (
    <AppDetailModal
      app={app}
      isInstalled={false}
      platformLoading={false}
      onClose={() => {}}
      onInstall={async () => {}}
      onLaunch={() => {}}
      onOpenDeveloperProfile={onOpenDeveloperProfile}
    />
  );
}

function selectText(node: Node) {
  const selection = window.getSelection()!;
  const range = document.createRange();
  range.selectNodeContents(node);
  selection.removeAllRanges();
  selection.addRange(range);
  return selection.toString();
}

describe('AppDetailModal self-managed program', () => {
  it('can only be started: no uninstall, and picking a file does not turn into an update', () => {
    // The fixture only ships Windows packages. Keep host compatibility fixed as management changes.
    const host = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (Windows NT 10.0; Win64; x64)');
    onTestFinished(() => { host.mockRestore(); });
    const onUpdateAsset = vi.fn(async () => {});
    const view = (isSelfManaged: boolean) => (
      <AppDetailModal
        app={FIXTURE_APP}
        isInstalled
        isManaged
        isSelfManaged={isSelfManaged}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onUpdateAsset={onUpdateAsset}
        onPreviewUninstall={() => {}}
        onLaunch={() => {}}
      />
    );
    const { rerender, container } = render(view(false));
    fireEvent.click(container.querySelector('.install-action-buttons button')!);
    fireEvent.click(container.querySelector('.asset-list-scroll .settings-row button')!);
    expect(screen.getByRole('button', { name: '更新所选包' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '卸载' })).toBeTruthy();

    rerender(view(true));
    expect(screen.queryByRole('button', { name: '更新所选包' })).toBeNull();
    expect(screen.queryByRole('button', { name: '卸载' })).toBeNull();
    expect(screen.getByRole('button', { name: '启动' })).toBeTruthy();
    expect(screen.getByText('由它自己更新，YeZi 只读取版本')).toBeTruthy();
  });
});

afterEach(() => {
  window.getSelection()?.removeAllRanges();
  cleanup();
  vi.clearAllMocks();
});

describe('AppDetailModal text selection', () => {
  it('enables user-select: text and disables link drag strictly inside AppDetailModal', () => {
    const modalCss = readCss('components-modal.css');
    expect(modalCss).toMatch(
      /\.app-detail-modal\s+\.modal-header-info[\s\S]*?\.app-detail-modal\s+\.modal-owner-btn[\s\S]*?\.app-detail-modal\s+\.install-action-left[\s\S]*?\.app-detail-modal\s+\.settings-group-title[\s\S]*?\.app-detail-modal\s+\.asset-list-scroll[\s\S]*?\.app-detail-modal\s+\.readme-preview\s*\{[^}]*user-select:\s*text;/,
    );
    expect(modalCss).toMatch(/\.app-detail-modal\s+a\s*\{[^}]*-webkit-user-drag:\s*none;/);
    expect(modalCss).toMatch(/\.app-detail-modal\s+\.modal-link-arrow[\s\S]*?user-select:\s*none;/);

    // 不向全局 .readme-markdown-body 泄露（仅应用详情弹窗作用域内生效）
    const readmeCss = readCss('components-readme.css');
    expect(readmeCss).not.toMatch(/\.readme-markdown-body\s*\{[^}]*user-select:\s*text;/);
  });

  it('guards owner/link clicks during selection, disables anchor drag, and exposes full SHA-256', () => {
    const onOpenDeveloperProfile = vi.fn();
    const { container } = render(detail(FIXTURE_APP, onOpenDeveloperProfile));

    const dialog = container.querySelector('.detail-modal.app-detail-modal');
    expect(dialog).toBeTruthy();

    const sel = window.getSelection();

    // 1. 拖选开发者按钮文字时不误打开开发者资料页
    const ownerBtn = container.querySelector('.modal-app-repo button.modal-owner-btn') as HTMLButtonElement;
    expect(ownerBtn).toBeTruthy();
    selectText(ownerBtn);
    fireEvent.click(ownerBtn, { detail: 1 });
    expect(onOpenDeveloperProfile).not.toHaveBeenCalled();

    sel?.removeAllRanges();
    fireEvent.click(ownerBtn);
    expect(onOpenDeveloperProfile).toHaveBeenCalledWith('acme');

    // 2. 仓库链接禁用原生拖拽、箭头独立不可选，且拖选文字时不误触外链
    const repoLink = container.querySelector('.modal-app-repo a.modal-meta-link') as HTMLAnchorElement;
    expect(repoLink).toBeTruthy();
    expect(repoLink.getAttribute('draggable')).toBe('false');
    expect(repoLink.querySelector('.modal-link-arrow')?.textContent).toContain('↗');

    selectText(repoLink);
    fireEvent.click(repoLink, { detail: 1 });
    expect(mocks.openUrl).not.toHaveBeenCalled();

    sel?.removeAllRanges();
    fireEvent.click(repoLink);
    expect(mocks.openUrl).toHaveBeenCalledWith('https://github.com/acme/demo-app');
    mocks.openUrl.mockClear();

    // 3. 主页链接同样禁用原生拖拽
    const homepageLink = screen.getByTestId('detail-homepage-link') as HTMLAnchorElement;
    expect(homepageLink.getAttribute('draggable')).toBe('false');

    // 4. README 链接禁用原生拖拽且拖选文字时不触发外部跳转
    const readmeLink = screen.getByRole('link', { name: 'Project Docs' }) as HTMLAnchorElement;
    expect(readmeLink.getAttribute('draggable')).toBe('false');
    selectText(readmeLink);
    fireEvent.click(readmeLink, { detail: 1 });
    expect(mocks.openUrl).not.toHaveBeenCalled();

    sel?.removeAllRanges();
    fireEvent.click(readmeLink);
    expect(mocks.openUrl).toHaveBeenCalledWith('https://docs.example.dev');

    // 5. 展开构建资产抽屉后保留完整 64 位 SHA-256 供复制
    const assetsBtn = container.querySelector('.install-action-buttons button') as HTMLButtonElement | null;
    expect(assetsBtn).toBeTruthy();
    fireEvent.click(assetsBtn!);
    const shaChip = container.querySelector('.asset-list-scroll .trust-hash');
    expect(shaChip?.textContent).toContain(FULL_SHA);
  });

  it('selects the current README after a delayed response and exposes a selectable load error', async () => {
    let resolve!: (result: unknown) => void;
    mocks.variants.mockReturnValueOnce(new Promise(done => { resolve = done; }));
    const app = { ...FIXTURE_APP, id: 'acme/delayed' };
    const view = render(detail(app));
    expect(selectText(screen.getByText('Project Docs'))).toBe('Project Docs');
    resolve([{ lang: 'en-US', path: 'README.md', markdown: 'Refreshed contents' }]);
    const refreshed = await screen.findByText('Refreshed contents');
    expect(window.getSelection()?.toString()).not.toContain('Project Docs');
    expect(selectText(refreshed)).toBe('Refreshed contents');
    view.rerender(detail({ ...app, loadError: 'offline fixture' }));
    const error = screen.getByText(/offline fixture/);
    expect(error.closest('.readme-preview')).toBeTruthy();
    expect(selectText(error)).toContain('offline fixture');
  });

  it('extends a selection from a link when WebKit supplies carets but no native range', () => {
    const { container } = render(detail());
    const label = container.querySelector('.modal-meta-link span')!;
    const text = label.firstChild!;
    const original = Object.getOwnPropertyDescriptor(document, 'caretRangeFromPoint');
    Object.defineProperty(document, 'caretRangeFromPoint', {
      configurable: true,
      value(x: number) {
        const range = document.createRange();
        range.setStart(text, x / 10);
        range.collapse(true);
        return range;
      },
    });
    try {
      fireEvent.mouseDown(label, { clientX: 80, buttons: 1 });
      fireEvent.mouseMove(label, { clientX: 50, buttons: 1 });
      expect(window.getSelection()?.toString()).toBe('app');
      expect(fireEvent.dragStart(label)).toBe(false);
      fireEvent.mouseUp(label, { clientX: 0 });
      fireEvent.click(label, { detail: 1 });
      expect(window.getSelection()?.toString()).toBe('demo-app');
      expect(mocks.openUrl).not.toHaveBeenCalled();
    } finally {
      if (original) Object.defineProperty(document, 'caretRangeFromPoint', original);
      else Reflect.deleteProperty(document, 'caretRangeFromPoint');
    }
  });

  it('blocks drags even without a native range, before document capture, only inside the panel', () => {
    const forwarded = vi.fn();
    initBrowserLockdown(forwarded);
    const openOwner = vi.fn();
    const { container } = render(detail(FIXTURE_APP, openOwner));
    const repo = container.querySelector('.modal-meta-link')!;
    const owner = container.querySelector('.modal-owner-btn')!;
    const readme = screen.getByRole('link', { name: 'Project Docs' });
    for (const target of [owner, repo, readme]) {
      fireEvent.mouseDown(target, { clientX: 10, buttons: 1 });
      fireEvent.mouseMove(target, { clientX: 30, buttons: 1 });
      fireEvent.mouseUp(target, { clientX: 10 });
      fireEvent.click(target, { detail: 1, clientX: 10 });
    }
    expect(openOwner).not.toHaveBeenCalled();
    expect(forwarded).not.toHaveBeenCalled();
    fireEvent.mouseDown(repo);
    fireEvent.mouseUp(repo);
    selectText(repo);
    fireEvent.click(repo, { detail: 1 });
    expect(forwarded).not.toHaveBeenCalled();
    fireEvent.mouseDown(repo, { detail: 1 });
    fireEvent.mouseUp(repo);
    fireEvent.click(repo, { detail: 1 });
    expect(forwarded).toHaveBeenCalledOnce();
    const outside = document.createElement('a');
    outside.href = 'https://example.org';
    outside.textContent = 'Other page';
    document.body.appendChild(outside);
    try {
      selectText(outside);
      fireEvent.click(outside);
      expect(forwarded).toHaveBeenCalledWith('https://example.org');
    } finally {
      outside.remove();
    }
  });
});

it('discards the explicit selection and refreshes on a changed release', async () => {
  const host = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (Windows NT 10.0; Win64; x64)');
  onTestFinished(() => host.mockRestore());
  const onRefresh = vi.fn(async () => {});
  const onUpdateAsset = vi.fn().mockRejectedValue({ kind: 'release_changed' });
  const { container } = render(<AppDetailModal app={FIXTURE_APP} isInstalled isManaged
    platformLoading={false} onClose={() => {}} onInstall={async () => {}}
    onUpdateAsset={onUpdateAsset} onRefresh={onRefresh} onLaunch={() => {}} />);
  fireEvent.click(container.querySelector('.install-action-buttons button')!);
  fireEvent.click(container.querySelector('.asset-list-scroll .settings-row button')!);
  fireEvent.click(screen.getByRole('button', { name: '更新所选包' }));
  await waitFor(() => expect(onRefresh).toHaveBeenCalledWith(FIXTURE_APP.id));
  expect(screen.queryByRole('button', { name: '更新所选包' })).toBeNull();
});

it('keeps stale asset names visible without selection or direct download', () => {
  const app = {
    ...FIXTURE_APP,
    is_stale: true,
    release: { repo: 'acme/builds', status: 'unavailable' as const },
    releases: FIXTURE_APP.releases.map(asset => ({ ...asset, download_url: '' })),
  };
  const { container } = render(<AppDetailModal app={app} isInstalled={false} isManaged={false}
    platformLoading={false} onClose={() => {}} onInstall={async () => {}} onLaunch={() => {}} />);
  fireEvent.click(container.querySelector('.install-action-buttons button')!);
  expect(screen.getByText(app.releases[0].name)).toBeTruthy();
  const buttons = container.querySelectorAll<HTMLButtonElement>('.asset-list-scroll button');
  expect(buttons).toHaveLength(app.releases.length);
  for (const button of buttons) expect(button.disabled).toBe(true);
  expect(container.querySelector('.asset-list-scroll a')).toBeNull();
});

it.each(['cumora', 'rustdesk'])('split integration dispatches the displayed %s default without forcing a manual selector', async repo => {
  const host = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (Windows NT 10.0; Win64; x64)');
  onTestFinished(() => host.mockRestore());
  const root = process.env.YEZI_052_FIXTURE_DIR;
  const asset = FIXTURE_APP.releases[0];
  const target = { app_id: FIXTURE_APP.id, repo: 'acme/builds', id: 'R1', tag: 'v1.4.0', default_asset: asset.name, assets: { [asset.name]: 'token' } };
  const app: AppDetailViewModel = root
    ? JSON.parse(fs.readFileSync(path.join(root, repo + '.detail.json'), 'utf8'))
    : { ...FIXTURE_APP, release_target: target, release: { id: 'R1', repo: target.repo, status: 'available' } };
  const onInstall = vi.fn(async (..._args: unknown[]) => {});
  const onRefresh = vi.fn(async () => {});
  const {container} = render(<AppDetailModal app={app} isInstalled={false} isManaged={false}
    platformLoading={false} onClose={() => {}} onInstall={onInstall} onLaunch={() => {}} onRefresh={onRefresh} />);
  const button = container.querySelector<HTMLButtonElement>('.install-action-buttons button')!;
  const buttons = [...container.querySelectorAll<HTMLButtonElement>('.install-action-buttons button')];
  const install = buttons.find(b => b.textContent?.includes('安装')) ?? button;
  fireEvent.click(install);
  await waitFor(() => expect(onInstall).toHaveBeenCalledExactlyOnceWith(app.id, undefined, undefined, undefined, undefined, app.release_target));
  if (root) fs.writeFileSync(path.join(root, repo + '.tauri.json'), JSON.stringify(onInstall.mock.calls[0][5]));
});

it('drops a selected package when its token changes under the same repository, tag and file name', async () => {
  const host = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (Windows NT 10.0; Win64; x64)');
  onTestFinished(() => host.mockRestore());
  const update = vi.fn();
  const view = (token: string) => <AppDetailModal app={{
    ...FIXTURE_APP, release: {repo: 'other/builds', id: 'R1', status:'available'},
    release_target: {app_id: FIXTURE_APP.id, repo:'other/builds', id:'R1', tag:'v1.4.0', assets:{ [FIXTURE_APP.releases[1].name]:token }},
  }} isInstalled isManaged platformLoading={false} onClose={() => {}} onInstall={async () => {}}
    onUpdateAsset={update} onLaunch={() => {}} />;
  const {container, rerender} = render(view('old'));
  fireEvent.click(container.querySelector('.install-action-buttons button')!);
  fireEvent.click(container.querySelector('.asset-list-scroll .settings-row button')!);
  expect(screen.getByRole('button', { name: '更新所选包' })).toBeTruthy();
  rerender(view('new'));
  expect(screen.queryByRole('button', { name: '更新所选包' })).toBeNull();
  expect(update).not.toHaveBeenCalled();
});

it('does not dispatch quick installation from a stale unbound GitHub detail', () => {
  const onInstall = vi.fn();
  const { container } = render(<AppDetailModal app={{...FIXTURE_APP, is_stale:true}}
    isInstalled={false} isManaged={false} platformLoading={false} onClose={() => {}}
    onInstall={onInstall} onLaunch={() => {}} />);
  for (const button of container.querySelectorAll('.install-action-buttons button')) fireEvent.click(button);
  expect(onInstall).not.toHaveBeenCalled();
});

it.each([
  ['unavailable', '暂时无法获取发布信息'],
  ['empty', '暂无可用发布版本'],
  ['no_match', '该版本暂无适用于当前设备的安装包'],
] as const)('distinguishes %s without enabling installation', (status, message) => {
  const app = { ...FIXTURE_APP, latest_version: status === 'no_match' ? 'latest' : '', releases: [],
    release: { repo: 'other/builds', status } };
  const onInstall = vi.fn();
  const { container } = render(<AppDetailModal app={app} isInstalled={false} isManaged={false}
    platformLoading={false} onClose={() => {}} onInstall={onInstall} onLaunch={() => {}} onRefresh={vi.fn()} />);
  expect(container.textContent).toContain(message);
  expect(Boolean(screen.queryByText('重试'))).toBe(status === 'unavailable');
  expect(container.querySelector('.install-action-buttons button:enabled')).toBeNull();
  expect(onInstall).not.toHaveBeenCalled();
});
