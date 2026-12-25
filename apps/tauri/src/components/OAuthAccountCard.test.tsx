import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import i18n from '../i18n';
import type { OAuthUser } from '../types';

const getOAuthUserMock = vi.fn<() => Promise<OAuthUser | null>>(async () => null);

vi.mock('../services/api', () => ({
  tauriApi: {
    getOAuthUser: () => getOAuthUserMock(),
    oauthDeviceStart: async () => ({
      device_code: 'device-code-1',
      user_code: 'ABCD-1234',
      verification_uri: 'https://github.com/login/device',
      expires_in: 900,
      interval: 1,
    }),
    oauthDevicePoll: async () => ({ status: 'pending' }),
    oauthLogout: async () => true,
    openUrl: async () => undefined,
  },
}));

import { OAuthAccountCard } from './OAuthAccountCard';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

async function renderWithUser(user: OAuthUser) {
  getOAuthUserMock.mockResolvedValueOnce(user);
  render(<OAuthAccountCard />);
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
}

beforeEach(() => {
  getOAuthUserMock.mockReset();
  getOAuthUserMock.mockResolvedValue(null);
});

afterEach(() => {
  cleanup();
});

describe('OAuthAccountCard banners', () => {
  it('clears a copy failure when retrying the device code succeeds', async () => {
    const original = navigator.clipboard;
    const writeText = vi.fn().mockRejectedValueOnce(new Error('denied')).mockResolvedValueOnce(undefined);
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
    try {
      render(<OAuthAccountCard />);
      fireEvent.click(await screen.findByText(i18n.t('oauth.login')));
      const button = await screen.findByText(i18n.t('oauth.copy_code'));
      fireEvent.click(button);
      await screen.findByText(i18n.t('common.copy_failed'));
      fireEvent.click(button);
      await screen.findByRole('button', { name: i18n.t('common.copied') });
      expect(screen.queryByText(i18n.t('common.copy_failed'))).toBeNull();
    } finally {
      Object.defineProperty(navigator, 'clipboard', { configurable: true, value: original });
    }
  });

  it('shows read:org scope warning when only has_org_scope is false', async () => {
    await renderWithUser({
      login: 'alice',
      avatar_url: 'https://github.com/alice.png',
      has_list_scope: true,
      has_org_scope: false,
      is_expired: false,
    });

    expect(
      screen.getByText((_, el) =>
        el?.tagName === 'SPAN' && (el.textContent ?? '').includes(i18n.t('oauth.org_scope_alert_desc')),
      ),
    ).toBeTruthy();
    expect(screen.queryByText(i18n.t('oauth.token_expired_title'))).toBeNull();
  });

  it('shows user scope warning when only has_list_scope is false', async () => {
    await renderWithUser({
      login: 'alice',
      avatar_url: 'https://github.com/alice.png',
      has_list_scope: false,
      has_org_scope: true,
      is_expired: false,
    });

    expect(
      screen.getByText((_, el) =>
        el?.tagName === 'SPAN' && (el.textContent ?? '').includes(i18n.t('oauth.scope_alert_desc')),
      ),
    ).toBeTruthy();
  });

  it('shows combined scope warning mentioning user and read:org when both scopes are missing', async () => {
    await renderWithUser({
      login: 'alice',
      avatar_url: 'https://github.com/alice.png',
      has_list_scope: false,
      has_org_scope: false,
      is_expired: false,
    });

    const span = screen.getByText((_, el) =>
      el?.tagName === 'SPAN' && (el.textContent ?? '').includes(i18n.t('oauth.both_scopes_alert_desc')),
    );
    expect(span.textContent).toContain('user');
    expect(span.textContent).toContain('read:org');
  });

  it('shows only the expired banner without duplicate scope banner or duplicate re-auth button when is_expired is true', async () => {
    await renderWithUser({
      login: 'alice',
      avatar_url: 'https://github.com/alice.png',
      has_list_scope: true,
      has_org_scope: false,
      is_expired: true,
    });

    expect(screen.getByText(i18n.t('oauth.token_expired_title'))).toBeTruthy();
    expect(screen.queryByText(i18n.t('oauth.scope_alert_title'))).toBeNull();
    expect(screen.getAllByRole('button', { name: i18n.t('oauth.reauth_now') })).toHaveLength(1);
  });
});
