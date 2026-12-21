import { useState } from 'react';
import { ModalShell } from '../../components/ModalShell';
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
  const renderTask = () => render(<DownloadTaskRow task={task} catalogById={new Map()} />);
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
  render(<DownloadTaskRow task={{ ...task, status: 'error', message }} catalogById={new Map()} onOpenDetail={open} />);
  expect(screen.getByRole('alert').textContent).toBe(message);
  const detail = screen.getByRole('button', { name: 'Tool' });
  detail.focus();
  fireEvent.keyDown(detail, { key: 'Enter' });
  expect(open).toHaveBeenCalledExactlyOnceWith('Org/Tool');
});


it('opens the same detail once by mouse or keyboard and restores keyboard focus on Escape', () => {
  const opened = vi.fn();
  function Harness() {
    const [id, setId] = useState<string>();
    return <>
      <DownloadTaskRow task={task} catalogById={new Map()} onOpenDetail={(appId) => { opened(appId); setId(appId); }} />
      {id && <ModalShell detailAppId={id} ariaLabel="Tool details" onClose={() => setId(undefined)}>Details</ModalShell>}
    </>;
  }
  render(<Harness />);
  const trigger = screen.getByRole('button', { name: 'Tool' });
  for (const method of ['mouse', 'Enter', ' ']) {
    opened.mockClear();
    trigger.focus();
    if (method === 'mouse') fireEvent.click(trigger);
    else fireEvent.keyDown(trigger, { key: method });
    expect(opened).toHaveBeenCalledExactlyOnceWith('Org/Tool');
    expect(screen.getByRole('dialog', { name: 'Tool details' })).toBe(document.activeElement);
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(document.activeElement).toBe(trigger);
  }
});

it('exposes a named indeterminate transfer, finished transfer, and error without a stale percentage', () => {
  const view = render(<DownloadTaskRow catalogById={new Map()} task={{ ...task, status: 'downloading', downloadedBytes: 8 }} />);
  const bar = screen.getByRole('progressbar');
  expect(bar.getAttribute('aria-label')).toContain(task.appName);
  expect(bar.hasAttribute('aria-valuenow')).toBe(false);
  view.rerender(<DownloadTaskRow catalogById={new Map()} task={{ ...task, status: 'installing', downloadedBytes: 8 }} />);
  expect(screen.getByRole('progressbar').getAttribute('aria-valuenow')).toBe('100');
  view.rerender(<DownloadTaskRow catalogById={new Map()} task={{ ...task, status: 'error', message: 'dependency not available' }} />);
  expect(screen.queryByRole('progressbar')).toBeNull();
  expect(screen.getByRole('alert').textContent).toBe('dependency not available');
});

it.each(['restart_required','install_needs_verification'] as const)('renders %s as pending rather than failure or retry', async status => {
  await i18n.changeLanguage('en-US');
  const recheck = vi.fn();
  render(<DownloadTaskRow task={{...task,status,cancellationStage:undefined}} catalogById={new Map()} onRetry={vi.fn()} onRecheck={recheck} />);
  expect(screen.getByText(i18n.t(`uninstall_review.${status}`))).toBeTruthy();
  expect(screen.queryByRole('alert')).toBeNull();
  expect(screen.queryByRole('button',{name:i18n.t('installed.retry_download')})).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:i18n.t('detail.install.recheck')}));
  expect(recheck).toHaveBeenCalledTimes(1);
});


it('rerenders the same verifying task in English and Chinese before the cancellation receipt', async () => {
  const language=i18n.language;
  try {
    await i18n.changeLanguage('en-US');
    const current={...task,status:'downloading' as const,isVerifying:true,downloadedBytes:8,totalBytes:8,cancellationStage:undefined};
    const view=render(<DownloadTaskRow catalogById={new Map()} task={current}/>);
    expect(screen.getByText(i18n.t('installed.download_status_verifying'))).toBeTruthy();
    await act(async()=>{await i18n.changeLanguage('zh-CN');});
    expect(screen.getByText(i18n.t('installed.download_status_verifying'))).toBeTruthy();
    view.rerender(<DownloadTaskRow catalogById={new Map()} task={task}/>);
    expect(screen.getByText(i18n.t('toast.authorization_cancelled'))).toBeTruthy();
    await act(async()=>{await i18n.changeLanguage('en-US');});
    expect(screen.getByText(i18n.t('toast.authorization_cancelled'))).toBeTruthy();
  } finally {await act(async()=>{await i18n.changeLanguage(language);});}
});

it('reuses Retry as an explicit read-only dependency action, then restores ordinary Retry', async () => {
  await i18n.changeLanguage('en-US');
  const run = vi.fn();
  const pending: DownloadTaskItem = { ...task, assetName:'tool.deb', requestedAsset:'tool.deb', status:'error',
    packageFailure:{kind:'package_command', operation:'install', stage:'system_handoff', tool:'gnome-software',
      reason_code:'dependency_details', exit_code:null, diagnostic:'Missing repair-addon',message:'Missing repair-addon',
      repair_details:'deb-repair-details:' + 'ab'.repeat(32)}};
  const view=render(<DownloadTaskRow task={pending} catalogById={new Map()} onRetry={run}/>);
  expect(screen.queryByRole('button',{name:'Retry'})).toBeNull();
  fireEvent.click(screen.getByRole('button',{name:'View missing dependency'}));
  expect(run).toHaveBeenCalledExactlyOnceWith(pending);
  view.rerender(<DownloadTaskRow task={{...pending,packageFailure:undefined,message:'Only requested dependency details'}} catalogById={new Map()} onRetry={run}/>);
  expect(screen.queryByRole('button',{name:'View missing dependency'})).toBeNull();
  expect(screen.getByRole('button',{name:'Retry'})).toBeTruthy();
});
