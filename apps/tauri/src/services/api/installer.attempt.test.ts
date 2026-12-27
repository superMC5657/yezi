import { expect, it, vi } from 'vitest';
import trace from '../../../../../tests/fixtures/download_order.json';
import type { DownloadProgressPayload } from '../../types';
import { cancellationStage, downloadAsset, installApp, installErrorMessage, reconciledInstallAttempts, onDownloadProgress } from './installer';

const transport = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: transport.listen }));
vi.mock('./client', () => ({ isTauri: true, tauriInvoke: transport.invoke }));
vi.mock('../api', () => ({ CMD: { downloadAsset: 'download_asset', installApp: 'install_app', downloadProgressSnapshot: 'download_progress_snapshot' } }));

it('invalidates history after an installation settles, including cancelled and failed runs', async () => {
  const changed = vi.fn();
  window.addEventListener('yezi:installation-history-changed', changed);
  try {
    let finish!: () => void;
    transport.invoke.mockImplementationOnce(() => new Promise<void>(resolve => { finish = resolve; }));
    const update = installApp('Y/App', { allowUnverified: false, mode: 'update' });
    expect(changed).not.toHaveBeenCalled();
    finish();
    await update;
    expect(changed).toHaveBeenCalledTimes(1);
    for (const error of [{ kind: 'cancelled', stage: 'installation' }, 'failed']) {
      transport.invoke.mockRejectedValueOnce(error);
      await expect(installApp('Y/App')).rejects.toBeDefined();
    }
    expect(changed).toHaveBeenCalledTimes(3);
    transport.invoke.mockResolvedValueOnce({});
    await downloadAsset('Y/App');
    expect(changed).toHaveBeenCalledTimes(3);
  } finally {
    window.removeEventListener('yezi:installation-history-changed', changed);
    transport.invoke.mockClear();
  }
});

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


it.each(['restart_required', 'install_needs_verification'])('keeps %s distinct from failure and cancellation', async kind => {
  const message = '请重新检查已安装应用';
  transport.invoke.mockRejectedValueOnce({kind, message});
  const error = await installApp('Y/App').catch(e => e);
  expect(error).toMatchObject({kind, message, attemptId: transport.invoke.mock.lastCall?.[1].attemptId});
  expect(cancellationStage(error)).toBeUndefined();
  expect(installErrorMessage(error, '')).toContain(message);
});

it('a transfer verdict alone never proves external deployment', async () => {
  transport.invoke.mockResolvedValueOnce([
    {task_id:'acme/a',attempt_id:1,state:'verified'},
    {task_id:'acme/b',attempt_id:2,state:'completed_unverified',install_reconciled:true},
    {task_id:'acme/c',attempt_id:3,state:'restart_required',install_reconciled:true},
    {task_id:'acme/d',state:'verified',install_reconciled:true},
  ]);
  expect(await reconciledInstallAttempts()).toEqual(new Map([['acme/b',2]]));
});


