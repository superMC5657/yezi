import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  TRENDS_CACHE_MAX_ENTRIES,
  clearTrendsCache,
  readTrendsCache,
  sweepExpiredTrendsCache,
  writeTrendsCache,
} from './cache';
import {
  TREND_ENRICH_CACHE_MAX_ENTRIES,
  TREND_ENRICH_MAX_TOTAL,
  clearTrendEnrichCache,
  enrichTrendRepos,
  putTrendEnrichMemory,
  snapshotTrendEnrichCache,
  sweepExpiredTrendEnrichCache,
} from './enrich';
import { tauriApi } from '../api';
import type { TrendRepo } from '../../types';
import { makeTrendRepo, makeEnrichedApp } from '../../views/test-utils/trendFixture';

describe('内存有界 FIFO', () => {
  beforeEach(() => {
    clearTrendsCache();
    clearTrendEnrichCache();
    vi.restoreAllMocks();
  });
  afterEach(() => {
    clearTrendsCache();
    clearTrendEnrichCache();
    vi.restoreAllMocks();
  });

  it('trendsCache 写时 FIFO 删最旧，上限 200', () => {
    expect(TRENDS_CACHE_MAX_ENTRIES).toBe(200);
    for (let i = 0; i < 201; i += 1) {
      writeTrendsCache(`weekly|k${i}|`, { repos: [makeTrendRepo({ id: `acme/r${i}` })] });
    }
    expect(readTrendsCache('weekly|k0|', 'weekly')).toBeUndefined();
    expect(readTrendsCache('weekly|k200|', 'weekly')).toBeDefined();
  });

  it('trendEnrichCache 经单一 put 入口裁剪至 600', () => {
    expect(TREND_ENRICH_CACHE_MAX_ENTRIES).toBe(600);
    const bulk: Record<string, ReturnType<typeof makeEnrichedApp>> = {};
    for (let i = 0; i < 601; i += 1) {
      bulk[`acme/r${i}`] = makeEnrichedApp({ id: `acme/r${i}` });
    }
    putTrendEnrichMemory(bulk);
    const snap = snapshotTrendEnrichCache();
    expect(Object.keys(snap).length).toBeLessThanOrEqual(600);
    expect(snap['acme/r0']).toBeUndefined();
  });

  it('切榜 sweep 顺手清过期，不用 timer', () => {
    writeTrendsCache('weekly|sweep|', { repos: [makeTrendRepo({ id: 'acme/sweep' })] });
    const realNow = Date.now();
    vi.spyOn(Date, 'now').mockReturnValue(realNow + 13 * 3600 * 1000);
    sweepExpiredTrendsCache();
    sweepExpiredTrendEnrichCache();
    vi.spyOn(Date, 'now').mockReturnValue(realNow);
    expect(readTrendsCache('weekly|sweep|', 'weekly')).toBeUndefined();
  });
});

describe('时钟钳制', () => {
  beforeEach(() => {
    clearTrendsCache();
    vi.restoreAllMocks();
  });
  afterEach(() => {
    clearTrendsCache();
    vi.restoreAllMocks();
  });

  it('elapsed<0 按过期（时钟回拨不返 stale）', () => {
    const future = Date.now() + 60_000;
    vi.spyOn(Date, 'now').mockReturnValueOnce(future);
    writeTrendsCache('weekly|clock|', { repos: [makeTrendRepo({ id: 'acme/clock' })] });
    expect(readTrendsCache('weekly|clock|', 'weekly')).toBeUndefined();
  });
});

describe('单批量 40 上限', () => {
  beforeEach(() => {
    clearTrendsCache();
    clearTrendEnrichCache();
    vi.restoreAllMocks();
  });
  afterEach(() => {
    clearTrendsCache();
    clearTrendEnrichCache();
    vi.restoreAllMocks();
  });

  it('单次 enrich 上限 40 仓', () => {
    expect(TREND_ENRICH_MAX_TOTAL).toBe(40);
  });

  it('45 仓单次请求 40，超量留占位不置空', async () => {
    const calls: number[] = [];
    vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (repos) => {
      calls.push(repos.length);
      return repos.map((r) => makeEnrichedApp({ id: `${r.owner}/${r.repo}` }));
    });
    const repos: TrendRepo[] = [];
    for (let i = 0; i < 45; i += 1) {
      repos.push(makeTrendRepo({ id: `acme/r${i}` }));
    }
    const out = await enrichTrendRepos(repos);
    expect(calls).toEqual([40]);
    expect(out.size).toBe(40);
    expect(out.has('acme/r40')).toBe(false);
    expect(out.has('acme/r44')).toBe(false);
  });

  it('整批失败即整批缺席，不抛错', async () => {
    vi.spyOn(tauriApi, 'enrichTrendRepos').mockRejectedValue(new Error('batch down'));
    const repos: TrendRepo[] = [];
    for (let i = 0; i < 25; i += 1) {
      repos.push(makeTrendRepo({ id: `acme/s${i}` }));
    }
    const out = await enrichTrendRepos(repos);
    expect(out.size).toBe(0);
  });
});
