import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { ReviewContext, reviewToken, useReviewQueue } from '../../../app/hooks/useReviewQueue';
import { UninstallReviewDialog } from '../../../app/UninstallReviewDialog';
import { UninstallHistoryRow } from './UninstallHistoryRow';
import macHistory from '../../../../../../tests/fixtures/macos_portable_shell_history.json';

const api = vi.hoisted(() => ({
  uninstallHistory: vi.fn(), previewAction: vi.fn(), applyAction: vi.fn(), rescanLeftovers: vi.fn(),
  revokeReview: vi.fn(async () => true), hasKeptBackups: vi.fn(async () => false), clearKeptBackups: vi.fn(),
}));
vi.mock('../../../services/api', () => ({ tauriApi: api }));
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
afterEach(() => { cleanup(); api.uninstallHistory.mockReset(); vi.clearAllMocks(); });

function Storage() {
  const { head, dismissReview, enqueueReview, claim } = useReviewQueue();
  return <ReviewContext.Provider value={enqueueReview}>
    <UninstallHistoryRow />
    {head && <UninstallReviewDialog key={reviewToken(head.outcome) || head.id} review={head} dismiss={dismissReview}
      claim={claim} changePurge={vi.fn()} uninstall={vi.fn()} />}
  </ReviewContext.Provider>;
}

function openHistory() {
  const toggle = screen.getByRole('button', { name: 'common.expand' });
  expect(toggle.getAttribute('aria-expanded')).toBe('false');
  fireEvent.click(toggle);
}

it('toggles the list from the row header and hides it again on collapse', async () => {
  api.uninstallHistory.mockResolvedValueOnce([row]);
  render(<Storage />);
  expect(screen.getByText('uninstall_review.history')).toBeTruthy();
  expect(screen.queryByText('uninstall_review.refresh')).toBeNull();
  openHistory();
  const collapse = await screen.findByRole('button', { name: 'common.collapse' });
  expect(collapse.getAttribute('aria-expanded')).toBe('true');
  expect(screen.getByRole('button', { name: 'uninstall_review.refresh' })).toBeTruthy();
  expect(screen.getByText('uninstall_review.help')).toBeTruthy();
  expect(screen.getByText(row.target)).toBeTruthy();
  fireEvent.click(collapse);
  expect(screen.getByRole('button', { name: 'common.expand' }).getAttribute('aria-expanded')).toBe('false');
  expect(screen.queryByText(row.target)).toBeNull();
  expect(screen.queryByText('uninstall_review.refresh')).toBeNull();
  expect(api.uninstallHistory).toHaveBeenCalledExactlyOnceWith(0, 21);
});

const row = {
  id: 'safe-id', name: 'App', installation_id: 'instance', version: '1.0', status: 'removed',
  backup: 'C:\\backup.reg', target: 'HKCU\\Software\\App', created: 1000, size_bytes: 200,
  can_restore: true, can_delete: true,
};
const preview = { token: 'permit', target: 'original key', detail: 'original backup' };

function installationFinished() {
  fireEvent(window, new Event('yezi:installation-history-changed'));
}

it('reloads an expanded empty history after a background install and ignores changes while collapsed', async () => {
  api.uninstallHistory.mockResolvedValueOnce([]).mockResolvedValueOnce([row]);
  render(<Storage />);
  installationFinished();
  expect(api.uninstallHistory).not.toHaveBeenCalled();
  openHistory();
  expect(await screen.findByText('uninstall_review.no_history')).toBeTruthy();
  installationFinished();
  expect(await screen.findByText(row.target)).toBeTruthy();
  fireEvent.click(screen.getByRole('button', { name: 'common.collapse' }));
  installationFinished();
  expect(api.uninstallHistory).toHaveBeenCalledTimes(2);
});