it('replays the common interleaved live/snapshot/command sequence through the Tauri client', async () => {
  const render = vi.fn();
  const jobs = new Map<number, {id:number, result:Promise<unknown>, ok:()=>void, fail:()=>void}>();
  let stored: DownloadProgressPayload[] = [];
  let current = 0;
  transport.invoke.mockReset().mockImplementation((cmd, args) => {
    if (cmd === 'download_progress_snapshot') return Promise.resolve(stored);
    return new Promise((ok, fail) => {
      jobs.set(current,{id:args.attemptId, result:Promise.resolve(), ok:()=>ok({verified:true}),
        fail:()=>fail({kind:'integrity_mismatch', message:'digest differs'})});
    });
  });
  transport.listen.mockReset().mockResolvedValue(() => {});
  const release = await onDownloadProgress(render);
  const send = transport.listen.mock.calls[0][1];
  try {
    for (const step of trace) {
      current=step.attempt;
      if (step.op === 'start') {
        const promise=downloadAsset(step.app);
        jobs.get(current)!.result=promise;
        continue;
      }
      const job=jobs.get(current)!;
      if (step.op==='ok' || step.op==='mismatch') {
        if (step.op==='ok') {job.ok();expect(await job.result).toMatchObject({verified:true});}
        else {job.fail();await expect(job.result).rejects.toMatchObject({kind:'integrity_mismatch',message:'digest differs'});}
        continue;
      }
      const frame: DownloadProgressPayload = {task_id:step.app,attempt_id:job.id,state:step.state as DownloadProgressPayload['state'],
        downloaded_bytes:8,total_bytes:8,speed_bytes_per_sec:0,message:'digest differs'};
      const before=render.mock.calls.length;
      if (step.op==='snapshot') {
        stored=[frame];document.dispatchEvent(new Event('visibilitychange'));
        await vi.waitFor(()=>expect(render.mock.calls.length).toBe(before+1));
      } else send({payload:frame});
      expect(render).toHaveBeenCalledTimes(before+(step.retired ? 0 : 1));
      if (!step.retired) expect(render).toHaveBeenLastCalledWith(frame);
    }
  } finally {release();}
});

it('late grouped startup never overwrites live progress or reattaches an older attempt', async () => {
  const jobs = new Map<string, { attempt: number; finish(): void }>();
  transport.invoke.mockReset().mockImplementation((cmd, args) => {
    expect(cmd).toBe('download_asset');
    return new Promise<void>(finish => jobs.set(args.appId, { attempt: args.attemptId, finish }));
  });
  transport.listen.mockReset().mockResolvedValue(() => {});
  const one = downloadAsset('start/a');
  const two = downloadAsset('start/b');
  const three = downloadAsset('start/c');
  const oldA = jobs.get('start/a')!;
  const frame = (task_id: string, downloaded_bytes: number, attempt_id = jobs.get(task_id)!.attempt):
    DownloadProgressPayload => ({
      task_id, attempt_id, state: 'downloading', total_bytes: 100, speed_bytes_per_sec: 0, downloaded_bytes,
    });
  let finishStartup!: (frames: DownloadProgressPayload[]) => void;
  const pending = new Promise<DownloadProgressPayload[]>(resolve => { finishStartup = resolve; });
  const show = vi.fn();
  const dispose = await onDownloadProgress(show, pending);
  try {
    const dispatch = transport.listen.mock.calls[0][1];
    dispatch({ payload: frame('start/b', 90) });
    oldA.finish();
    await one;
    const retry = downloadAsset('start/a');
    dispatch({ payload: frame('start/a', 60) });
    finishStartup([frame('start/a', 10, oldA.attempt), frame('start/b', 11), frame('start/c', 37)]);
    await pending;
    await vi.waitFor(() => expect(show.mock.calls.map(([item]) => [item.task_id, item.downloaded_bytes]))
      .toEqual([['start/b', 90], ['start/a', 60], ['start/c', 37]]));
    for (const job of jobs.values()) job.finish();
    await Promise.all([retry, two, three]);
    expect(transport.invoke.mock.calls.map(([cmd]) => cmd)).toEqual(Array(4).fill('download_asset'));
  } finally { dispose(); }
});

it('sends the same displayed release on download, install and update', async () => {
  const target = {app_id:'yetone/cumora', repo: 'yetone/cumora-releases', id: '494102258', tag: 'v0.21.1', assets: {'setup.exe':'proof'}};
  transport.invoke.mockClear().mockResolvedValue({});
  await downloadAsset('yetone/cumora', 'setup.exe', target);
  for (const mode of ['install', 'update'] as const) {
    await installApp('yetone/cumora', { assetName: 'setup.exe', allowUnverified: false, mode, expectedVersion: target.tag, releaseTarget: target });
  }
  expect(transport.invoke).toHaveBeenCalledTimes(3);
  for (const [,args] of transport.invoke.mock.calls) {
    expect(args).toMatchObject({appId:'yetone/cumora', releaseTarget:target, assetName:'setup.exe'});
  }
});
