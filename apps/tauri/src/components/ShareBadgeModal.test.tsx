import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import i18n from '../i18n';
import { ModalShell } from './ModalShell';
import { ShareBadgeModal } from './ShareBadgeModal';
import { DEFAULT_SHARE_LANDING_URL } from '../utils/shareBadge';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

const clipboardMock = vi.hoisted(() => ({
  copyTextToClipboard: vi.fn(async () => true),
}));

const apiMock = vi.hoisted(() => ({
  fetchOrCacheAssetUrl: vi.fn(),
}));

vi.mock('../services/api', () => ({
  tauriApi: apiMock,
}));

vi.mock('../utils/appHelper', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../utils/appHelper')>();
  return {
    ...actual,
    copyTextToClipboard: clipboardMock.copyTextToClipboard,
  };
});

beforeEach(async () => {
  vi.clearAllMocks();
  delete (window as unknown as Record<string, unknown>)['__TAURI_INTERNALS__'];
  await i18n.changeLanguage('zh-CN');
});

afterEach(() => {
  delete (window as unknown as Record<string, unknown>)['__TAURI_INTERNALS__'];
  cleanup();
});

describe('ShareBadgeModal', () => {
  it.each([false, true])('keeps a newer failure after a delayed copy returns %s', async (older) => {
    let finish!: (ok: boolean) => void;
    clipboardMock.copyTextToClipboard
      .mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
      .mockResolvedValueOnce(false);
    render(<ShareBadgeModal id="acme/tool" name="Tool" kind="launchpad" onClose={vi.fn()} />);
    fireEvent.click(screen.getByTestId('share-copy-deeplink'));
    fireEvent.click(screen.getByTestId('share-copy-markdown'));
    await screen.findByRole('alert');
    await act(async () => { finish(older); });
    expect(screen.getByRole('alert').textContent).toBe(i18n.t('common.copy_failed'));
    fireEvent.click(screen.getByTestId('share-copy-html'));
    await screen.findByRole('button', { name: '已复制' });
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('toggles monochrome dark/light style and copies deep link, Markdown, and HTML snippets', async () => {
    render(
      <ShareBadgeModal
        id="acme/hyper-term"
        name="HyperTerm"
        kind="launchpad"
        layer="base"
        onClose={vi.fn()}
      />,
    );

    expect(screen.getByTestId('share-code-deeplink').textContent).toBe('yezi://launchpad/acme/hyper-term');
    expect(screen.getByTestId('share-code-markdown').textContent).toContain('YeZi-acme%2Fhyper--term-111111');
    expect(screen.getByTestId('share-code-markdown').textContent).toContain(`](${DEFAULT_SHARE_LANDING_URL})`);
    expect(screen.getByTestId('share-code-html').textContent).toContain(`<a href="${DEFAULT_SHARE_LANDING_URL}">`);

    // Preview shows only the real shields.io badge
    expect(screen.getByTestId('share-badge-preview-img').getAttribute('src')).toContain('-111111?');
    expect(screen.queryByTestId('share-badge-preview-pill')).toBeNull();

    // Switch to light monochrome style (#f4f4f5)
    fireEvent.click(screen.getByRole('tab', { name: '浅色 #f4f4f5' }));
    expect(screen.getByTestId('share-badge-preview-img').getAttribute('src')).toContain('-f4f4f5?');
    expect(screen.getByTestId('share-code-markdown').textContent).toContain('YeZi-acme%2Fhyper--term-f4f4f5');

    // Real badge fails to load (e.g. offline) → local fallback replaces it
    fireEvent.error(screen.getByTestId('share-badge-preview-img'));
    expect(screen.queryByTestId('share-badge-preview-img')).toBeNull();
    expect(screen.getByTestId('share-badge-preview-pill').getAttribute('data-style')).toBe('light');

    // A different style is a new URL, so the real badge is tried again
    fireEvent.click(screen.getByRole('tab', { name: '深色 #111111' }));
    expect(screen.getByTestId('share-badge-preview-img').getAttribute('src')).toContain('-111111?');
    expect(screen.queryByTestId('share-badge-preview-pill')).toBeNull();

    // Switch click target to yezi:// deep link and back
    fireEvent.click(screen.getByRole('tab', { name: 'yezi:// 深链' }));
    expect(screen.getByTestId('share-code-markdown').textContent).toContain('](yezi://launchpad/acme/hyper-term)');
    expect(screen.getByTestId('share-code-html').textContent).toContain('<a href="yezi://launchpad/acme/hyper-term">');

    fireEvent.click(screen.getByRole('tab', { name: '官网着陆页 (推荐)' }));
    expect(screen.getByTestId('share-code-markdown').textContent).toContain(`](${DEFAULT_SHARE_LANDING_URL})`);

    // Copy deep link
    await act(async () => {
      fireEvent.click(screen.getByTestId('share-copy-deeplink'));
    });
    expect(clipboardMock.copyTextToClipboard).toHaveBeenCalledWith('yezi://launchpad/acme/hyper-term', expect.any(AbortSignal));
    expect(screen.getByTestId('share-copy-deeplink').getAttribute('aria-label')).toBe('已复制');
    expect(screen.getByTestId('share-copy-deeplink').textContent).toBe('复制');

    // Copy Markdown
    await act(async () => {
      fireEvent.click(screen.getByTestId('share-copy-markdown'));
    });
    expect(clipboardMock.copyTextToClipboard).toHaveBeenLastCalledWith(
      screen.getByTestId('share-code-markdown').textContent,
      expect.any(AbortSignal),
    );
    expect(screen.getByTestId('share-copy-deeplink').getAttribute('aria-label')).toBeNull();

    // Copy HTML
    await act(async () => {
      fireEvent.click(screen.getByTestId('share-copy-html'));
    });
    expect(clipboardMock.copyTextToClipboard).toHaveBeenLastCalledWith(
      screen.getByTestId('share-code-html').textContent,
      expect.any(AbortSignal),
    );
  });

  it('stacks above base modal with modal-layer-confirm and Esc closes only ShareBadgeModal', async () => {
    const onBaseClose = vi.fn();
    const onShareClose = vi.fn();
    const { rerender } = render(
      <>
        <ModalShell layer="base" onClose={onBaseClose} ariaLabel="Base detail">
          <div>Detail content</div>
        </ModalShell>
        <ShareBadgeModal
          id="localsend/localsend"
          name="LocalSend"
          kind="catalog"
          layer="confirm"
          onClose={onShareClose}
        />
      </>,
    );

    const dialogs = screen.getAllByRole('dialog');
    expect(dialogs).toHaveLength(2);
    expect(dialogs[1].closest('.modal-backdrop')?.className).toContain('modal-layer-confirm');
    expect(screen.getByTestId('share-code-deeplink').textContent).toBe('yezi://app/localsend/localsend');

    fireEvent.keyDown(window, { key: 'Escape' });
    expect(onShareClose).toHaveBeenCalledTimes(1);
    expect(onBaseClose).not.toHaveBeenCalled();

    rerender(
      <ModalShell layer="base" onClose={onBaseClose} ariaLabel="Base detail">
        <div>Detail content</div>
      </ModalShell>,
    );
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
  });

  it('in real Tauri runtime fetches shields.io preview via backend proxy without exposing remote URL', async () => {
    (window as unknown as Record<string, unknown>)['__TAURI_INTERNALS__'] = { invoke: vi.fn() };
    apiMock.fetchOrCacheAssetUrl.mockResolvedValueOnce('data:image/svg+xml;base64,PHN2Zy8+');

    render(
      <ShareBadgeModal
        id="acme/hyper-term"
        name="HyperTerm"
        kind="launchpad"
        layer="base"
        onClose={vi.fn()}
      />,
    );

    // Before backend resolves: local pill fallback, never direct remote <img>
    expect(screen.queryByTestId('share-badge-preview-img')).toBeNull();
    expect(screen.getByTestId('share-badge-preview-pill')).toBeTruthy();

    await waitFor(() => {
      expect(screen.getByTestId('share-badge-preview-img').getAttribute('src')).toBe(
        'data:image/svg+xml;base64,PHN2Zy8+',
      );
    });
    expect(apiMock.fetchOrCacheAssetUrl).toHaveBeenCalledTimes(1);

    // Switching style when backend fails keeps local pill fallback
    apiMock.fetchOrCacheAssetUrl.mockResolvedValueOnce('https://img.shields.io/fallback-rejected');
    fireEvent.click(screen.getByRole('tab', { name: '浅色 #f4f4f5' }));
    await waitFor(() => expect(apiMock.fetchOrCacheAssetUrl).toHaveBeenCalledTimes(2));
    expect(screen.queryByTestId('share-badge-preview-img')).toBeNull();
    expect(screen.getByTestId('share-badge-preview-pill').getAttribute('data-style')).toBe('light');
  });
});
