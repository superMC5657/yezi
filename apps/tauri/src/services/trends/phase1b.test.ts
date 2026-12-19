import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { buildTrendsCacheKey, clearTrendsCache } from './cache';
import {
  putTrendEnrichMemory,
  markTrendConfirmedOther,
  matchCatalogApp,
  buildTrendCatalogLookup,
  snapshotTrendEnrichCache,
  clearTrendEnrichCache,
} from './enrich';
import { makeTrendRepo, makeEnrichedApp } from '../../views/test-utils/trendFixture';
import { makeApp } from '../../views/test-utils/filterFixture';

describe('matchCatalogApp：需 owner 佐证，跨 owner 永不命中', () => {
  beforeEach(() => clearTrendEnrichCache());

  it('preserves first catalog row when a coordinate hit precedes a canonical id hit', () => {
    const coordinate = makeApp({ id: 'fork/summary', name: 'Coordinate hit', owner: 'acme', repo: 'atlas' });
    const canonical = makeApp({ id: 'acme/atlas', name: 'Canonical hit', owner: 'elsewhere', repo: 'mirror' });
    const repo = makeTrendRepo({ id: 'acme/atlas', owner: 'acme', repo: 'atlas' });
    expect(matchCatalogApp(repo, buildTrendCatalogLookup([coordinate, canonical]))).toBe(coordinate);
    expect(matchCatalogApp(repo, buildTrendCatalogLookup([canonical, coordinate]))).toBe(canonical);
  });

  it('同 repo 名不同 owner 永不命中', () => {
    const catalog = [
      makeApp({ id: 'evil/atlas', name: 'Atlas', owner: 'evil', repo: 'atlas', category: 'dev' }),
    ];
    const trend = makeTrendRepo({ id: 'acme/atlas', owner: 'acme', repo: 'atlas', stars: 100 });
    expect(matchCatalogApp(trend, buildTrendCatalogLookup(catalog))).toBeUndefined();
  });

  it('同 name 不同 owner 永不命中', () => {
    const catalog = [
      makeApp({ id: 'evil/atlas', name: 'atlas', owner: 'evil', repo: 'atlas', category: 'dev' }),
    ];
    const trend = makeTrendRepo({ id: 'acme/atlas', owner: 'acme', repo: 'atlas', stars: 100 });
    (trend as { name: string }).name = 'atlas';
    expect(matchCatalogApp(trend, buildTrendCatalogLookup(catalog))).toBeUndefined();
  });

  it('owner+repo 同时相等才命中；id 全等命中', () => {
    const catalog = [
      makeApp({ id: 'acme/atlas', name: 'Atlas', owner: 'acme', repo: 'atlas', category: 'dev' }),
    ];
    expect(
      matchCatalogApp(makeTrendRepo({ id: 'acme/atlas', owner: 'acme', repo: 'atlas' }), buildTrendCatalogLookup(catalog))?.id,
    ).toBe('acme/atlas');
    expect(
      matchCatalogApp(makeTrendRepo({ id: 'ACME/ATLAS', owner: 'ACME', repo: 'ATLAS' }), buildTrendCatalogLookup(catalog))?.id,
    ).toBe('acme/atlas');
  });
});

describe('key 归一读写一致', () => {
  it('language/category 归一 trim().toLowerCase()', () => {
    expect(buildTrendsCacheKey('weekly', { language: 'Python' })).toBe('weekly|python|');
    expect(buildTrendsCacheKey('weekly', { language: ' Python ', category: ' Media ' })).toBe(
      'weekly|python|media',
    );
  });

  it('读写同源：同 board+opts 读写 key 一致', () => {
    const opts = { language: 'Python', category: 'Media' };
    expect(buildTrendsCacheKey('weekly', opts)).toBe(buildTrendsCacheKey('weekly', { ...opts }));
    expect(buildTrendsCacheKey('weekly', { language: 'PYTHON' })).toBe(
      buildTrendsCacheKey('weekly', { language: 'python' }),
    );
  });
});

describe('SWR：已确认 loading 进盘直展，未确认永不进盘，data: URI 永不进 payload', () => {
  beforeEach(() => {
    clearTrendsCache();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    clearTrendsCache();
    vi.restoreAllMocks();
  });

  it('hydrate/snapshot 守卫：已确认 loading 进缓存直展，未确认跳过，data: URI 永不进', () => {
    const empty = makeEnrichedApp({ id: 'acme/empty', platforms: [] });
    const dataUri = makeEnrichedApp({ id: 'acme/img', platforms: ['windows'], icon: 'data:image/png;base64,xxx' });
    const good = makeEnrichedApp({ id: 'acme/good', platforms: ['windows'], icon: 'https://x/icon.png' });
    markTrendConfirmedOther('acme/empty');
    putTrendEnrichMemory({
      'acme/empty': empty,
      'acme/img': dataUri,
      'acme/good': good,
    });
    const snap = snapshotTrendEnrichCache();
    expect(snap['acme/good']).toBeDefined();
    expect(snap['acme/empty']).toBeDefined();
    expect(snap['acme/empty']?.platforms).toEqual([]);
    expect(snap['acme/img']).toBeDefined();
    expect(snap['acme/img']?.icon).toBe('');
    clearTrendEnrichCache();
    putTrendEnrichMemory({ 'acme/empty': empty });
    expect(snapshotTrendEnrichCache()).not.toHaveProperty('acme/empty');
  });
});
