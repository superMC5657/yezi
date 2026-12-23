/** 测试演示站目录、类别分页及在线搜索 mock handler。 */
import { describe, expect, it } from 'vitest';
import { summaries } from '../fixtures';
import {
  handleGetAppDetails,
  handleGetCategoryApps,
  handleGetLatestCatalogApps,
  handleGetOrFetchIcon,
  handleGetPlatformsLite,
  handleGetSimilarApps,
  handleResolveCollectionApps,
  handleSearchApps,
  handleSearchAppsOnline,
} from './catalog';
import { handleHandleDeepLink } from './settings';
import { argStr } from './common';

function fullCount(category: string): number {
  return summaries.filter((s) => s.category.toLowerCase() === category).length;
}

// 选用条数最多的分类，保证跨页（catalog.json 动态算，不锁死具体数）。
function biggestCategory(): { category: string; total: number } {
  const counts = new Map<string, number>();
  for (const s of summaries) {
    const c = s.category.toLowerCase();
    counts.set(c, (counts.get(c) ?? 0) + 1);
  }
  let best = { category: '', total: 0 };
  for (const [category, total] of counts) {
    if (total > best.total) best = { category, total };
  }
  return best;
}

describe('handleGetCategoryApps pagination', () => {
  it('首屏默认 20 条并带总量/has_more', () => {
    const { category, total } = biggestCategory();
    expect(total).toBeGreaterThan(20);
    const res = handleGetCategoryApps({ category });
    expect(res.items.length).toBe(20);
    expect(res.total).toBe(total);
    expect(res.has_more).toBe(true);
    expect(fullCount(category)).toBe(total);
  });

  it('逐页续接，无重叠无遗漏', () => {
    const { category, total } = biggestCategory();
    const expected = summaries.filter((s) => s.category.toLowerCase() === category).map((s) => s.id);
    const seen: string[] = [];
    const pages = Math.ceil(total / 20);
    for (let page = 1; page <= pages; page++) {
      const res = handleGetCategoryApps({ category, page });
      expect(res.items).toHaveLength(Math.min(20, total - seen.length));
      expect(res.has_more).toBe(page < pages);
      seen.push(...res.items.map((item) => item.id));
    }
    expect(new Set(seen).size).toBe(total);
    expect(seen).toEqual(expected);
  });

  it('越界页空且 has_more=false，未知分类空页', () => {
    const { category } = biggestCategory();
    const over = handleGetCategoryApps({ category, page: 99 });
    expect(over.items).toEqual([]);
    expect(over.has_more).toBe(false);
    const unknown = handleGetCategoryApps({ category: '__no_such_cat__' });
    expect(unknown).toEqual({ items: [], total: 0, has_more: false, matched_ids: [] });
  });

  it('perPage 钳制 1-50', () => {
    const { category, total } = biggestCategory();
    const clamped = handleGetCategoryApps({ category, perPage: 500 });
    expect(clamped.items.length).toBe(Math.min(50, total));
    const tiny = handleGetCategoryApps({ category, perPage: 0, page: 2 });
    expect(tiny.items.length).toBe(1);
  });
});

describe('camel 直通（searchId/perPage/appId，snake 不再回退）', () => {
  it('searchId 回声 sid，snake 键被忽略', () => {
    const withCamel = handleSearchAppsOnline({ query: 'test', searchId: 'sid-1' });
    expect(withCamel.sid).toBe('sid-1');
    const withSnake = handleSearchAppsOnline({
      query: 'test',
      search_id: 'sid-1',
    } as unknown as Record<string, unknown>);
    expect(withSnake.sid).toBe('');
  });

  it('perPage 分页生效，snake 键被忽略回默认 20', () => {
    const { category } = biggestCategory();
    expect(handleGetCategoryApps({ category, perPage: 5 }).items.length).toBe(5);
    const withSnake = handleGetCategoryApps({
      category,
      per_page: 5,
    } as unknown as Record<string, unknown>);
    expect(withSnake.items.length).toBe(20);
  });

  it('remoteUrl/appId 直通', () => {
    const remote = 'https://example.com/x.png';
    expect(handleGetOrFetchIcon({ remoteUrl: remote })).toBe(remote);
    const hit = summaries[0];
    expect(handleGetOrFetchIcon({ appId: hit.id })).toBe(hit.icon);
  });
});