it('coalesces changes during a page load and retries on the next change after a failed refresh', async () => {
  const page = Array.from({ length: 21 }, (_, i) => ({ ...row, id: String(i), name: 'App ' + i }));
  let finish!: (rows: typeof page) => void;
  api.uninstallHistory.mockResolvedValueOnce(page)
    .mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
    .mockRejectedValueOnce(new Error('offline'))
    .mockResolvedValueOnce([{ ...row, name: 'Latest' }]);
  render(<Storage />);
  openHistory();
  fireEvent.click(await screen.findByText('uninstall_review.next'));
  installationFinished();
  installationFinished();
  expect(api.uninstallHistory).toHaveBeenCalledTimes(2);
  await act(async () => { finish([page[20]]); });
  expect(await screen.findByText(/offline/)).toBeTruthy();
  expect(screen.getByText(/App 20/)).toBeTruthy();
  expect(api.uninstallHistory).toHaveBeenCalledTimes(3);
  expect(api.uninstallHistory).toHaveBeenLastCalledWith(20, 21);
  installationFinished();
  expect(await screen.findByText(/Latest/)).toBeTruthy();
  expect(api.uninstallHistory).toHaveBeenCalledTimes(4);
  expect(screen.queryByText(/offline/)).toBeNull();
});

it('names each recorded run and shows what an update replaced', async () => {
  const run = { ...row, backup: null, installation_id: null, can_restore: false, can_delete: false };
  api.uninstallHistory.mockResolvedValueOnce([
    { ...run, id: 'new', action: 'update', status: 'completed', previous_version: '1.0', version: '2.0', target: 'C:\\apps\\app.exe' },
    { ...run, id: 'bad', action: 'install', status: 'failed', target: '' },
    { ...run, id: 'gone', action: 'uninstall', target: 'C:\\apps\\old.exe' },
  ]);
  render(<Storage />);
  openHistory();
  const updated = (await screen.findByText('C:\\apps\\app.exe')).closest('section')!;
  expect(updated.textContent).toContain('App 1.0 → 2.0');
  expect(updated.textContent).toContain('uninstall_review.action_update · uninstall_review.completed');
  expect(within(updated).queryByText('uninstall_review.readonly')).toBeNull();
  expect(within(updated).queryByRole('button')).toBeNull();
  const failed = screen.getByText('uninstall_review.action_failed').closest('section')!;
  expect(failed.textContent).toContain('uninstall_review.action_install');
  const removed = screen.getByText('C:\\apps\\old.exe').closest('section')!;
  expect(removed.textContent).toContain('uninstall_review.action_uninstall · uninstall_review.removed');
  expect(removed.textContent).not.toContain('→');
});

it('clears backups kept by earlier versions and reports what was deleted', async () => {
  api.uninstallHistory.mockResolvedValueOnce([row]).mockResolvedValueOnce([{ ...row, backup: null }]);
  api.hasKeptBackups.mockResolvedValueOnce(true).mockResolvedValueOnce(false);
  api.clearKeptBackups.mockResolvedValueOnce({ removed: 2, failed: 0 });
  render(<Storage />);
  openHistory();
  fireEvent.click(await screen.findByRole('button', { name: 'uninstall_review.clear_backups' }));
  expect(await screen.findByText('uninstall_review.clear_backups_done')).toBeTruthy();
  expect(api.clearKeptBackups).toHaveBeenCalledTimes(1);
  await waitFor(() => expect(screen.queryByRole('button', { name: 'uninstall_review.clear_backups' })).toBeNull());
});

it('shows clear-backups button when orphan or off-page backups exist even if current page rows have no backup', async () => {
  api.uninstallHistory.mockResolvedValueOnce([{ ...row, backup: null }]);
  api.hasKeptBackups.mockResolvedValueOnce(true);
  render(<Storage />);
  openHistory();
  expect(await screen.findByRole('button', { name: 'uninstall_review.clear_backups' })).toBeTruthy();
});

