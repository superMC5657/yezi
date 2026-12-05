import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import '../i18n';

vi.hoisted(() => {
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
});

vi.mock('@tauri-apps/plugin-updater', () => ({
  // 拒绝逻辑作为原始实现传入:vi.restoreAllMocks / mockReset 后仍保持
  check: vi.fn(async () => {
    throw new Error('updater check failed');
  }),
}));

import { ClientUpdateRow } from './ClientUpdateRow';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

beforeEach(() => {
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
});

describe('ClientUpdateRow fallback download link', () => {
  it('renders error message and releases page link without issuing fetch when check fails', async () => {
    const fetchSpy = vi.fn();
    vi.stubGlobal('fetch', fetchSpy);

    render(<ClientUpdateRow />);
    const checkBtn = screen.getByRole('button', { name: /检查更新|Check for Updates/ });
    fireEvent.click(checkBtn);

    const link = await waitFor(() => screen.getByRole('link', { name: '前往发布页下载' }));
    expect(link).toBeTruthy();
    expect(link.getAttribute('href')).toBe('https://github.com/superMC5657/yezi/releases/latest');
    expect(screen.getByText(/检查客户端更新失败/)).toBeTruthy();
    expect(fetchSpy).not.toHaveBeenCalled();
  });
});

describe('ClientUpdateRow toast only when the row is gone', () => {
  const collectToasts = () => {
    const toasts: { text: string; type: string }[] = [];
    const handler = (e: Event) => toasts.push((e as CustomEvent).detail);
    window.addEventListener('yezi:toast', handler);
    return { toasts, stop: () => window.removeEventListener('yezi:toast', handler) };
  };

  it('check failure while still on Settings stays inline, no toast', async () => {
    const { toasts, stop } = collectToasts();
    try {
      render(<ClientUpdateRow />);
      fireEvent.click(screen.getByRole('button', { name: /检查更新|Check for Updates/ }));
      await waitFor(() => expect(screen.getByText(/检查客户端更新失败/)).toBeTruthy());
      expect(toasts).toEqual([]);
    } finally {
      stop();
    }
  });

  it('check failure after leaving Settings is reported by toast', async () => {
    const { check } = await import('@tauri-apps/plugin-updater');
    let rejectCheck!: (e: Error) => void;
    vi.mocked(check).mockImplementationOnce(
      () => new Promise((_, reject) => { rejectCheck = reject; }),
    );
    const { toasts, stop } = collectToasts();
    try {
      const { unmount } = render(<ClientUpdateRow />);
      fireEvent.click(screen.getByRole('button', { name: /检查更新|Check for Updates/ }));
      await waitFor(() => expect(vi.mocked(check)).toHaveBeenCalled());
      unmount();
      rejectCheck(new Error('offline'));
      await waitFor(() => expect(toasts).toHaveLength(1));
      expect(toasts[0].type).toBe('error');
      expect(toasts[0].text).toMatch(/检查客户端更新失败/);
    } finally {
      stop();
    }
  });
});
