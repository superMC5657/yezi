import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { ModalShell } from '../components/ModalShell';
import { UninstallReviewDialog } from './UninstallReviewDialog';

const { clean, open, openFolder, applyAction, showFileInFolder, openInstalledAppsSettings } = vi.hoisted(() => ({
  applyAction: vi.fn(),
  clean: vi.fn(),
  open: vi.fn(),
  openFolder: vi.fn(async () => true),
  showFileInFolder: vi.fn(async () => true),
  openInstalledAppsSettings: vi.fn(async () => true),
}));
vi.mock('../services/api', () => ({
  tauriApi: { applyAction, cleanLeftovers: clean, openLeftoverDirectory: open, openFolder,
    showFileInFolder, openInstalledAppsSettings },
}));
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
afterEach(cleanup);

const defaults = { claim: () => true, changePurge: vi.fn(), uninstall: vi.fn() };
const candidate = (target: string, id: number, can_clean = true, can_open = false) => ({
  target, id, can_clean, can_open, evidence: can_clean ? 'verified' as const : 'possible' as const,
  kind: 'directory' as const, reason: 'fixture', size_bytes: null,
});
const deb = { kind: 'confirm' as const, token: 'ticket', package: 'foo:amd64', purge: false,
  name: 'App', version: '1.0', source: 'deb', target: '/usr/bin/foo', app_id: 'x/app' };