it('hides clear-backups button when only registry exports exist and core reports no kept backups', async () => {
  api.uninstallHistory.mockResolvedValueOnce([row]);
  api.hasKeptBackups.mockResolvedValueOnce(false);
  render(<Storage />);
  openHistory();
  await screen.findByText(row.target);
  expect(screen.queryByRole('button', { name: 'uninstall_review.clear_backups' })).toBeNull();
});

it('requires a second confirmation, previews by backup id and applies only the issued token', async () => {
  api.uninstallHistory.mockResolvedValueOnce([row]).mockResolvedValueOnce([{ ...row, status: 'restored', can_restore: false }]);
  api.previewAction.mockResolvedValueOnce(preview);
  render(<Storage />);
  openHistory();
  fireEvent.click(await screen.findByText('uninstall_review.restore'));
  expect(api.previewAction).toHaveBeenCalledWith('safe-id', 'restore');
  expect(await screen.findByText('original key')).toBeTruthy();
  expect(screen.getByText('original backup')).toBeTruthy();
  expect(api.applyAction).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText('uninstall_review.confirm_restore'));
  await waitFor(() => expect(api.applyAction).toHaveBeenCalledWith('permit'));
  expect(await screen.findByText(/uninstall_review.restored/)).toBeTruthy();
  expect(screen.queryByText('uninstall_review.restore')).toBeNull();
});

it('keeps successful restore distinct from refresh failure and prevents replay', async () => {
  api.uninstallHistory.mockResolvedValueOnce([row]).mockRejectedValueOnce(new Error('history offline'));
  api.previewAction.mockResolvedValueOnce(preview);
  render(<Storage />);
  openHistory();
  fireEvent.click(await screen.findByText('uninstall_review.restore'));
  fireEvent.click(await screen.findByText('uninstall_review.confirm_restore'));
  expect((await screen.findByRole('alert')).textContent).toContain('history offline');
  expect(screen.queryByText('uninstall_review.restore')).toBeNull();
  expect(screen.getByText(/uninstall_review.restored/)).toBeTruthy();
});

it('keeps a successful rescan visible despite a refresh failure; Esc revokes its ticket', async () => {
  api.uninstallHistory.mockResolvedValueOnce([{ ...row, backup: null, can_rescan: true }])
    .mockRejectedValueOnce(new Error('refresh failed'));
  api.rescanLeftovers.mockResolvedValueOnce({ kind: 'done', token: 'scan', candidates: [], warning: 'scan result' });
  render(<Storage />);
  openHistory();
  fireEvent.click(await screen.findByText('uninstall_review.rescan'));
  expect(await screen.findByText(/refresh failed/)).toBeTruthy();
  expect(screen.getByText('scan result')).toBeTruthy();
  fireEvent.keyDown(window, { key: 'Escape' });
  expect(api.revokeReview).toHaveBeenCalledWith('scan');
});

it('paginates, isolates corrupt rows and leaves legacy backups read-only', async () => {
  const entries = Array.from({ length: 21 }, (_, i) => ({ ...row, id: String(i), name: 'App ' + i }));
  api.uninstallHistory.mockResolvedValueOnce(entries).mockResolvedValueOnce([
    { ...entries[20], installation_id: null }, { id: 'invalid', status: 'corrupt' },
  ]);
  render(<Storage />);
  openHistory();
  fireEvent.click(await screen.findByText('uninstall_review.next'));
  expect(await screen.findByText(/App 20/)).toBeTruthy();
  expect(api.uninstallHistory).toHaveBeenLastCalledWith(20, 21);
  expect(screen.getByText(/uninstall_review.corrupt/)).toBeTruthy();
  expect(screen.queryByText('uninstall_review.restore')).toBeNull();
  expect(screen.queryByText('uninstall_review.delete_backup')).toBeNull();
});

