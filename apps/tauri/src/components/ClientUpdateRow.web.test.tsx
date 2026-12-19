import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import '../i18n';
import { ClientUpdateRow } from './ClientUpdateRow';

const check = vi.hoisted(() => vi.fn());
vi.mock('../services/clientUpdate', () => ({
  checkClientUpdate: check,
  downloadClientUpdate: vi.fn(),
  cancelClientUpdate: vi.fn(),
  restartClientUpdate: vi.fn(),
}));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it('the ordinary browser does not run updater IPC, fetch assets or offer an installer', () => {
  const fetch = vi.fn();
  vi.stubGlobal('fetch', fetch);
  render(<ClientUpdateRow />);
  fireEvent.click(screen.getByRole('button', { name: '检查更新' }));
  expect(screen.getByRole('alert').textContent).toContain('自更新仅在桌面客户端可用');
  expect(check).not.toHaveBeenCalled();
  expect(fetch).not.toHaveBeenCalled();
  expect(screen.queryByText(/下载并安装/)).toBeNull();
});
