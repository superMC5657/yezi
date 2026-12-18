import { act, cleanup, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { HostQuotaRows } from '../../components/HostQuotaRows';
import { tauriApi } from '../../services/api';
import type { HostQuota, StartupSnapshot } from '../../services/api/settings';
import { useHostQuotas } from './useHostQuotas';
import i18n from '../../i18n';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

it('renders startup and live quotas without a second read or rollback by a delayed snapshot', async () => {
  await i18n.changeLanguage('en-US');
  vi.useFakeTimers();
  vi.setSystemTime(new Date('2030-01-01T00:00:00Z'));
  const reset = Math.floor(Date.now() / 1000) + 121;
  let emit!: (event: HostQuota) => void;
  const release = vi.fn();
  vi.spyOn(tauriApi, 'onQuotaUpdated').mockImplementation(async (handler) => {
    emit = handler;
    return release;
  });
  const read = vi.spyOn(tauriApi, 'listHostQuotas');
  const auth = vi.spyOn(tauriApi, 'getOAuthUser');
  let deliver!: (snapshot: StartupSnapshot) => void;
  const startup = new Promise<StartupSnapshot>((resolve) => { deliver = resolve; });
  function Fixture() { return <HostQuotaRows store={useHostQuotas(startup)} />; }
  const view = render(<Fixture />);
  const github: HostQuota = {
    host: 'api.github.com', rate_limit_remaining: 17, rate_limit_limit: 60, rate_limit_reset: reset,
  };
  await act(async () => {
    emit(github);
    deliver({
      generation: 1, downloads: [],
      host_quotas: [
        { ...github, rate_limit_remaining: 18 },
        { host: 'codeberg.org', rate_limit_remaining: 0, rate_limit_limit: 20, rate_limit_reset: null },
        { host: 'unknown.invalid', rate_limit_remaining: null, rate_limit_limit: 20, rate_limit_reset: null },
      ],
    });
  });
  expect(screen.getByText('api.github.com: 17 / 60 remaining · Resets in 2 min')).toBeTruthy();
  expect(screen.getByText('codeberg.org: 0 / 20 remaining')).toBeTruthy();
  expect(screen.queryByText(/unknown\.invalid/)).toBeNull();
  await act(async () => { vi.advanceTimersByTime(2000); });
  expect(screen.getByText('api.github.com: 17 / 60 remaining · Resets shortly')).toBeTruthy();
  await act(async () => emit({ ...github, rate_limit_remaining: 16 }));
  expect(screen.getByText('api.github.com: 16 / 60 remaining · Resets shortly')).toBeTruthy();
  expect(read).not.toHaveBeenCalled();
  expect(auth).not.toHaveBeenCalled();
  view.unmount();
  expect(release).toHaveBeenCalledOnce();
});
