import { StrictMode, act } from 'react';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import type { OAuthUser } from './types';
import i18n from './i18n';

const api = vi.hoisted(() => ({
  getOAuthUser: vi.fn(),
  onOAuthExpired: vi.fn(),
  onResyncSnapshot: vi.fn(),
  oauthDeviceStart: vi.fn(),
  oauthDevicePoll: vi.fn(),
}));

vi.mock('./services/api', async (original) => {
  const { DEFAULT_SETTINGS } = await original<typeof import('./services/api')>();
  const lists = new Set([
    'searchApps', 'getInstalledApps', 'getFavorites', 'getUpdateRules',
    'getRecentlyViewedApps', 'getWatchedApps', 'getCachedUpdates',
    'getSearchHistory', 'listCustomApps', 'listHostQuotas',
  ]);
  const tauriApi = new Proxy(api, {
    get(target, prop: string) {
      if (prop === 'then') return undefined;
      if (prop in target) return Reflect.get(target, prop);
      if (prop === 'getSettings') return async () => ({ ...DEFAULT_SETTINGS, language: 'en-US' });
      if (prop === 'getCliDeepLink') return async () => null;
      if (lists.has(prop)) return async () => [];
      if (prop.startsWith('on')) return async () => () => {};
      return async () => undefined;
    },
  });
  return { tauriApi, DEFAULT_SETTINGS };
});

import { App } from './App';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

afterEach(() => {
  cleanup();
  window.localStorage.clear();
  vi.resetAllMocks();
});

it('an open account settings card shares identity, including expired recovery and device login', async () => {
  const old: OAuthUser = { login: 'old-account', is_expired: true, has_list_scope: true, has_org_scope: true };
  const fresh: OAuthUser = { ...old, login: 'new-account', is_expired: false };
  let settleOldRead!: (user: OAuthUser | null) => void;
  api.getOAuthUser.mockResolvedValueOnce(old)
    .mockImplementationOnce(() => new Promise((resolve) => { settleOldRead = resolve; }))
    .mockResolvedValue(fresh);

  let expire: ((recovered?: boolean) => void) | undefined;
  let recover: ((payload: { generation: number; pending?: boolean; oauth_user?: OAuthUser | null }) => void) | undefined;
  api.onOAuthExpired.mockImplementation(async (callback: NonNullable<typeof expire>) => {
    expire = callback;
    return () => {};
  });
  api.onResyncSnapshot.mockImplementation(async (callback: NonNullable<typeof recover>) => {
    recover = callback;
    return () => {};
  });

  api.oauthDeviceStart.mockResolvedValue({
    user_code: 'TEST-1234', device_code: 'device-code', verification_uri: 'https://github.com/login/device',
    expires_in: 120, interval: 1,
  });
  api.oauthDevicePoll.mockResolvedValue({ status: 'authorized' });

  render(<StrictMode><App /></StrictMode>);
  fireEvent.click(await screen.findByRole('button', { name: i18n.t('nav.items.settings') }));
  await waitFor(() => expect(document.querySelector('#settings-account')).not.toBeNull());
  const card = within(document.querySelector<HTMLElement>('#settings-account')!);
  await card.findByText(/^old-account/);
  expect(api.getOAuthUser).toHaveBeenCalledTimes(1);

  act(() => {
    expire!();
    recover!({ generation: 1, pending: true });
  });
  expect(api.getOAuthUser).toHaveBeenCalledTimes(2);

  fireEvent.click(card.getByRole('button', { name: i18n.t('oauth.reauth_now') }));
  await card.findByText('TEST-1234');
  await card.findByText('new-account', undefined, { timeout: 3000 });
  expect(api.oauthDevicePoll).toHaveBeenCalledTimes(1);
  expect(api.getOAuthUser).toHaveBeenCalledTimes(3);

  await act(async () => {
    settleOldRead(null);
    recover!({ generation: 1, oauth_user: null });
    expire!(true);
  });
  expect(card.getByText('new-account')).toBeTruthy();
  expect(api.getOAuthUser).toHaveBeenCalledTimes(3);
}, 10_000);