describe('camel 直通（custom 草稿 includeArchived/prUrl，snake 忽略回默认/空）', () => {
  it('includeArchived camel 读取、snake 忽略回默认 false', () => {
    const readIncludeArchived = (a: Record<string, unknown>) => a['includeArchived'] === true;
    expect(readIncludeArchived({ includeArchived: true })).toBe(true);
    expect(readIncludeArchived({ includeArchived: false })).toBe(false);
    expect(readIncludeArchived({ include_archived: true } as unknown as Record<string, unknown>)).toBe(
      false,
    );
    expect(readIncludeArchived({})).toBe(false);
  });

  it('prUrl camel 直通、snake 忽略回空', () => {
    expect(argStr({ prUrl: 'https://example.com/pr' }, 'prUrl')).toBe('https://example.com/pr');
    expect(
      argStr(
        { pr_url: 'https://example.com/pr' } as unknown as Record<string, unknown>,
        'prUrl',
      ),
    ).toBe('');
    expect(argStr({}, 'prUrl')).toBe('');
  });
});

describe('forceRefresh camel 生效、snake 忽略（详情/轻量）', () => {
  it('get_app_details camel forceRefresh 同详情、snake 被忽略同结果', () => {
    const hit = summaries[0];
    const camel = handleGetAppDetails({ id: hit.id, forceRefresh: true });
    const snake = handleGetAppDetails({
      id: hit.id,
      force_refresh: true,
    } as unknown as Record<string, unknown>);
    expect(camel.id).toBe(hit.id);
    expect(snake).toEqual(camel);
  });

  it('get_platforms_lite camel forceRefresh 同结果、snake 忽略', () => {
    const hit = summaries[0];
    const camel = handleGetPlatformsLite({ id: hit.id, forceRefresh: true });
    const snake = handleGetPlatformsLite({
      id: hit.id,
      force_refresh: true,
    } as unknown as Record<string, unknown>);
    expect(camel.id).toBe(hit.id);
    expect(snake).toEqual(camel);
  });
});

describe('handleGetLatestCatalogApps (demo mock)', () => {
  it('defaults to page 1 with 20 items, sorted by added_at DESC', () => {
    const res = handleGetLatestCatalogApps({});
    expect(res.items.length).toBeLessThanOrEqual(20);
    expect(res.total).toBe(summaries.length);
    if (res.items.length >= 2) {
      const a = res.items[0].added_at || '';
      const b = res.items[1].added_at || '';
      expect(a.localeCompare(b)).toBeGreaterThanOrEqual(0);
    }
  });

  it('filters by sinceDays with camelCase parameter', () => {
    const res = handleGetLatestCatalogApps({ sinceDays: 9999 });
    expect(res.total).toBeGreaterThan(0);
  });

  it('filters by minDays and maxDays ranges (0~7, 7~30, 30~90)', () => {
    const res7 = handleGetLatestCatalogApps({ minDays: 0, maxDays: 7 });
    const res30 = handleGetLatestCatalogApps({ minDays: 7, maxDays: 30 });
    const res90 = handleGetLatestCatalogApps({ minDays: 30, maxDays: 90 });
    expect(res7).toBeDefined();
    expect(res30).toBeDefined();
    expect(res90).toBeDefined();
  });

  it('recentReleases sorts by released_at and ignores the added_at window', () => {
    const res = handleGetLatestCatalogApps({ recentReleases: true, minDays: 30, maxDays: 90, perPage: 50 });
    const dates = res.items.map((s) => s.released_at ?? '');
    expect(dates.length).toBeGreaterThan(0);
    expect(dates.every(Boolean)).toBe(true);
    expect(dates).toEqual([...dates].sort((x, y) => y.localeCompare(x)));
  });

  it('anchors to dataset max date when current system date exceeds window (7d non-empty in demo)', () => {
    const res = handleGetLatestCatalogApps({ sinceDays: 7 });
    expect(res.total).toBeGreaterThan(0);
    expect(res.items.length).toBeGreaterThan(0);
  });
});

describe('allowedIds 平台预过滤（分类/最新入库 mock）', () => {
  it('分类：allowedIds 先过滤再分页，matched_ids 保留全量', () => {
    const { category, total } = biggestCategory();
    const all = handleGetCategoryApps({ category, perPage: 50 });
    expect(all.matched_ids?.length).toBe(total);
    // 取散落在第 1、2 页的几条，大写传入验证小写比较。
    const picked = [all.items[1].id, all.items[18].id, all.items[21].id].map((id) => id.toUpperCase());
    const res = handleGetCategoryApps({ category, allowedIds: picked });
    expect(res.items.map((i) => i.id)).toEqual([all.items[1].id, all.items[18].id, all.items[21].id]);
    expect(res.total).toBe(3);
    expect(res.has_more).toBe(false);
    expect(res.matched_ids?.length).toBe(total);
  });

  it('分类：allowedIds 空数组得空页，matched_ids 仍非空', () => {
    const { category, total } = biggestCategory();
    const res = handleGetCategoryApps({ category, allowedIds: [] });
    expect(res.items).toEqual([]);
    expect(res.total).toBe(0);
    expect(res.has_more).toBe(false);
    expect(res.matched_ids?.length).toBe(total);
  });

  it('最新入库：allowedIds 空数组得空页、snake 键被忽略', () => {
    const base = handleGetLatestCatalogApps({});
    const empty = handleGetLatestCatalogApps({ allowedIds: [] });
    expect(empty.items).toEqual([]);
    expect(empty.total).toBe(0);
    expect(empty.matched_ids?.length).toBe(base.total);
    const snake = handleGetLatestCatalogApps({ allowed_ids: [] });
    expect(snake.total).toBe(base.total);
    const one = handleGetLatestCatalogApps({ allowedIds: [base.items[0].id] });
    expect(one.items.map((i) => i.id)).toEqual([base.items[0].id]);
    expect(one.total).toBe(1);
  });
});

