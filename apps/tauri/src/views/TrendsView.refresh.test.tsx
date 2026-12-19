import React from 'react';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { makeApp } from './test-utils/filterFixture';
import { makeTrendRepo } from './test-utils/trendFixture';
import { tauriApi } from '../services/api';
import { TrendsView } from './TrendsView';

const probe = vi.hoisted(() => ({ renders: vi.fn(), session: {} }));
vi.mock('../components/AppCard', async (load) => {
  const { AppCard } = await load<typeof import('../components/AppCard')>();
  type Props = React.ComponentProps<typeof AppCard>;
  const original = AppCard as React.MemoExoticComponent<typeof AppCard> & {
    compare?: (a: Props, b: Props) => boolean;
  };
  return {
    AppCard: React.memo((props: React.ComponentProps<typeof AppCard>) => {
      probe.renders(props);
      return original.type(props);
    }, original.compare ?? undefined),
  };
});
vi.mock('./TrendsView/useTrendSession', async () => {
  const { useCallback, useState } = await import('react');
  return {
    useTrendSession() {
      const [isRefreshing, setIsRefreshing] = useState(false);
      const handleRefresh = useCallback(() => setIsRefreshing(true), []);
      return { ...probe.session, handleRefresh, isRefreshing };
    },
  };
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.clearAllMocks(); });

it('refresh status updates the control without rendering an unchanged enriched card or changing its action', async () => {
  const app = makeApp({ id: 'fixture/ext', owner: 'fixture', repo: 'ext', name: 'Unchanged Card', platforms: ['windows'] });
  const repo = makeTrendRepo({ id: app.id, owner: app.owner, repo: app.repo, url: 'https://fixture.invalid/app' });
  const items = [{ type: 'uncataloged', repo, gain: 10 }];
  const openUrl = vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
  probe.session = {
    setBoard: vi.fn(), activeBoard: 'weekly', trendResult: { status: 'ok', repos: [repo] },
    gainKey: 'weekly', isLoading: false, errorKind: undefined, handleRetry: vi.fn(),
    rawDisplayItems: items, displayItems: items, enrichedApps: { [repo.id]: app }, combinedConfirmed: new Set([repo.id]),
  };
  render(<TrendsView apps={[]} />);
  expect(screen.getByText('Unchanged Card')).not.toBeNull();
  expect(probe.renders).toHaveBeenCalledTimes(1);
  const oldAction = probe.renders.mock.calls[0][0].onQuickInstall;
  const refresh = screen.getByTestId<HTMLButtonElement>('trends-refresh');
  fireEvent.click(refresh);
  expect(refresh.disabled).toBe(true);
  expect(probe.renders).toHaveBeenCalledTimes(1);
  await oldAction(app.id);
  expect(openUrl).toHaveBeenCalledExactlyOnceWith(repo.url);
});
