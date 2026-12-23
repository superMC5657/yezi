import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { usePaginatedFeed } from './usePaginatedFeed';

type Row = { id: string; label?: string };
type Reply = { items: Row[]; has_more: boolean; total: number };
const key = (row: Row) => row.id;
const reply = (ids: string[], has_more = false): Reply => ({ items: ids.map(id => ({ id })), has_more, total: 200 });
function deferred() {
  let resolve!: (value: Reply) => void;
  let reject!: (issue: unknown) => void;
  const promise = new Promise<Reply>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

describe('usePaginatedFeed', () => {
  it.each(['success', 'failure'] as const)('ignores an old successful or failed page (%s) after scope replacement', async (outcome) => {
    const early = deferred();
    const load = vi.fn((scope, page) => page === 2 ? early.promise : Promise.resolve(reply([scope], scope === 'A')));
    const { result, rerender } = renderHook(
      ({ scope }) => usePaginatedFeed({ scope, itemKey: key, load: (page) => load(scope, page) }),
      { initialProps: { scope: 'A' } },
    );
    await waitFor(() => expect(result.current.hasMore).toBe(true));
    act(() => {
      result.current.loadMore();
      result.current.loadMore();
    });
    expect(load.mock.calls).toEqual([['A', 1], ['A', 2]]);
    rerender({ scope: 'B' });
    await waitFor(() => expect(result.current.items).toEqual([{ id: 'B' }]));
    await act(async () => {
      if (outcome === 'success') early.resolve(reply(['late A'], true));
      else early.reject(new Error('old page'));
    });
    expect(result.current.items).toEqual([{ id: 'B' }]);
    expect(result.current.hasMore).toBe(false);
    expect(result.current.error).toBe(false);
    expect(result.current.loading).toBe(false);
  });

  it('retries the failed page, preserves order, deduplicates, and advances through a fully overlapping page', async () => {
    const load = vi.fn<(page: number) => Promise<Reply>>()
      .mockResolvedValueOnce(reply(['a', 'b', 'a'], true))
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValueOnce(reply(['a', 'b'], true))
      .mockResolvedValueOnce(reply(['b', 'c'], false));
    const { result } = renderHook(() => usePaginatedFeed({ scope: 'feed', itemKey: key, load }));
    await waitFor(() => expect(result.current.items).toEqual([{ id: 'a' }, { id: 'b' }]));
    act(result.current.loadMore);
    await waitFor(() => expect(result.current.error).toBe(true));
    act(result.current.loadMore);
    expect(load.mock.calls.map(([page]) => page)).toEqual([1, 2]);
    act(result.current.retry);
    await waitFor(() => expect(result.current.loading).toBe(false));
    act(result.current.loadMore);
    await waitFor(() => expect(result.current.items).toEqual([{ id: 'a' }, { id: 'b' }, { id: 'c' }]));
    expect(load.mock.calls.map(([page]) => page)).toEqual([1, 2, 2, 3]);
    expect(result.current.hasMore).toBe(false);
  });

  it('preserves local capacity for rehydration and append, resets for an altered prefix or query', () => {
    const items = Array.from({ length: 40 }, (_, i) => ({ id: String(i) }));
    const { result, rerender } = renderHook(
      ({ scope, items }: { scope: string; items: Row[] }) => usePaginatedFeed({ scope, items, itemKey: key, pageSize: 20 }),
      { initialProps: { scope: 'first', items } },
    );
    act(result.current.loadMore);
    expect(result.current.localVisible).toBe(40);
    expect(result.current.hasMore).toBe(false);
    const appended = [...items.map(row => ({ ...row, label: 'rehydrated' })), { id: '41' }];
    rerender({ scope: 'first', items: appended });
    expect(result.current.localVisible).toBe(40);
    expect(result.current.hasMore).toBe(true);
    const reordered = [...appended].reverse();
    rerender({ scope: 'first', items: reordered });
    expect(result.current.localVisible).toBe(20);
    act(result.current.loadMore);
    rerender({ scope: 'second', items: reordered });
    expect(result.current.localVisible).toBe(20);
  });

  it('starts again at page 1 after leaving a scope while its initial reply is pending', async () => {
    const prior = deferred();
    const load = vi.fn<(page: number) => Promise<Reply>>()
      .mockReturnValueOnce(prior.promise)
      .mockResolvedValueOnce(reply(['new']));
    const initialProps: { scope: string | null } = { scope: 'category' };
    const { result, rerender } = renderHook(
      ({ scope }: { scope: string | null }) => usePaginatedFeed({ scope, itemKey: key, load }),
      { initialProps },
    );
    rerender({ scope: null });
    expect(result.current.loading).toBe(false);
    rerender({ scope: 'category' });
    await waitFor(() => expect(result.current.items).toEqual([{ id: 'new' }]));
    await act(async () => prior.resolve(reply(['late'])));
    expect(result.current.items).toEqual([{ id: 'new' }]);
    expect(load.mock.calls.map(([page]) => page)).toEqual([1, 1]);
  });
});
