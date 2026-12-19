import { renderHook } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import type { AppSummary } from '../../types';
import { tauriApi } from '../../services/api';
import { useRowIconBackfill } from './useRowAnnotations';

const tick = () => new Promise<void>(resolve => setTimeout(resolve, 0));
const rows = (group: string, count: number) =>
  Array.from({length: count}, (_, i) => ({ id: `${group}/r${i}`, icon: '' }) as AppSummary);

it('caps overlapping row hooks at four and drops queued work when one owner leaves', async () => {
  const settled: Array<() => void> = [];
  let active = 0, peak = 0;
  const resolveCycle = vi.spyOn(tauriApi, 'restoreOrFetchIconCycle').mockImplementation(() => {
    const index = resolveCycle.mock.calls.length;
    active += 1;
    peak = Math.max(peak, active);
    return new Promise((resolve, reject) => settled.push(() => {
      active -= 1;
      if (index % 5 === 0) reject(new Error('row unavailable'));
      else resolve(null);
    }));
  });
  const leaving = renderHook(() => useRowIconBackfill(rows('old', 8)));
  const shared = [{ id:'https://github.com/Old/R0.git', icon:'' } as AppSummary, ...rows('live', 40)];
  const remaining = renderHook(() => useRowIconBackfill(shared));
  try {
    expect(resolveCycle).toHaveBeenCalledTimes(4);
    leaving.unmount();
    for (let wave = 0; wave < 20 && settled.length; wave += 1) {
      for (const release of settled.splice(0)) release();
      await tick();
    }
    expect(peak).toBe(4);
    expect(active).toBe(0);
    expect(resolveCycle.mock.calls.flat()).toEqual([...rows('old', 4), ...rows('live', 40)].map(row => row.id));
  } finally {
    remaining.unmount();
    resolveCycle.mockRestore();
  }
});
