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
      if (!retry && id.endsWith('/error')) return { id, input_ids, error: 'fixture row failed' };
      const platforms = id.endsWith('/other') || (!retry && id.endsWith('/stale')) ? [] : ['linux'];
      return { id, input_ids, result: { id, platforms, is_stale: !retry && id.endsWith('/stale') } };
    });
  });
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = { invoke };
  return { commands, pending, stats, invoke, allowRetry: (value: boolean) => { retry = value; } };
});

import { usePlatformBackfill } from './usePlatformBackfill';
import { recordSharedConfirmedOthers } from '../../services/repoEnrichCache';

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

it('dedupes aliases and retries only stale/failed rows, skipping confirmed empty and cache hits', async () => {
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
  expect(hook.result.current.platformResolvedOtherIds).toEqual(new Set([`${prefix}/cached`, `${prefix}/other`]));

  // Keep the successfully patched row in the visible list at its authoritative value.
  rows[0].platforms = ['linux'];
  rows[1].platforms = ['linux'];
  wire.allowRetry(true);
  act(() => {
    ++searchSeqRef.current;
    hook.result.current.lazyBackfillPlatforms(rows, searchSeqRef.current);
  });
  await openBatch(1);
  expect(wire.commands[1].args.ids).toEqual(['stale', 'error'].map(key => `${prefix}/${key}`));
  expect([...patchPlatforms.mock.calls[1][0].keys()]).toEqual(wire.commands[1].args.ids);
  console.log(JSON.stringify({
    case: 'aliases_blank_cache_stale_failure', ipc: 1, canonical: wire.commands[0].args.ids.length,
    retry_keys: wire.commands[1].args.ids, confirmed_empty: [...hook.result.current.platformResolvedOtherIds],
  }));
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
  await openBatch(1);
  expect(patchPlatforms).not.toHaveBeenCalled();

  act(() => hook.result.current.lazyBackfillPlatforms(rows, searchSeqRef.current, true));
  await openBatch(1);
  expect(patchPlatforms).toHaveBeenCalledExactlyOnceWith(new Map([['wire22-auth/public-app', ['linux']]]));
  expect(wire.commands.map(({ cmd }) => cmd)).toEqual(['get_platforms_lite_batch', 'get_platforms_lite_batch']);
});
