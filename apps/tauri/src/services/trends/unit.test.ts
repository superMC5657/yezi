/** trends L1 缓存常量/键值与 enrich 内部记忆缓存单元测试。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockInstance } from 'vitest';
import type { AppSummary } from '../../types';
import { tauriApi } from '../api';
import {
  CACHE_TTL_MS,
  buildTrendsCacheKey,
  clearTrendsCache,
  trendsBoardTtlMs,
} from './cache';
import {
  TREND_ENRICH_CACHE_TTL_MS,
  clearTrendEnrichCache,
  enrichTrendRepos,
} from './enrich';
import {
  makeFreshTrendCard,
  makeTrendRepo,
} from '../../views/test-utils/trendFixture';

describe('trends 缓存常量契约', () => {
  it('CACHE_TTL_MS 保持 5 分钟', () => {
    expect(CACHE_TTL_MS).toBe(5 * 60 * 1000);
  });

  it('按榜 TTL：日榜 1h，周/月/新榜 12h', () => {
    expect(trendsBoardTtlMs('daily')).toBe(60 * 60 * 1000);
    expect(trendsBoardTtlMs('weekly')).toBe(12 * 60 * 60 * 1000);
    expect(trendsBoardTtlMs('monthly')).toBe(12 * 60 * 60 * 1000);
    expect(trendsBoardTtlMs('new')).toBe(12 * 60 * 60 * 1000);
  });

  it('缓存键 = board + language + category', () => {
    expect(buildTrendsCacheKey('weekly')).toBe('weekly||');
    expect(buildTrendsCacheKey('weekly', { language: 'Python' })).toBe('weekly|python|');
    expect(buildTrendsCacheKey('healthy', { category: 'media' })).toBe('healthy||media');
    expect(buildTrendsCacheKey('weekly', { language: 'Go', category: 'dev' })).toBe('weekly|go|dev');
    expect(buildTrendsCacheKey('weekly', { language: ' Python ', category: ' Media ' })).toBe(
      'weekly|python|media',
    );
  });
});

describe('enrichTrendRepos 内部记忆缓存契约', () => {
  type EnrichFn = (repos: { owner: string; repo: string }[]) => Promise<(AppSummary | null)[]>;
  let enrichSpy: MockInstance<EnrichFn>;

  beforeEach(() => {
    clearTrendsCache();
    clearTrendEnrichCache();
  });

  afterEach(() => {
    enrichSpy?.mockRestore();
    clearTrendsCache();
    clearTrendEnrichCache();
  });

  it('enrich 缓存 TTL 12h', () => {
    expect(TREND_ENRICH_CACHE_TTL_MS).toBe(12 * 60 * 60 * 1000);
  });

  it('命中走记忆：同坐标二次调用不再触达后端', async () => {
    enrichSpy = vi.spyOn(tauriApi, 'enrichTrendRepos').mockImplementation(async (repos) =>
      repos.map((r) => makeFreshTrendCard({ id: `${r.owner}/${r.repo}` })),
    );
    const repos = [
      makeTrendRepo({ id: 'acme/atlas', stars: 12000 }),
      makeTrendRepo({ id: 'acme/beacon', stars: 1500 }),
    ];
    const first = await enrichTrendRepos(repos);
    expect(first.get('acme/atlas')?.description).toBe('acme/atlas enriched desc');
    expect(first.get('acme/beacon')?.stars).toBe(1500);
    expect(enrichSpy).toHaveBeenCalledTimes(1);

    const second = await enrichTrendRepos([
      makeTrendRepo({ id: 'ACME/ATLAS', stars: 12000 }),
    ]);
    expect(second.get('acme/atlas')?.id).toBe('acme/atlas');
    expect(enrichSpy).toHaveBeenCalledTimes(1);
  });

  it('null 项不进缓存：下次重试再次请求后端', async () => {
    enrichSpy = vi
      .spyOn(tauriApi, 'enrichTrendRepos')
      .mockResolvedValueOnce([null])
      .mockImplementation(async (repos) =>
        repos.map((r) => makeFreshTrendCard({ id: `${r.owner}/${r.repo}` })),
      );
    const repos = [makeTrendRepo({ id: 'acme/atlas', stars: 12000 })];
    expect((await enrichTrendRepos(repos)).size).toBe(0);
    expect(enrichSpy).toHaveBeenCalledTimes(1);
    const retry = await enrichTrendRepos(repos);
    expect(retry.get('acme/atlas')?.id).toBe('acme/atlas');
    expect(enrichSpy).toHaveBeenCalledTimes(2);
  });
});
