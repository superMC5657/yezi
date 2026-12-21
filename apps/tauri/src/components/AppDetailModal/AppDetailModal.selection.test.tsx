/** 测试应用详情弹窗文本划选样式契约、禁用链接拖拽、作者/外链防误触与完整 SHA-256 复制。 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import type { AppDetailViewModel } from '../../types';
import { AppDetailModal } from './index';

const mocks = vi.hoisted(() => ({
  openUrl: vi.fn(async (_url: string) => true),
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
        if (prop === 'getReadmeVariants') return async () => [];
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
    const { container } = render(
      <AppDetailModal
        app={FIXTURE_APP}
        isInstalled={false}
        platformLoading={false}
        onClose={() => {}}
        onInstall={async () => {}}
        onLaunch={() => {}}
        onOpenDeveloperProfile={onOpenDeveloperProfile}
      />,
    );

    const dialog = container.querySelector('.detail-modal.app-detail-modal');
    expect(dialog).toBeTruthy();

    const sel = window.getSelection();

    // 1. 拖选开发者按钮文字时不误打开开发者资料页
    const ownerBtn = container.querySelector('.modal-app-repo button.modal-owner-btn') as HTMLButtonElement;
    expect(ownerBtn).toBeTruthy();
    const ownerRange = document.createRange();
    ownerRange.selectNodeContents(ownerBtn);
    sel?.removeAllRanges();
    sel?.addRange(ownerRange);

    fireEvent.click(ownerBtn);
    expect(onOpenDeveloperProfile).not.toHaveBeenCalled();

    sel?.removeAllRanges();
    fireEvent.click(ownerBtn);
    expect(onOpenDeveloperProfile).toHaveBeenCalledWith('acme');

    // 2. 仓库链接禁用原生拖拽、箭头独立不可选，且拖选文字时不误触外链
    const repoLink = container.querySelector('.modal-app-repo a.modal-meta-link') as HTMLAnchorElement;
    expect(repoLink).toBeTruthy();
    expect(repoLink.getAttribute('draggable')).toBe('false');
    expect(repoLink.querySelector('.modal-link-arrow')?.textContent).toContain('↗');

    const repoRange = document.createRange();
    repoRange.selectNodeContents(repoLink);
    sel?.removeAllRanges();
    sel?.addRange(repoRange);

    fireEvent.click(repoLink);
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
    const readmeRange = document.createRange();
    readmeRange.selectNodeContents(readmeLink);
    sel?.removeAllRanges();
    sel?.addRange(readmeRange);

    fireEvent.click(readmeLink);
    expect(mocks.openUrl).not.toHaveBeenCalled();

    sel?.removeAllRanges();
    fireEvent.click(readmeLink);
    expect(mocks.openUrl).toHaveBeenCalledWith('https://docs.example.dev');

    // 5. 展开构建资产抽屉后保留完整 64 位 SHA-256 供复制（不再截断成 10 位）
    const assetsBtn = container.querySelector('.install-action-buttons button') as HTMLButtonElement | null;
    expect(assetsBtn).toBeTruthy();
    fireEvent.click(assetsBtn!);
    const shaChip = container.querySelector('.asset-list-scroll .trust-hash');
    expect(shaChip?.textContent).toContain(FULL_SHA);
  });
});
