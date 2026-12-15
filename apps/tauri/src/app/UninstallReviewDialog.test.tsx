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

it('does not turn unverified folders or machine keys into selectable entries', () => {
  render(<UninstallReviewDialog dismiss={vi.fn()} review={{
    id: 'x/app', name: 'App', outcome: { kind: 'done', items: [], read_only: ['HKLM\\Software\\App', 'C:\\App'], token: 'view', warning: null },
  }} />);
  expect(screen.queryByRole('checkbox')).toBeNull();
  expect(screen.queryByText('uninstall_review.clean')).toBeNull();
  expect(screen.getAllByText('uninstall_review.open')).toHaveLength(1);
});

it('keeps a pending cleanup single-use and does not dismiss early', async () => {
  let reject!: (e: Error) => void;
  clean.mockClear().mockImplementationOnce(() => new Promise((_, fail) => { reject = fail; }));
  const dismiss = vi.fn();
  render(<UninstallReviewDialog dismiss={dismiss} review={{
    id: 'x/app', name: 'App', outcome: { kind: 'done', items: ['cache'], token: 'one', warning: null },
  }} />);
  fireEvent.click(screen.getByLabelText('cache'));
  const submit = screen.getByText('uninstall_review.clean');
  fireEvent.click(submit);
  fireEvent.click(submit);
  fireEvent.click(screen.getByText('install_confirm.cancel'));
  expect(dismiss).not.toHaveBeenCalled();
  expect(clean).toHaveBeenCalledTimes(1);
  reject(new Error('locked'));
  expect(await screen.findByText('locked', {exact:false})).toBeTruthy();
  expect(screen.getByText('uninstall_review.retry')).toBeTruthy();
});