it('walks a renamed macOS CLI restore without exposing actions on its external neighbor', async () => {
  const [managed, external] = macHistory;
  api.uninstallHistory.mockResolvedValueOnce([managed, external]).mockResolvedValueOnce([
    { ...managed, status: 'restored', can_restore: false }, external,
  ]);
  api.previewAction.mockResolvedValueOnce({ token: 'restore-managed-only', target: managed.target, detail: 'managed backup' });
  render(<Storage />);
  openHistory();
  const owned = (await screen.findByText(managed.target)).closest('section')!;
  const neighbor = screen.getByText(external.target).closest('section')!;
  expect(within(neighbor).queryByRole('button')).toBeNull();
  expect(within(owned).queryByText('uninstall_review.delete_backup')).toBeNull();
  fireEvent.click(within(owned).getByRole('button', { name: 'uninstall_review.restore' }));
  expect(api.previewAction).toHaveBeenCalledExactlyOnceWith(managed.id, 'restore');
  expect(await screen.findByText('managed backup')).toBeTruthy();
  expect(api.applyAction).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText('uninstall_review.confirm_restore'));
  await waitFor(() => expect(api.applyAction).toHaveBeenCalledExactlyOnceWith('restore-managed-only'));
  expect(await screen.findByText('uninstall_review.restored')).toBeTruthy();
  expect(screen.getByText(external.target)).toBeTruthy();
  expect(screen.queryByRole('button', { name: 'uninstall_review.restore' })).toBeNull();
});

it('copies the exact visible backup path and reports success without asking for a recovery permit', async () => {
  const clipboard = navigator.clipboard;
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
  try {
    const backup = 'C:\\备份 路径\\original.reg';
    api.uninstallHistory.mockResolvedValueOnce([{ ...row, backup, can_rescan: true }]);
    render(<Storage />);
    openHistory();
    const section = (await screen.findByText(backup)).closest('section')!;
    expect(within(section).getByRole('button', { name: 'uninstall_review.rescan' })).toBeTruthy();
    fireEvent.click(within(section).getByRole('button', { name: 'uninstall_review.copy' }));
    await waitFor(() => expect(writeText).toHaveBeenCalledExactlyOnceWith(backup));
    expect(await within(section).findByRole('button', { name: 'common.copied' })).toBeTruthy();
    expect(within(section).queryByRole('alert')).toBeNull();
    expect(api.previewAction).not.toHaveBeenCalled();
    expect(api.applyAction).not.toHaveBeenCalled();
  } finally {
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: clipboard });
  }
});

it('does not report false clipboard success or add copy on a legacy record', async () => {
  const clipboard = navigator.clipboard;
  const execCommand = document.execCommand;
  const writeText = vi.fn().mockRejectedValue(new Error('clipboard denied'));
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
  Object.defineProperty(document, 'execCommand', { configurable: true, value: vi.fn(() => false) });
  try {
    const backup = '/backups/verified record';
    const legacy = '/backups/legacy record';
    api.uninstallHistory.mockResolvedValueOnce([{ ...row, backup }, {
      ...row, id: 'legacy', backup: legacy, installation_id: null,
    }, {
      ...row, id: 'corrupt', status: 'corrupt',
    }]);
    render(<Storage />);
    openHistory();
    const section = (await screen.findByText(backup)).closest('section')!;
    const legacySection = screen.getByText(legacy).closest('section')!;
    expect(within(legacySection).queryByRole('button')).toBeNull();
    expect(screen.getAllByRole('button', { name: 'uninstall_review.copy' })).toHaveLength(1);
    fireEvent.click(within(section).getByRole('button', { name: 'uninstall_review.copy' }));
    expect((await within(section).findByRole('alert')).textContent).toBe('uninstall_review.copy_failed');
    expect(within(section).queryByRole('status')).toBeNull();
    expect(api.previewAction).not.toHaveBeenCalled();
  } finally {
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: clipboard });
    Object.defineProperty(document, 'execCommand', { configurable: true, value: execCommand });
  }
});