it('only submits explicitly checked indexes and displays cleanup errors', async () => {
  clean.mockRejectedValueOnce(new Error('stale token'));
  render(<UninstallReviewDialog {...defaults} dismiss={vi.fn()} uninstall={vi.fn()} review={{
    id: 'x/app', name: 'App', outcome: { kind: 'done', items: ['data', 'cache'], candidates: [candidate('cache', 1), candidate('data', 0)], token: 'review', warning: null },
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
  render(<UninstallReviewDialog {...defaults} dismiss={vi.fn()} uninstall={uninstall} review={{
    id: 'x/app', name: 'App', outcome: deb,
  }} />);
  fireEvent.click(screen.getByText('uninstall_review.remove'));
  expect((screen.getByRole('checkbox') as HTMLInputElement).checked).toBe(false);
  expect(uninstall).toHaveBeenCalledTimes(1);
});

it('does not turn unverified folders or machine keys into selectable entries', () => {
  render(<UninstallReviewDialog {...defaults} dismiss={vi.fn()} review={{
    id: 'x/app', name: 'App', outcome: { kind: 'done', items: [], candidates: [candidate('ambiguous', 4, false), candidate('safe', 5, false, true)], read_only: ['HKLM\\Software\\App', 'C:\\App'], token: 'view', warning: null },
  }} />);
  expect(screen.getByText('ambiguous')).toBeTruthy();
  expect(screen.queryByRole('checkbox')).toBeNull();
  expect(screen.queryByText('uninstall_review.clean')).toBeNull();
  expect(screen.getAllByText('uninstall_review.open')).toHaveLength(1);
});

it('opens only a permitted candidate by scan token and id, even when a path is displayed', async () => {
  open.mockRejectedValueOnce(new Error('expired scan'));
  render(<UninstallReviewDialog {...defaults} dismiss={vi.fn()} review={{
    id: 'x/app', name: 'App', outcome: {
      kind: 'done', items: [], token: 'scan-ticket', warning: null,
      candidates: [candidate('blocked', 0, false), candidate('C:/visible/path', 7, false, true)],
    },
  }} />);
  fireEvent.click(screen.getByRole('button', { name: 'uninstall_review.open' }));
  expect(open).toHaveBeenCalledExactlyOnceWith('scan-ticket', 7);
  expect(openFolder).not.toHaveBeenCalled();
  expect(await screen.findByText(/expired scan/)).toBeTruthy();
});

it('keeps a pending cleanup single-use and does not dismiss early', async () => {
  let reject!: (e: Error) => void;
  clean.mockClear().mockImplementationOnce(() => new Promise((_, fail) => { reject = fail; }));
  const dismiss = vi.fn();
  render(<UninstallReviewDialog {...defaults} dismiss={dismiss} review={{
    id: 'x/app', name: 'App', outcome: { kind: 'done', items: ['cache'], candidates: [candidate('cache', 0)], token: 'one', warning: null },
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
  expect(screen.getByRole('alert').textContent).toContain('uninstall_review.retry');
});

it('traps Tab and Shift+Tab above the detail view, allows Esc during recalculation and restores focus', async () => {
  const under = vi.fn();
  const dismiss = vi.fn();
  let release!: () => void;
  const changePurge = vi.fn(() => new Promise<void>(resolve => { release = resolve; }));
  const view = render(<ModalShell onClose={under}><button>detail</button></ModalShell>);
  const button = screen.getByText('detail');
  button.focus();
  const overlay = render(<UninstallReviewDialog {...defaults} changePurge={changePurge}
    dismiss={dismiss} review={{ id: 'x/app', name: 'App', outcome: deb }} />);
  expect(document.activeElement).toBe(screen.getByRole('dialog', { name: 'App' }));
  const submit = screen.getByText('uninstall_review.remove') as HTMLButtonElement;
  fireEvent.keyDown(window, { key: 'Tab', shiftKey: true });
  expect(document.activeElement).toBe(submit);
  fireEvent.keyDown(window, { key: 'Tab' });
  expect(document.activeElement).toBe(screen.getByLabelText('install_confirm.close'));
  fireEvent.click(screen.getByRole('checkbox'));
  expect(changePurge).toHaveBeenCalledWith(true);
  expect(submit.disabled).toBe(true);
  fireEvent.keyDown(window, { key: 'Escape' });
  expect(dismiss).toHaveBeenCalledTimes(1);
  expect(under).not.toHaveBeenCalled();
  overlay.unmount();
  expect(document.activeElement).toBe(button);
  await act(async () => release());
  view.unmount();
});

it('keeps partial cleanup results and recovery paths across unrelated re-renders', async () => {
  clean.mockResolvedValueOnce({ cleaned: ['dir1'], failed: ['dir2 busy'], backups: ['backup1'] });
  const review = { id: 'x/app', name: 'App', outcome: { kind: 'done' as const,
    items: ['dir1', 'dir2'], token: 'scan', candidates: [candidate('dir1', 0), candidate('dir2', 1)], warning: null } };
  const overlay = render(<UninstallReviewDialog {...defaults} dismiss={vi.fn()} review={review} />);
  fireEvent.click(screen.getByLabelText('dir1'));
  fireEvent.click(screen.getByLabelText('dir2'));
  fireEvent.click(screen.getByText('uninstall_review.clean'));
  expect(await screen.findByText('dir2 busy')).toBeTruthy();
  overlay.rerender(<UninstallReviewDialog {...defaults} dismiss={vi.fn()} review={{ ...review }} />);
  expect(screen.getByRole('alert').className).toContain('is-warning');
  expect(screen.getByText('backup1')).toBeTruthy();
  expect(screen.queryByText('uninstall_review.clean')).toBeNull();
});

it('shows verification and separate inventory refresh warnings without offering another submission', () => {
  const review = {
    id: 'x/app', name: 'App', inventoryRefreshFailed: true,
    outcome: { kind: 'needs_review' as const, message: 'Package state changed' },
  };
  const view = render(<UninstallReviewDialog {...defaults} dismiss={vi.fn()} review={review} />);
  expect(screen.getByText('Package state changed')).toBeTruthy();
  expect(screen.getByText('uninstall_review.uninstall_needs_review')).toBeTruthy();
  expect(screen.getByText('uninstall_review.inventory_refresh_failed')).toBeTruthy();
  expect(screen.getAllByRole('alert').map(e => e.className).every(c => c.includes('is-warning'))).toBe(true);
  // Header and footer close controls; the rest are next steps, never another submission.
  expect(screen.getAllByRole('button').filter(b => !b.textContent?.startsWith('uninstall_review.'))).toHaveLength(2);
  view.rerender(<UninstallReviewDialog {...defaults} dismiss={vi.fn()} review={{ ...review }} />);
  expect(screen.getByText('Package state changed')).toBeTruthy();
});

it('explains a refused uninstall and offers the folder and removing the app from the list', async () => {
  const dismiss = vi.fn();
  const removeFromList = vi.fn(async () => {});
  render(<UninstallReviewDialog {...defaults} dismiss={dismiss} removeFromList={removeFromList} review={{
    id: 'x/app', name: 'App', target: 'D:\\Tools\\App\\app.exe', blocked: true,
    outcome: { kind: 'needs_review', message: 'No official uninstaller' },
  }} />);
  expect(screen.getByText('uninstall_review.cannot_remove')).toBeTruthy();
  expect(screen.getByText('No official uninstaller')).toBeTruthy();
  fireEvent.click(screen.getByText('uninstall_review.open_location'));
  expect(showFileInFolder).toHaveBeenCalledWith('D:\\Tools\\App\\app.exe');
  await act(async () => fireEvent.click(screen.getByText('uninstall_review.remove_from_list')));
  expect(removeFromList).toHaveBeenCalledWith('x/app');
  expect(dismiss).toHaveBeenCalledWith(true);
});

it('keeps a partial uninstall warning even while showing the optional cleanup receipt', async () => {
  clean.mockResolvedValueOnce({ cleaned: ['cache'], failed: [], backups: [] });
  const review = { id: 'x/app', name: 'App', outcome: { kind: 'done' as const,
    items: ['cache'], token: 'scan', candidates: [candidate('cache', 0)], warning: 'Shortcut cleanup pending' } };
  render(<UninstallReviewDialog {...defaults} dismiss={vi.fn()} review={review} />);
  fireEvent.click(screen.getByLabelText('cache'));
  fireEvent.click(screen.getByText('uninstall_review.clean'));
  expect(await screen.findByText('uninstall_review.cleaned')).toBeTruthy();
  const alert = screen.getByRole('alert');
  expect(alert.textContent).toBe('Shortcut cleanup pending');
  expect(alert.className).toContain('is-warning');
});

it('applies only the file ticket and leaves removal for the next confirmation', async () => {
  const dismiss = vi.fn();
  const uninstall = vi.fn();
  render(<UninstallReviewDialog {...defaults} dismiss={dismiss} uninstall={uninstall} review={{
    id: 'org/jg', name: 'Tool', continueWith: 'uninstall',
    outcome: { kind: 'action', action: 'allow_removal', token: 'grant', target: 'D:/bin/jg.exe', detail: 'Tool 1' },
  }} />);
  expect(screen.getByText('D:/bin/jg.exe')).toBeTruthy();
  await act(async () => fireEvent.click(screen.getByText('uninstall_review.continue_uninstall')));
  expect(applyAction).toHaveBeenCalledWith('grant');
  expect(dismiss).toHaveBeenCalledWith(true);
  expect(uninstall).not.toHaveBeenCalled();
});

it('hands off the update ticket without a separate apply operation', async () => {
  const dismiss = vi.fn();
  applyAction.mockClear();
  render(<UninstallReviewDialog {...defaults} dismiss={dismiss} review={{
    id: 'org/jg', name: 'Tool', continueWith: 'update',
    outcome: { kind: 'action', action: 'bind_file', token: 'bind', target: 'D:/bin/jg.exe', detail: 'Tool 1' },
  }} />);
  await act(async () => fireEvent.click(screen.getByText('uninstall_review.continue_update')));
  expect(dismiss).toHaveBeenCalledWith(true);
  expect(applyAction).not.toHaveBeenCalled();
});

it('a failed manual binding cannot continue the update or replay the ticket', async () => {
  const dismiss = vi.fn();
  applyAction.mockRejectedValueOnce(new Error('expired permission'));
  render(<UninstallReviewDialog {...defaults} dismiss={dismiss} review={{
    id: 'org/jg', name: 'Tool',
    outcome: { kind: 'action', action: 'bind_file', token: 'bind', target: 'D:/bin/jg.exe', detail: 'Tool 1' },
  }} />);
  fireEvent.click(screen.getByText('uninstall_review.confirm_bind_file'));
  expect(await screen.findByText(/expired permission/)).toBeTruthy();
  expect(screen.queryByText('uninstall_review.confirm_bind_file')).toBeNull();
  fireEvent.click(screen.getByText('install_confirm.close'));
  expect(dismiss).toHaveBeenCalledWith(false);
});

it('explains exactly what an authorized external-file uninstall will move', () => {
  render(<UninstallReviewDialog {...defaults} dismiss={vi.fn()} review={{
    id: 'org/jg', name: 'Tool', outcome: {
      ...deb, app_id: 'org/jg', target: 'D:/bin/jg.exe', source: 'system_import',
      external_single_file: true, package: null,
    },
  }} />);
  expect(screen.getByText('uninstall_review.external_file_impact')).toBeTruthy();
  expect(screen.getByText('installed.confirm_uninstall')).toBeTruthy();
  expect(screen.queryByText('uninstall_review.impact')).toBeNull();
});

it('displays the official uninstaller command in confirm previews and reports false from next-step opens', async () => {
  showFileInFolder.mockResolvedValueOnce(false);
  const view = render(<UninstallReviewDialog {...defaults} dismiss={vi.fn()} review={{
    id: 'org/app', name: 'App', outcome: {
      ...deb, package: null, source: 'setup_exe', target: 'C:/App/app.exe',
      uninstaller: 'C:/App/unins000.exe /SILENT',
    },
  }} />);
  expect(screen.getByText('C:/App/unins000.exe /SILENT')).toBeTruthy();
  view.rerender(<UninstallReviewDialog {...defaults} dismiss={vi.fn()} review={{
    id: 'org/app', name: 'App', target: 'C:/App/app.exe', blocked: true,
    outcome: { kind: 'needs_review', message: 'cannot uninstall' },
  }} />);
  fireEvent.click(screen.getByRole('button', { name: 'uninstall_review.open_location' }));
  expect(await screen.findByText('uninstall_review.open_failed')).toBeTruthy();
});