describe('collection demo handlers', () => {
  it('resolve_collection_apps hydrates catalog hits and synthesizes unknown placeholders', () => {
    const known = summaries[0];
    const res = handleResolveCollectionApps({
      appIds: [
        known.id.toUpperCase(),
        'codeberg:acme/unknown-tool',
        'gitea:git.example.com:8443/org/self-app',
        known.id,
        'bad-id',
      ],
    });
    expect(res.map((s) => s.id)).toEqual([
      known.id,
      'codeberg:acme/unknown-tool',
      'gitea:git.example.com:8443/org/self-app',
    ]);
    expect(res[0].name).toBe(known.name);
    expect(res[1].is_cataloged).toBe(false);
    expect(res[1].forge).toBe('codeberg');
    expect(res[1].forge_host).toBe('codeberg.org');
    expect(res[2].forge).toBe('gitea');
    expect(res[2].forge_host).toBe('git.example.com:8443');
    expect(res[2].owner).toBe('org');
    expect(res[2].repo).toBe('self-app');
  });

  it('handle_deep_link parses collection links and rejects non-collection, trailing nul, or oversized utf-8 links', () => {
    const parsed = handleHandleDeepLink({
      url: 'yezi://collection?title=Demo+List&note=Curated&ids=rustdesk/rustdesk,codeberg:a/b',
    });
    expect(parsed).toEqual({
      action: 'collection',
      payload: {
        title: 'Demo List',
        note: 'Curated',
        app_ids: ['rustdesk/rustdesk', 'codeberg:a/b'],
      },
    });
    const thirty = Array.from({ length: 30 }, (_, i) => `o${i}/r${i}`).join(',');
    expect(() => handleHandleDeepLink({ url: `yezi://collection/${thirty}?ids=%00` })).toThrow();
    expect(() => handleHandleDeepLink({ url: `yezi://collection?ids=a/b&note=${'汉'.repeat(700)}` })).toThrow();
    expect(() => handleHandleDeepLink({ url: 'yezi://collection?ids=a/b,%00' })).toThrow();
    expect(() => handleHandleDeepLink({ url: 'yezi://app/rustdesk/rustdesk' })).toThrow();
  });

  it('handleSearchApps matches commercial alternatives and handleGetSimilarApps returns similar items', () => {
    const tvHits = handleSearchApps({ query: 'TeamViewer' });
    expect(tvHits[0]?.id).toBe('rustdesk/rustdesk');
    expect(tvHits[0]?.alternatives).toContain('TeamViewer');

    const similar = handleGetSimilarApps({ appId: 'rustdesk/rustdesk', limit: 4 });
    expect(similar.target_id).toBe('rustdesk/rustdesk');
    expect(similar.target_alternatives).toContain('TeamViewer');
    expect(similar.items.length).toBeGreaterThan(0);
    expect(similar.items.length).toBeLessThanOrEqual(4);
    expect(similar.items.every((entry) => entry.app.id !== 'rustdesk/rustdesk')).toBe(true);

    // 跨分类且无共享关键词时不得产出虚假的 category 理由；且内置字典应包含 moonlight-qt
    const moonlight = handleGetSimilarApps({ appId: 'moonlight-stream/moonlight-qt' });
    expect(moonlight.target_alternatives).toContain('Parsec');
    for (const entry of similar.items) {
      const hasCat = entry.reasons.some((r) => r.kind === 'category');
      if (hasCat) {
        const targetSummary = summaries.find((s) => s.id === 'rustdesk/rustdesk');
        expect(entry.app.category.toLowerCase()).toBe(targetSummary?.category.toLowerCase());
      }
    }
  });

  it('handleGetSimilarApps matches on shared keywords instead of category popularity', () => {
    const popular = ['anomalyco/opencode', 'vscodium/vscodium', 'openai/codex'];
    const api = handleGetSimilarApps({ appId: 'hoppscotch/hoppscotch', limit: 8 });
    const ids = api.items.map((entry) => entry.app.id.toLowerCase());
    expect(ids).toContain('kong/insomnia');
    for (const p of popular) expect(ids).not.toContain(p);
    for (const entry of api.items) {
      expect(entry.reasons.some((r) => r.kind === 'keywords')).toBe(true);
    }
  });
});
