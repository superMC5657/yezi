import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import type { AppSummary } from '../../types';

const wire = vi.hoisted(() => {
  const commands: { cmd: string; args: { ids: string[]; forceRefresh: boolean } }[] = [];
  const pending: (() => void)[] = [];
  const stats = { active: 0, peak: 0 };
  let retry = false;
  const invoke = vi.fn(async (cmd: string, args: { ids: string[]; forceRefresh: boolean }) => {
    if (cmd !== 'get_platforms_lite_batch') return undefined;
    commands.push({ cmd, args });
    stats.active++;
    stats.peak = Math.max(stats.peak, stats.active);
    await new Promise<void>(r => pending.push(r));
    stats.active--;
    return args.ids.map(id => {
      const input_ids = [id];
      if (!retry && id.endsWith('/cached-release')) {
        return { id, input_ids, outcome: 'temporary_other', result: { id, platforms: ['macos'], is_stale: true, from_cache: true } };
      }
      if (!retry && id.endsWith('/limited')) return { id, input_ids, outcome: 'temporary_other', error: 'REST rate limited' };
      if (!retry && id.endsWith('/error')) return { id, input_ids, outcome: 'temporary_other', error: 'fixture row failed' };
      const platforms = id.endsWith('/other') || (!retry && id.endsWith('/stale')) ? [] : ['linux'];
      const is_stale = !retry && id.endsWith('/stale');
      const outcome = is_stale ? 'temporary_other' : platforms.length ? 'known' : 'confirmed_other';
      return { id, input_ids, outcome, result: { id, platforms, is_stale } };
    });
  });
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = { invoke };
  return { commands, pending, stats, invoke, allowRetry: (value: boolean) => { retry = value; } };
});

import { usePlatformBackfill } from './usePlatformBackfill';
import { isSharedRepoConfirmedOther, peekFreshRepoCard, recordSharedConfirmedOthers } from '../../services/repoEnrichCache';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  wire.commands.length = 0;
  wire.pending.length = 0;
  wire.stats.active = 0;
  wire.stats.peak = 0;
  wire.allowRetry(false);
});

function row(id: string, platforms: string[] = []): AppSummary {
  const [owner, repo] = id.split('/');
  return {
    id, name: repo ?? id, owner: owner ?? id, repo: repo ?? id,
    icon: '', icon_bg: '', description: '', stars: 0, forks: 0,
    license: '', latest_version: '1.0.0', category: 'dev', category_name: '',
    is_verified: false, forge: 'github', forge_host: 'github.com', homepage: null, platforms,
  };
}

function launch(rows: AppSummary[]) {
  const patchPlatforms = vi.fn();
  const searchSeqRef = { current: 1 };
  const deps = {
    catalogLists: {
      apps: [], onlineApps: [], recentlyViewedApps: [], patchPlatforms,
      appsRef: { current: [] }, onlineAppsRef: { current: [] }, recentsRef: { current: [] },
    },
    searchSeqRef,
  };
  const hook = renderHook(() => usePlatformBackfill(deps));
  act(() => hook.result.current.lazyBackfillPlatforms(rows, searchSeqRef.current));
  return { hook, patchPlatforms, searchSeqRef };
}

async function openBatch(size: number) {
  await waitFor(() => expect(wire.pending).toHaveLength(size));
  await act(async () => { for (const release of wire.pending.splice(0)) release(); });
}

it('twenty distinct missing rows cross the real WebView IPC adapter exactly once', async () => {
  const fetch = vi.fn();
  vi.stubGlobal('fetch', fetch);
  const rows = Array.from({ length: 20 }, (_, i) => row(`wire22-distinct/r-${i}`));
  const { patchPlatforms } = launch(rows);
  await openBatch(1);
  expect(wire.commands).toEqual([{
    cmd: 'get_platforms_lite_batch',
    args: { ids: rows.map(r => r.id), forceRefresh: false },
  }]);
  expect(patchPlatforms).toHaveBeenCalledOnce();
  expect([...patchPlatforms.mock.calls[0][0].keys()]).toEqual(rows.map(r => r.id));
  expect(fetch).not.toHaveBeenCalled();
  console.log(JSON.stringify({ case: 'twenty_distinct_missing', ipc: wire.commands.length, keys: 20 }));
});

it('dedupes aliases and manually refreshes only stale/failed rows, skipping confirmed empty and cache hits', async () => {
  const prefix = 'wire22-mixed';
  recordSharedConfirmedOthers([`${prefix}/cached`]);
  const rows = [
    row(`${prefix}/duplicate`), row(`${prefix}/DUPLICATE`), row('  '),
    row(`${prefix}/known`, ['windows']), row(`${prefix}/cached`),
    row(`${prefix}/other`), row(`${prefix}/stale`), row(`${prefix}/error`),
  ];
  const { hook, patchPlatforms, searchSeqRef } = launch(rows);
  await openBatch(1);
  expect(wire.commands[0].args.ids).toEqual(['duplicate', 'other', 'stale', 'error'].map(key => `${prefix}/${key}`));
  expect([...patchPlatforms.mock.calls[0][0].keys()]).toEqual([`${prefix}/duplicate`]);
  expect(hook.result.current.platformResolvedOtherIds).toEqual(new Set(['cached', 'other', 'stale', 'error'].map(k => `${prefix}/${k}`)));

  // Keep the successfully patched row in the visible list at its authoritative value.
  rows[0].platforms = ['linux'];
  rows[1].platforms = ['linux'];
  wire.allowRetry(true);
  act(() => {
    ++searchSeqRef.current;
    hook.result.current.lazyBackfillPlatforms(rows, searchSeqRef.current);
  });
  expect(wire.commands).toHaveLength(1);
  act(() => hook.result.current.lazyBackfillPlatforms(rows, searchSeqRef.current, true));
  await openBatch(1);
  expect(wire.commands[1].args.forceRefresh).toBe(true);
  expect(wire.commands[1].args.ids).toEqual(['stale', 'error'].map(key => `${prefix}/${key}`));
  expect([...patchPlatforms.mock.calls[1][0].keys()]).toEqual(wire.commands[1].args.ids);
  console.log(JSON.stringify({
    case: 'aliases_blank_cache_stale_failure', ipc: 1, canonical: wire.commands[0].args.ids.length,
    retry_keys: wire.commands[1].args.ids, confirmed_empty: [...hook.result.current.platformResolvedOtherIds],
  }));
});

