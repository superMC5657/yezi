import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  clearTrendsCache,
  readTrendsCache,
  writeTrendsCache,
} from './cache';
import { fetchTrendsResult } from '../trends';
import { tauriApi } from '../api';
import { trendBoardResponseFixture } from '../../views/test-utils/trendFixture';

describe('trends L1 内存缓存与后端桥接', () => {
  beforeEach(() => {
    clearTrendsCache();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    clearTrendsCache();
    vi.restoreAllMocks();
  });

  it('未命中调后端 getTrendBoard 并写入 L1，二次命中零 IPC；forceRefresh 穿透 L1', async () => {
    const spy = vi
      .spyOn(tauriApi, 'getTrendBoard')
      .mockResolvedValue(trendBoardResponseFixture());

    const res1 = await fetchTrendsResult('weekly', { language: 'Python' });
    expect(res1.status).toBe('ok');
    expect(res1.stale).toBe(false);
    expect(res1.repos[0]?.starsGained).toBe(1234);
    expect(spy).toHaveBeenCalledTimes(1);
    expect(spy).toHaveBeenCalledWith('weekly', { language: 'Python' });

    const res2 = await fetchTrendsResult('weekly', { language: ' Python ' });
    expect(res2.repos).toHaveLength(3);
    expect(spy).toHaveBeenCalledTimes(1);

    const res3 = await fetchTrendsResult('weekly', { language: 'Python', forceRefresh: true });
    expect(res3.status).toBe('ok');
    expect(spy).toHaveBeenCalledTimes(2);
    expect(spy).toHaveBeenLastCalledWith('weekly', { language: 'Python', forceRefresh: true });
  });

  it('新仓榜强刷回退旧页可展示，但不会延长原榜单的 12 小时有效期', async () => {
    const start = Date.now();
    const now = vi.spyOn(Date, 'now').mockReturnValue(start);
    const fetch = vi.spyOn(tauriApi, 'getTrendBoard')
      .mockResolvedValueOnce(trendBoardResponseFixture())
      .mockResolvedValueOnce(trendBoardResponseFixture({ stale: true }))
      .mockResolvedValueOnce(trendBoardResponseFixture());
    const first = await fetchTrendsResult('new');
    now.mockReturnValue(start + 11 * 60 * 60 * 1000);
    const fallback = await fetchTrendsResult('new', { forceRefresh: true });
    expect(fallback.stale).toBe(true);
    expect(fallback.repos).toEqual(first.repos);
    now.mockReturnValue(start + 12 * 60 * 60 * 1000);
    expect((await fetchTrendsResult('new')).stale).toBe(false);
    expect(fetch).toHaveBeenCalledTimes(3);
  });

  it('增量周期以核心返回为准，L1 命中时沿用', async () => {
    const fetch = vi.spyOn(tauriApi, 'getTrendBoard')
      .mockResolvedValue(trendBoardResponseFixture({ growth_period: 'today' }));
    expect((await fetchTrendsResult('healthy')).growthPeriod).toBe('today');
    expect((await fetchTrendsResult('healthy')).growthPeriod).toBe('today');
    expect(fetch).toHaveBeenCalledTimes(1);
  });

  it('旧榜附带失败原因时仍作为可展示的旧榜，不进入错误态', async () => {
    vi.spyOn(tauriApi, 'getTrendBoard').mockResolvedValue(
      trendBoardResponseFixture({ stale: true, error_kind: 'rate-limited', cached_at: 1 }),
    );
    const result = await fetchTrendsResult('weekly');
    expect(result).toMatchObject({ status: 'ok', stale: true });
    expect(result.repos.length).toBeGreaterThan(0);
  });

  it('后端返回陈旧降级（stale: true）时不写入 L1 缓存', async () => {
    const spy = vi
      .spyOn(tauriApi, 'getTrendBoard')
      .mockResolvedValueOnce(trendBoardResponseFixture({ stale: true }))
      .mockResolvedValueOnce(trendBoardResponseFixture({ stale: false }));

    const res1 = await fetchTrendsResult('weekly');
    expect(res1.status).toBe('ok');
    expect(res1.stale).toBe(true);
    expect(readTrendsCache('weekly||', 'weekly')).toBeUndefined();

    const res2 = await fetchTrendsResult('weekly');
    expect(res2.stale).toBe(false);
    expect(spy).toHaveBeenCalledTimes(2);
  });

  it('后端返回 error 或 IPC 异常时不写 L1 缓存', async () => {
    const spy = vi
      .spyOn(tauriApi, 'getTrendBoard')
      .mockResolvedValueOnce({ repos: [], growth_period: 'today', status: 'error', error_kind: 'rate-limited', stale: false })
      .mockRejectedValueOnce(new Error('ipc down'));

    const err1 = await fetchTrendsResult('rising');
    expect(err1).toEqual({ repos: [], status: 'error', errorKind: 'rate-limited', stale: false });
    expect(readTrendsCache('rising||', 'rising')).toBeUndefined();

    const err2 = await fetchTrendsResult('rising');
    expect(err2).toEqual({ repos: [], status: 'error', errorKind: 'unavailable', stale: false });
    expect(spy).toHaveBeenCalledTimes(2);
  });

  it('writeTrendsCache / readTrendsCache 独立读写一致', () => {
    writeTrendsCache('daily||', {
      repos: [{ id: 'test/repo', name: 'test/repo', owner: 'test', repo: 'repo', stars: 10 }],
    });
    expect(readTrendsCache('daily||', 'daily')?.repos).toHaveLength(1);
    clearTrendsCache();
    expect(readTrendsCache('daily||', 'daily')).toBeUndefined();
  });
});
