import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import i18n from '../../i18n';
import type { DownloadTaskItem } from '../../types';
import { DownloadTaskRow } from './DownloadTaskRow';

afterEach(cleanup);
const task: DownloadTaskItem = {
  appId: 'org/tool', rawAppId: 'Org/Tool', appName: 'Tool', assetName: 'tool.zip', mode: 'install',
  startedAt: 1, downloadedBytes: 0, totalBytes: 0, speedBytesPerSec: 0, status: 'cancelled',
  cancellationStage: 'authorization',
};

it('renders the same saved cancellation in the current locale, including after reopening', async () => {
  await i18n.changeLanguage('en-US');
  const renderTask = () => render(<DownloadTaskRow task={task} apps={[]} />);
  const view = renderTask();
  const english = i18n.t('toast.authorization_cancelled');
  expect(screen.getByText(english)).toBeTruthy();
  await act(async () => { await i18n.changeLanguage('zh-CN'); });
  const chinese = i18n.t('toast.authorization_cancelled');
  expect(chinese).not.toBe(english);
  expect(screen.getByText(chinese)).toBeTruthy();
  expect(screen.queryByText(english)).toBeNull();
  view.unmount();
  renderTask();
  expect(screen.getByText(chinese)).toBeTruthy();
});

it('exposes the full unspaced diagnostic and the existing detail action to the keyboard', () => {
  const open = vi.fn();
  const message = 'Missing dependency: /' + 'long_component/'.repeat(100);
  render(<DownloadTaskRow task={{ ...task, status: 'error', message }} apps={[]} onOpenDetail={open} />);
  expect(screen.getByRole('alert').textContent).toBe(message);
  const detail = screen.getByRole('button', { name: 'Tool' });
  detail.focus();
  fireEvent.keyDown(detail, { key: 'Enter' });
  expect(open).toHaveBeenCalledExactlyOnceWith('Org/Tool');
});