it('keeps stale releases and rate-limited rows temporary until a manual refresh', async () => {
  const ids = ['rest/cached-release', 'rest/limited'];
  const rows = ids.map(id => row(id));
  const { hook, patchPlatforms, searchSeqRef } = launch(rows);
  await openBatch(1);
  expect(patchPlatforms).not.toHaveBeenCalled();
  expect(hook.result.current.platformResolvedOtherIds).toEqual(new Set(ids));
  for (const id of ids) {
    expect(isSharedRepoConfirmedOther(id)).toBe(false);
    expect(peekFreshRepoCard(id)).toBeUndefined();
  }
  act(() => hook.result.current.lazyBackfillPlatforms(rows, ++searchSeqRef.current));
  expect(wire.commands).toHaveLength(1);
  wire.allowRetry(true);
  act(() => hook.result.current.lazyBackfillPlatforms(rows, searchSeqRef.current, true));
  await openBatch(1);
  expect(wire.commands[1].args).toEqual({ ids, forceRefresh: true });
  expect(hook.result.current.platformResolvedOtherIds.size).toBe(0);
  expect(patchPlatforms).toHaveBeenCalledExactlyOnceWith(new Map(ids.map(id => [id, ['linux']])));
});

it.each([false, true])('allows the next search to claim a pending repo (force %s)', async (force) => {
  const id = 'overlap/app-' + String(force);
  const rows = [row(id)];
  const { hook, patchPlatforms, searchSeqRef } = launch(rows);
  await waitFor(() => expect(wire.pending).toHaveLength(1));
  searchSeqRef.current++;
  act(() => hook.result.current.lazyBackfillPlatforms(rows, searchSeqRef.current, force));
  await waitFor(() => expect(wire.pending).toHaveLength(2));
  await act(async () => { wire.pending.shift()!(); });
  expect(patchPlatforms).not.toHaveBeenCalled();
  act(() => hook.result.current.lazyBackfillPlatforms(rows, searchSeqRef.current, force));
  await openBatch(1);
  expect(wire.commands).toHaveLength(2);
  expect(patchPlatforms).toHaveBeenCalledExactlyOnceWith(new Map([[id, ['linux']]]));
});

it('does not admit a pending public batch after logout and recovery to the same visible account', async () => {
  const rows = [row('wire22-auth/public-app')];
  const { hook, patchPlatforms, searchSeqRef } = launch(rows);
  await waitFor(() => expect(wire.pending).toHaveLength(1));
  // No changed view or query; only the actual credential lifecycle changed.
  act(() => {
    window.dispatchEvent(new CustomEvent('yezi:oauth-changed'));
    window.dispatchEvent(new CustomEvent('yezi:oauth-changed', { detail: { recovered: true } }));
  });
  act(() => hook.result.current.lazyBackfillPlatforms(rows, searchSeqRef.current));
  await waitFor(() => expect(wire.pending).toHaveLength(2));
  await act(async () => { wire.pending.shift()!(); });
  expect(patchPlatforms).not.toHaveBeenCalled();
  await openBatch(1);
  expect(patchPlatforms).toHaveBeenCalledExactlyOnceWith(new Map([['wire22-auth/public-app', ['linux']]]));
  expect(wire.commands.map(({ cmd }) => cmd)).toEqual(['get_platforms_lite_batch', 'get_platforms_lite_batch']);
});

it('only backfills truncated and failed rows after a list preview', async () => {
  recordSharedConfirmedOthers(['preview/library']);
  const { hook, patchPlatforms, searchSeqRef } = launch([
    row('preview/app', ['windows']), row('preview/library'),
    row('preview/truncated'), row('preview/error'),
  ]);
  await openBatch(1);
  expect(wire.commands).toEqual([{
    cmd: 'get_platforms_lite_batch',
    args: { ids: ['preview/truncated', 'preview/error'], forceRefresh: false },
  }]);
  expect(hook.result.current.platformResolvedOtherIds).toEqual(new Set(['preview/library', 'preview/error']));
  expect([...patchPlatforms.mock.calls[0][0].keys()]).toEqual(['preview/truncated']);
  // 退避期间不带预取，普通页仍应补查新增的空行，不能重试前页失败项。
  act(() => hook.result.current.lazyBackfillPlatforms([
    row('preview/library'), row('preview/error'), row('plain/new'),
  ], searchSeqRef.current));
  await openBatch(1);
  expect(wire.commands[1].args).toEqual({ ids: ['plain/new'], forceRefresh: false });
  expect(isSharedRepoConfirmedOther('preview/error')).toBe(false);
});
