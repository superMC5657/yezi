import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import type { AppSummary } from '../types';
import { tauriApi } from '../services/api';
import { handleBuildCollectionDeepLink as build } from '../demo/handlers/collection';
import i18n from '../i18n';
import { CollectionShareModal } from './CollectionShareModal';
import {
  COLLECTION_DEFAULT_PRESELECT,
  COLLECTION_MAX_APPS,
  parseCollectionDeepLink,
} from '../utils/collectionShare';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

function makeCandidate(i: number, prefix = 'owner'): AppSummary {
  return {
    id: `${prefix}${i}/repo${i}`,
    name: `App ${i}`,
    owner: `${prefix}${i}`,
    repo: `repo${i}`,
    icon: '',
    icon_bg: '#333333',
    description: `Description ${i}`,
    stars: 50 + i,
    forks: 5,
    license: 'MIT',
    latest_version: 'v1.0.0',
    category: 'tools',
    category_name: '效率工具',
    is_verified: true,
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: ['windows'],
  };
}

let writeTextMock = vi.fn<(text: string) => Promise<void>>();

beforeEach(async () => {
  vi.spyOn(tauriApi, 'buildCollectionDeepLink').mockImplementation(async (input) => build(input));
  await i18n.changeLanguage('zh-CN');
  writeTextMock = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, 'clipboard', {
    value: { writeText: writeTextMock },
    configurable: true,
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('CollectionShareModal', () => {
  it('keeps a newer failure when a superseded clipboard request rejects', async () => {
    let fail!: () => void;
    writeTextMock
      .mockImplementationOnce(() => new Promise((_, reject) => { fail = () => reject(new Error('late')); }))
      .mockRejectedValueOnce(new Error('denied'));
    render(<CollectionShareModal apps={[makeCandidate(1)]} onClose={() => {}} />);
    const button = screen.getByTestId('collection-copy-deeplink') as HTMLButtonElement;
    await waitFor(() => expect(button.disabled).toBe(false));
    fireEvent.click(button);
    fireEvent.click(screen.getByTestId('collection-copy-markdown'));
    await screen.findByRole('alert');
    await act(async () => { fail(); });
    expect(screen.getByRole('alert').textContent).toBe(i18n.t('common.copy_failed'));
    fireEvent.change(screen.getByLabelText('合集名称'), { target: { value: 'New' } });
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('limits both inputs by Unicode code points, not UTF-16 units', async () => {
    render(<CollectionShareModal apps={[makeCandidate(1)]} onClose={() => {}} />);
    for (const [name, max] of [['合集名称', 60], ['一句话备注（可选）', 140]] as const) {
      const input = screen.getByLabelText(name) as HTMLInputElement;
      expect(input.hasAttribute('maxlength')).toBe(false);
      for (const n of [31, max, max + 1]) {
        fireEvent.change(input, { target: { value: '😀'.repeat(n) } });
        expect(input.value).toBe('😀'.repeat(Math.min(n, max)));
      }
    }
    await screen.findByTestId('collection-length-warning');
  });

  it('keeps the current link through late replies and the exact byte boundary', async () => {
    const title = '😀'.repeat(60);
    const app = makeCandidate(1);
    const input = { title, appIds: [app.id], note: '中' };
    const remaining = 2048 - build(input).length;
    const note = '中' + '😀'.repeat(Math.floor(remaining / 12)) + 'x'.repeat(remaining % 12);
    const current = build({ ...input, note });
    expect(current.length).toBe(2048);
    expect(build({ ...input, note: note + 'x' }).length).toBe(2049);

    let finish!: () => void;
    vi.mocked(tauriApi.buildCollectionDeepLink).mockImplementationOnce(
      (args) => new Promise((resolve) => { finish = () => resolve(build(args)); }),
    );
    render(<CollectionShareModal apps={[app]} defaultTitle={title} onClose={() => {}} />);
    const copy = screen.getByTestId('collection-copy-deeplink') as HTMLButtonElement;
    const field = screen.getByLabelText('一句话备注（可选）');
    expect(copy.disabled).toBe(true);
    fireEvent.change(field, { target: { value: note } });
    await waitFor(() => expect(copy.disabled).toBe(false));
    await act(async () => finish());
    expect(screen.getByTestId('collection-deeplink-preview').textContent).toBe(current.url);
    fireEvent.click(copy);
    await waitFor(() => expect(writeTextMock).toHaveBeenCalledWith(current.url));
    fireEvent.change(field, { target: { value: note + 'x' } });
    expect(copy.disabled).toBe(true);
    await waitFor(() => expect(screen.getByTestId('collection-length-warning').classList.contains('is-exceeded')).toBe(true));
    expect(copy.disabled).toBe(true);
  });

  it('copies Markdown only after the current link settles, ignoring an older reply', async () => {
    const app = makeCandidate(1);
    render(<CollectionShareModal apps={[app]} defaultTitle="Original" onClose={() => {}} />);
    await screen.findByText(/title=Original/);

    const complete: Array<() => void> = [];
    vi.mocked(tauriApi.buildCollectionDeepLink).mockImplementation(
      (args) => new Promise((resolve) => { complete.push(() => resolve(build(args))); }),
    );
    const field = screen.getByLabelText('合集名称');
    const copy = screen.getByTestId('collection-copy-markdown') as HTMLButtonElement;
    fireEvent.change(field, { target: { value: 'Older' } });
    fireEvent.change(field, { target: { value: 'Current' } });
    fireEvent.click(copy);
    expect(writeTextMock).not.toHaveBeenCalled();
    expect(copy.disabled).toBe(true);

    await act(async () => complete[0]());
    fireEvent.click(copy);
    expect(writeTextMock).not.toHaveBeenCalled();
    expect(copy.disabled).toBe(true);

    await act(async () => complete[1]());
    expect(copy.disabled).toBe(false);
    fireEvent.click(copy);
    await screen.findByRole('button', { name: '已复制' });
    expect(writeTextMock).toHaveBeenCalledTimes(1);
    expect(writeTextMock.mock.calls[0][0]).toContain('# Current');
    expect(writeTextMock.mock.calls[0][0]).toContain('title=Current');
    expect(writeTextMock.mock.calls[0][0]).not.toMatch(/title=(Original|Older)/);
  });

  it('fails closed on a rejected build without showing copy success', async () => {
    vi.mocked(tauriApi.buildCollectionDeepLink).mockRejectedValueOnce(new Error('IPC'));
    render(<CollectionShareModal apps={[makeCandidate(1)]} onClose={() => {}} />);
    await screen.findByText(/无法生成合集深链/);
    expect((screen.getByTestId('collection-copy-deeplink') as HTMLButtonElement).disabled).toBe(true);
    const copy = screen.getByTestId('collection-copy-markdown') as HTMLButtonElement;
    expect(copy.disabled).toBe(true);
    fireEvent.click(copy);
    expect(writeTextMock).not.toHaveBeenCalled();
    expect(screen.queryByRole('button', { name: '已复制' })).toBeNull();
  });

  it('permits Markdown after a successful empty link result for an invalid selection', async () => {
    render(<CollectionShareModal apps={[{ ...makeCandidate(1), id: 'invalid' }]} onClose={() => {}} />);
    const copy = screen.getByTestId('collection-copy-markdown') as HTMLButtonElement;
    await waitFor(() => expect(copy.disabled).toBe(false));
    expect((screen.getByTestId('collection-copy-deeplink') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(copy);
    await screen.findByRole('button', { name: '已复制' });
    expect(writeTextMock.mock.calls[0][0]).not.toContain('yezi://collection');
  });

  it('preselects first 15 apps and enforces the 30-app limit', async () => {
    const apps = Array.from({ length: 34 }, (_, i) => makeCandidate(i));
    render(<CollectionShareModal apps={apps} defaultTitle="我的装机" onClose={() => {}} />);

    // 默认预选 15 款
    const pickerHeader = screen.getByText('已选应用').parentElement;
    expect(pickerHeader?.querySelector('.count-badge')?.textContent).toBe(
      String(COLLECTION_DEFAULT_PRESELECT),
    );

    // 点「全选前 30 款」选中前 30 款，剩余 4 款复选框禁用
    fireEvent.click(screen.getByRole('button', { name: `全选前 ${COLLECTION_MAX_APPS} 款` }));
    expect(pickerHeader?.querySelector('.count-badge')?.textContent).toBe(
      String(COLLECTION_MAX_APPS),
    );
    expect(screen.getByText(`已达单次分享上限 ${COLLECTION_MAX_APPS} 款`)).toBeTruthy();
    const lastBox = screen.getByRole('checkbox', { name: 'App 33' }) as HTMLInputElement;
    expect(lastBox.checked).toBe(false);
    expect(lastBox.disabled).toBe(true);
    await waitFor(() =>
      expect(screen.getByTestId('collection-deeplink-preview').textContent).toContain('owner29/repo29'),
    );
  });

  it('filters candidates, updates preview, and copies deep link and Markdown', async () => {
    const apps = [makeCandidate(1), makeCandidate(2), makeCandidate(3)];
    render(<CollectionShareModal apps={apps} defaultTitle="Rust 装机" onClose={() => {}} />);

    fireEvent.change(screen.getByLabelText('一句话备注（可选）'), {
      target: { value: '开箱即用' },
    });

    // 搜索过滤并取消勾选 App 2
    fireEvent.change(screen.getByPlaceholderText('筛选应用名称或仓库...'), {
      target: { value: 'App 2' },
    });
    expect(screen.queryByRole('checkbox', { name: 'App 1' })).toBeNull();
    fireEvent.click(screen.getByRole('checkbox', { name: 'App 2' }));
    fireEvent.change(screen.getByPlaceholderText('筛选应用名称或仓库...'), {
      target: { value: '' },
    });

    await waitFor(() => expect(screen.getByTestId('collection-deeplink-preview').textContent).toContain('owner3/repo3'));
    const preview = screen.getByTestId('collection-deeplink-preview').textContent ?? '';
    expect(preview).toContain('yezi://collection?ids=owner1/repo1,owner3/repo3');
    expect(preview).toContain(`title=${encodeURIComponent('Rust 装机')}`);
    expect(preview).toContain(`note=${encodeURIComponent('开箱即用')}`);
    expect(parseCollectionDeepLink(preview)).toEqual({
      title: 'Rust 装机',
      note: '开箱即用',
      app_ids: ['owner1/repo1', 'owner3/repo3'],
    });

    fireEvent.click(screen.getByTestId('collection-copy-deeplink'));
    await waitFor(() => {
      expect(writeTextMock).toHaveBeenCalledWith(preview);
    });
    expect(await screen.findByRole('button', { name: '已复制' })).toBe(screen.getByTestId('collection-copy-deeplink'));

    fireEvent.click(screen.getByTestId('collection-copy-markdown'));
    await waitFor(() => {
      expect(writeTextMock).toHaveBeenCalledTimes(2);
    });
    const copiedMd = writeTextMock.mock.calls[1][0];
    expect(copiedMd).toContain('# Rust 装机');
    expect(copiedMd).toContain('> 开箱即用');
    expect(copiedMd).toContain('owner1/repo1');
    expect(copiedMd).not.toContain('owner2/repo2');
  });

  it('warns and disables deep link copy when URL exceeds 2048 bytes', async () => {
    const apps = Array.from({ length: 30 }, (_, i) =>
      makeCandidate(i, 'very-long-organization-prefix-segment-'),
    );
    render(<CollectionShareModal apps={apps} defaultTitle={'标题'.repeat(20)} onClose={() => {}} />);

    fireEvent.change(screen.getByLabelText('一句话备注（可选）'), {
      target: { value: '超长备注说明'.repeat(20) },
    });

    expect((await screen.findByTestId('collection-length-warning')).textContent).toContain('2048');
    const copyDeepLinkBtn = screen.getByTestId('collection-copy-deeplink') as HTMLButtonElement;
    expect(copyDeepLinkBtn.disabled).toBe(true);
    // Markdown 清单仍可复制，但不再嵌入超过 2048 字节上限的无效深链
    const copyMdBtn = screen.getByTestId('collection-copy-markdown') as HTMLButtonElement;
    expect(copyMdBtn.disabled).toBe(false);
    fireEvent.click(copyMdBtn);
    await waitFor(() => {
      expect(writeTextMock).toHaveBeenCalledTimes(1);
    });
    const copiedMd = writeTextMock.mock.calls[0][0];
    expect(copiedMd).toContain('| App 0 |');
    expect(copiedMd).not.toContain('yezi://collection');
  });
});
