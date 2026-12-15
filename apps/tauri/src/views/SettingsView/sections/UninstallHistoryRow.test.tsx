import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { UninstallHistoryRow } from './UninstallHistoryRow';

const api = vi.hoisted(() => ({ uninstallHistory: vi.fn(), restoreRegistryBackup: vi.fn(), rescanLeftovers: vi.fn() }));
vi.mock('../../../services/api', () => ({ tauriApi: api }));
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
afterEach(cleanup);

it('requires a second confirmation and only sends the backup id', async () => {
  const row = { id: 'safe-id', name: 'App', backup: 'C:\\backup.reg', target: 'HKCU\\Software\\App', created: 1000 };
  api.uninstallHistory.mockResolvedValueOnce([{ ...row, status: 'removed' }]).mockResolvedValueOnce([{ ...row, status: 'restored' }]);
  api.restoreRegistryBackup.mockResolvedValueOnce(undefined);
  render(<UninstallHistoryRow />);
  fireEvent.click(screen.getByText('uninstall_review.history'));
  fireEvent.click(await screen.findByText('uninstall_review.restore'));
  expect(api.restoreRegistryBackup).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText('uninstall_review.confirm_restore'));
  await waitFor(() => expect(api.restoreRegistryBackup).toHaveBeenCalledWith('safe-id'));
  expect(await screen.findByText(/uninstall_review.restored/)).toBeTruthy();
  expect(screen.queryByText('uninstall_review.restore')).toBeNull();
});
