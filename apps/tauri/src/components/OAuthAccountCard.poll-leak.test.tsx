/** 测试 OAuth 设备码轮询在组件卸载或取消后停止调度。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import i18n from '../i18n';
import type { OAuthUser } from '../types';

const getOAuthUserMock = vi.fn<() => Promise<OAuthUser | null>>(async () => null);
const oauthDevicePollMock = vi.fn(async () => ({ status: 'pending' }));
const oauthDeviceStartMock = vi.fn(async () => ({
  device_code: 'device-code-1',
  user_code: 'ABCD-1234',
  verification_uri: 'https://github.com/login/device',
  verification_uri_complete: 'https://github.com/login/device',
  expires_in: 900,
  interval: 1,
}));
const openUrlMock = vi.fn(async () => undefined);

vi.mock('../services/api', () => ({
  tauriApi: {
    getOAuthUser: () => getOAuthUserMock(),
    oauthDeviceStart: () => oauthDeviceStartMock(),
    oauthDevicePoll: (...args: unknown[]) => oauthDevicePollMock(...(args as [])),
    oauthLogout: async () => true,
    openUrl: (...args: unknown[]) => openUrlMock(...(args as [])),
  },
}));

import { OAuthAccountCard } from './OAuthAccountCard';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

function loginButton(): HTMLElement {
  const label = i18n.t('oauth.login');
  const btn = screen
    .getAllByRole('button')
    .find((b) => (b.textContent ?? '').includes(String(label)));
  if (!btn) throw new Error(`login button not found: ${label}`);
  return btn;
}

async function startSession() {
  // 先冲刷挂载期 loadUser（getOAuthUser 结算后 isLoadingUser=false，登录按钮才出现）
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  await act(async () => {
    fireEvent.click(loginButton());
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(oauthDevicePollMock).toHaveBeenCalledTimes(0);
  // interval=1s：第一轮 poll 触发并返回 pending，重排下一轮
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000);
  });
  expect(oauthDevicePollMock).toHaveBeenCalledTimes(1);
}

beforeEach(() => {
  vi.useFakeTimers();
  getOAuthUserMock.mockReset();
  getOAuthUserMock.mockResolvedValue(null);
  oauthDevicePollMock.mockClear();
  oauthDeviceStartMock.mockReset();
  oauthDeviceStartMock.mockImplementation(async () => ({
    device_code: 'device-code-1',
    user_code: 'ABCD-1234',
    verification_uri: 'https://github.com/login/device',
    verification_uri_complete: 'https://github.com/login/device',
    expires_in: 900,
    interval: 1,
  }));
  openUrlMock.mockClear();
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe('OAuthAccountCard poll lifecycle', () => {
  it.each([0, 1])('重新授权后第 %i 次轮询后退出会废弃旧设备码', async (rounds) => {
    const user = { login: 'alice', avatar_url: '', has_list_scope: true, has_org_scope: true, is_expired: true };
    const { rerender } = render(<OAuthAccountCard oauthUser={user} />);
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: i18n.t('oauth.reauth_now') }));
      await vi.advanceTimersByTimeAsync(rounds * 1000);
    });
    expect(oauthDevicePollMock).toHaveBeenCalledTimes(rounds);
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: i18n.t('oauth.logout') }));
    });
    rerender(<OAuthAccountCard oauthUser={null} />);
    await act(async () => { await vi.advanceTimersByTimeAsync(10_000); });
    expect(oauthDevicePollMock).toHaveBeenCalledTimes(rounds);
    expect(screen.queryByText('ABCD-1234')).toBeNull();
  });

  it.each(['authorized', 'rejected'])('退出后忽略在途重授权的 %s 回执', async (result) => {
    let finish!: () => void;
    oauthDevicePollMock.mockImplementationOnce(() => new Promise((resolve, reject) => {
      finish = () => result === 'authorized' ? resolve({ status: result }) : reject(new Error('offline'));
    }));
    const user = { login: 'alice', avatar_url: '', has_list_scope: true, has_org_scope: true, is_expired: true };
    const changed = vi.fn();
    window.addEventListener('yezi:oauth-changed', changed);
    try {
      const { rerender } = render(<OAuthAccountCard oauthUser={user} />);
      await act(async () => {
        fireEvent.click(screen.getByRole('button', { name: i18n.t('oauth.reauth_now') }));
        await vi.advanceTimersByTimeAsync(1000);
      });
      expect(oauthDevicePollMock).toHaveBeenCalledTimes(1);
      await act(async () => {
        fireEvent.click(screen.getByRole('button', { name: i18n.t('oauth.logout') }));
      });
      rerender(<OAuthAccountCard oauthUser={null} />);
      await act(async () => {
        finish();
        await vi.advanceTimersByTimeAsync(15_000);
      });
      expect(changed).toHaveBeenCalledTimes(1);
      expect(oauthDevicePollMock).toHaveBeenCalledTimes(1);
      expect(screen.queryByText('ABCD-1234')).toBeNull();
    } finally {
      window.removeEventListener('yezi:oauth-changed', changed);
    }
  });

  it('unmount 后 in-flight poll 返回不再重排下一轮', async () => {
    const { unmount } = render(<OAuthAccountCard />);
    await startSession();

    // 第二轮 poll 已触发且仍在途（pending）时卸载
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(oauthDevicePollMock).toHaveBeenCalledTimes(2);
    unmount();

    // 等在途 promise 结算 + 走完整个 deadline 窗口：不得再发起任何 poll
    await act(async () => {
      await vi.advanceTimersByTimeAsync(15 * 60_000);
    });
    expect(oauthDevicePollMock).toHaveBeenCalledTimes(2);
  });

  it('手动取消会话后 in-flight poll 返回不再重排下一轮', async () => {
    render(<OAuthAccountCard />);
    await startSession();

    const cancelLabel = i18n.t('common.cancel');
    const cancelBtn = screen
      .getAllByRole('button')
      .find((b) => (b.textContent ?? '').includes(String(cancelLabel)));
    expect(cancelBtn).toBeTruthy();
    await act(async () => {
      fireEvent.click(cancelBtn as HTMLElement);
      await vi.advanceTimersByTimeAsync(15 * 60_000);
    });
    expect(oauthDevicePollMock).toHaveBeenCalledTimes(1);

    // 重新登录：取消标志必须复位，轮询恢复
    await act(async () => {
      fireEvent.click(loginButton());
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(oauthDevicePollMock).toHaveBeenCalledTimes(2);
  });

  it('oauthDeviceStart 在途时卸载不再调用 openUrl 也不调度轮询', async () => {
    let resolveStart!: (value: {
      device_code: string;
      user_code: string;
      verification_uri: string;
      verification_uri_complete: string;
      expires_in: number;
      interval: number;
    }) => void;
    oauthDeviceStartMock.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveStart = resolve;
        }),
    );

    const { unmount } = render(<OAuthAccountCard />);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.click(loginButton());
    unmount();

    await act(async () => {
      resolveStart({
        device_code: 'device-code-late',
        user_code: 'LATE-9999',
        verification_uri: 'https://github.com/login/device',
        verification_uri_complete: 'https://github.com/login/device',
        expires_in: 900,
        interval: 1,
      });
      await vi.advanceTimersByTimeAsync(15 * 60_000);
    });

    expect(openUrlMock).not.toHaveBeenCalled();
    expect(oauthDevicePollMock).not.toHaveBeenCalled();
  });
});
