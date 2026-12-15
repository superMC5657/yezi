import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { UninstallReviewDialog } from './UninstallReviewDialog';

const clean = vi.hoisted(() => vi.fn());
vi.mock('../services/api', () => ({ tauriApi: { cleanLeftovers: clean } }));
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
afterEach(cleanup);

it('only submits explicitly checked indexes and displays cleanup errors', async () => {
  clean.mockRejectedValueOnce(new Error('stale token'));
  render(<UninstallReviewDialog dismiss={vi.fn()} uninstall={vi.fn()} review={{
    id: 'x/app', name: 'App', outcome: { kind: 'done', items: ['data', 'cache'], token: 'review', warning: null },
  }} />);
  const submit = screen.getByText('uninstall_review.clean') as HTMLButtonElement;
  expect(submit.disabled).toBe(true);
  fireEvent.click(screen.getByLabelText('cache'));
  fireEvent.click(submit);
  expect(clean).toHaveBeenCalledWith('review', [1]);
  expect(await screen.findByText(/stale token/)).toBeTruthy();
});

it('keeps package config by default', () => {
  const uninstall = vi.fn();
  render(<UninstallReviewDialog dismiss={vi.fn()} uninstall={uninstall} review={{
    id: 'x/app', name: 'App', outcome: { kind: 'confirm_deb', token: 'ticket', package: 'foo:amd64' },
  }} />);
  fireEvent.click(screen.getByText('uninstall_review.remove'));
  expect(uninstall).toHaveBeenCalledWith('x/app', 'ticket', false);
});
