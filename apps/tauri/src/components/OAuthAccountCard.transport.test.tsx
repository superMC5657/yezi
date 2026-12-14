import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import i18n from '../i18n';
import * as client from '../services/api/client';
import { handleOAuthDevicePoll, handleOAuthDeviceStart } from '../demo/handlers/social';
import { OAuthAccountCard } from './OAuthAccountCard';
import { notifyToast } from '../useToasts';

vi.mock('../useToasts', () => ({ notifyToast: vi.fn() }));

const fixture = {
  device_code: 'fixture',
  user_code: 'ABCD-1234',
  verification_uri: 'https://example.invalid',
  expires_in: 55,
  interval: 5,
};

async function tick(ms: number) {
  await act(async () => { await vi.advanceTimersByTimeAsync(ms); });
}

async function click(key: 'oauth.login' | 'oauth.logout' | 'common.cancel') {
  fireEvent.click(screen.getByRole('button', { name: i18n.t(key) }));
  await tick(0);
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.clearAllMocks();
  vi.useRealTimers();
});

describe('OAuth transport', () => {
  it('persists cumulative delays and stops at the inclusive deadline', async () => {
    const poll = vi.fn()
      .mockResolvedValueOnce({ status: 'pending', retry_after_increment_secs: 5 })
      .mockResolvedValueOnce({ status: 'pending', message: 'slow_down' })
      .mockResolvedValueOnce({ status: 'pending', retry_after_increment_secs: 5 })
      .mockResolvedValue({ status: 'pending' });
    vi.spyOn(client, 'tauriInvoke').mockImplementation(async (cmd) => {
      if (cmd === 'oauth_device_poll') return poll();
      if (cmd === 'oauth_device_start') return fixture;
      return null;
    });
    render(<OAuthAccountCard />);
    await tick(0);
    await click('oauth.login');
    for (const [count, delay] of [5, 10, 10, 15].entries()) {
      await tick(delay * 1000 - 1);
      expect(poll).toHaveBeenCalledTimes(count);
      await tick(1);
      expect(poll).toHaveBeenCalledTimes(count + 1);
    }
    await tick(14_999);
    expect(screen.getByText(fixture.user_code)).toBeTruthy();
    await tick(1);
    expect(screen.getByText(i18n.t('oauth.poll_timeout'))).toBeTruthy();
    await tick(60_000);
    expect(poll).toHaveBeenCalledTimes(4);
  });

  it('ignores a late slowdown after cancel and immediate restart', async () => {
    let resolve!: (result: unknown) => void;
    const poll = vi.fn()
      .mockImplementationOnce(() => new Promise((done) => { resolve = done; }))
      .mockResolvedValue({ status: 'pending' });
    vi.spyOn(client, 'tauriInvoke').mockImplementation(async (cmd) => {
      if (cmd === 'oauth_device_poll') return poll();
      if (cmd === 'oauth_device_start') return fixture;
      return null;
    });
    render(<OAuthAccountCard />);
    await tick(0);
    await click('oauth.login');
    await tick(5000);
    await click('common.cancel');
    await click('oauth.login');
    resolve({ status: 'pending', retry_after_increment_secs: 5 });
    await tick(5000);
    expect(poll).toHaveBeenCalledTimes(2);
    await click('common.cancel');
    await tick(60_000);
    expect(poll).toHaveBeenCalledTimes(2);
  });

  it.each(['false', 'reject', 'success'])('logout: %s', async (mode) => {
    const changed = vi.fn();
    window.addEventListener('yezi:oauth-changed', changed);
    try {
      const user = { login: 'fixture', has_list_scope: true, has_org_scope: true, is_expired: false };
      vi.spyOn(client, 'tauriInvoke')
        .mockResolvedValueOnce(user)
        .mockImplementationOnce(async () => {
          if (mode === 'reject') throw new Error('fixture failure');
          return mode === 'success';
        })
        .mockResolvedValue(null);
      render(<OAuthAccountCard />);
      await tick(0);
      await click('oauth.logout');
      expect(changed).toHaveBeenCalledTimes(mode === 'success' ? 1 : 0);
      if (mode === 'success') {
        expect(screen.queryByText(user.login)).toBeNull();
      } else {
        expect(screen.getByText(user.login)).toBeTruthy();
        expect(notifyToast).toHaveBeenCalledWith(i18n.t('oauth.logout_unconfirmed'), 'error');
      }
    } finally {
      window.removeEventListener('yezi:oauth-changed', changed);
    }
  });

  it('keeps demo OAuth disabled', () => {
    expect(handleOAuthDeviceStart).toThrow(/disabled/);
    expect(handleOAuthDevicePoll).toThrow(/disabled/);
  });
});
