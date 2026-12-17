import { expect, it, vi } from 'vitest';
import type { DownloadProgressPayload } from '../../types';
import { cancellationStage, downloadAsset, installApp, onDownloadProgress } from './installer';

const transport = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: transport.listen }));
vi.mock('./client', () => ({ isTauri: true, tauriInvoke: transport.invoke }));
vi.mock('../api', () => ({ CMD: { downloadAsset: 'download_asset', installApp: 'install_app' } }));

it('preserves typed cancellations through the install bridge and releases the app for retry', async () => {
  const receipt = { kind: 'cancelled', stage: 'authorization' };
  transport.invoke.mockRejectedValueOnce(receipt).mockRejectedValueOnce('取消纳管或检查软件包');
  expect(await installApp('Y/App').catch(cancellationStage)).toBe('authorization');
  expect(await installApp('y/app').catch(cancellationStage)).toBeUndefined();
  transport.invoke.mockClear();
});

it('drops late events after completion and during a retry of the same app', async () => {
  const render = vi.fn();
  await onDownloadProgress(render);
  const deliver = (attempt_id: number) => {
    const payload: DownloadProgressPayload = {
      task_id: 'x/app', attempt_id, state: 'verifying', downloaded_bytes: 10,
      total_bytes: 10, speed_bytes_per_sec: 0,
    };
    transport.listen.mock.calls[0][1]({ payload });
  };
  let finish!: () => void;
  transport.invoke.mockImplementation(() => new Promise<void>((resolve) => { finish = resolve; }));
  const first = downloadAsset('X/App');
  const firstId = transport.invoke.mock.calls[0][1].attemptId;
  deliver(firstId);
  expect(render).toHaveBeenCalledTimes(1);
  finish();
  await first;
  deliver(firstId);
  const retry = downloadAsset('x/app');
  deliver(firstId);
  expect(render).toHaveBeenCalledTimes(1);
  deliver(transport.invoke.mock.calls[1][1].attemptId);
  expect(render).toHaveBeenCalledTimes(2);
  finish();
  await retry;
});
