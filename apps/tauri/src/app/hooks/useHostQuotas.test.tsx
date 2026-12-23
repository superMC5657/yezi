import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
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

/** 配额明细默认收起，断言前先展开。 */
const expand = () => fireEvent.click(screen.getByRole('button', { expanded: false }));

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
  expect(screen.queryByText(/api\.github\.com/)).toBeNull();
  expand();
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

it('clears missed old account quotas on recovery and rejects tardy pre-logout hydration', async () => {
  type RecoveryQuota = import('../../services/api/social').RecoverySnapshot & { host_quotas?: HostQuota[] };
  let emit!: (event: HostQuota) => void;
  let recover: ((item: RecoveryQuota) => void) | undefined;
  let hydrate!: (snapshot: StartupSnapshot) => void;
  vi.spyOn(tauriApi, 'onQuotaUpdated').mockImplementation(async callback => {
    emit = callback;
    return () => {};
  });
  vi.spyOn(tauriApi, 'onResyncSnapshot').mockImplementation(async callback => {
    recover = callback;
    return () => {};
  });
  const startup = new Promise<StartupSnapshot>(resolve => { hydrate = resolve; });
  const q = (remaining: number): HostQuota => ({
    host: 'github.com', rate_limit_remaining: remaining, rate_limit_limit: 6000,
    rate_limit_reset: 2_000_000_000,
  });
  function Fixture() { return <HostQuotaRows store={useHostQuotas(startup)} />; }
  const view = render(<Fixture />);
  await act(async () => { emit(q(123)); });
  expand();
  expect(view.getByText(/github\.com/).textContent).toContain('123');
  await act(async () => {
    recover?.({ generation: 10, pending: true });
    recover?.({ generation: 10, host_quotas: [] });
    recover?.({ generation: 9, host_quotas: [q(999)] });
    hydrate({ generation: 1, host_quotas: [q(123)] } as StartupSnapshot);
  });
  expect(view.queryByText(/github\.com/)).toBeNull();
  await act(async () => {
    for (let i = 100; i > 50; i--) emit(q(i));
  });
  expect(view.getByText(/github\.com/).textContent).toContain('51');
  await act(async () => {
    recover?.({ generation: 10, host_quotas: [] }); // duplicate old commit
    recover?.({ generation: 11 }); // failed read is not an empty commit
  });
  expect(view.getByText(/github\.com/).textContent).toContain('51');
  await act(async () => {
    emit({ ...q(0), rate_limit_remaining: null, rate_limit_limit: null, rate_limit_reset: null });
  });
  expect(view.queryByText(/github\.com/)).toBeNull();
});

it('keeps REST Core, Search and GraphQL separate across delayed startup and removal', async () => {
  await i18n.changeLanguage('en-US');
  let emit!: (event: HostQuota) => void;
  vi.spyOn(tauriApi, 'onQuotaUpdated').mockImplementation(async handler => {
    emit = handler;
    return () => {};
  });
  let hydrate!: (snapshot: StartupSnapshot) => void;
  const startup = new Promise<StartupSnapshot>(resolve => { hydrate = resolve; });
  const core: HostQuota = { host: 'github.com', rate_limit_remaining: 42, rate_limit_limit: 60, rate_limit_reset: null };
  function Fixture() { return <HostQuotaRows store={useHostQuotas(startup)} />; }
  render(<Fixture />);
  await act(async () => {
    emit({ ...core, resource: 'graphql', rate_limit_remaining: 31 });
    emit({ ...core, resource: 'search', rate_limit_remaining: 0 });
    hydrate({ generation: 1, downloads: [], host_quotas: [core, { ...core, resource: 'graphql' }] });
  });
  expand();
  expect(screen.getByText(/REST Core: 42/)).toBeTruthy();
  expect(screen.getByText(/REST Search: 0/)).toBeTruthy();
  expect(screen.getByText(/GraphQL: 31/)).toBeTruthy();
  await act(async () => emit({ ...core, resource: 'graphql', rate_limit_remaining: null, rate_limit_limit: null }));
  expect(screen.queryByText(/GraphQL/)).toBeNull();
  expect(screen.getAllByText(/github\.com/)).toHaveLength(2);
});
