/** 测试演示站精选页负反馈（「少推这类」）对页面货架的过滤行为。 */
import { afterEach, describe, expect, it } from 'vitest';
import type { FeaturedPage } from '../../types';
import { handleClearFeedFeedback, handleDismissFeatured, handleGetFeaturedPage, handleSaveInterestSeeds } from './featured';
import { handleGetAffinityProfileSummary } from './catalog';

function allPicks(page: FeaturedPage) {
  return [...page.hero, ...page.shelves.flatMap((s) => s.items)];
}

function pageCategories(page: FeaturedPage): string[] {
  return [
    ...allPicks(page).map((p) => p.app.category),
    ...page.shelves.flatMap((s) => (s.category ? [s.category] : [])),
  ];
}

describe('handleDismissFeatured category scope', () => {
  afterEach(() => {
    handleClearFeedFeedback();
  });

  it('filters the category and the originating card on refetch', () => {
    const before = handleGetFeaturedPage({ visitSeed: 3 });
    const pick = before.shelves.find((s) => s.kind === 'category_pick');
    expect(pick).toBeTruthy();
    const category = pick!.category!;
    const card = pick!.items[0].app.id;

    handleDismissFeatured({ target: category, scope: 'category', appId: card });
    const after = handleGetFeaturedPage({ visitSeed: 3 });

    expect(pageCategories(after)).not.toContain(category);
    expect(allPicks(after).map((p) => p.app.id.toLowerCase())).not.toContain(card.toLowerCase());
    expect(handleClearFeedFeedback()).toBe(2);
  });
});

describe('handleSaveInterestSeeds + handleGetAffinityProfileSummary', () => {
  afterEach(() => {
    handleSaveInterestSeeds({ categories: [] });
  });

  it('reflects saved and cleared interest seeds in profile summary', () => {
    handleSaveInterestSeeds({ categories: ['dev', 'games'] });
    expect(handleGetAffinityProfileSummary().interest_seeds).toEqual(['dev', 'games']);

    handleSaveInterestSeeds({ categories: ['media'] });
    expect(handleGetAffinityProfileSummary().interest_seeds).toEqual(['media']);

    handleSaveInterestSeeds({ categories: [] });
    expect(handleGetAffinityProfileSummary().interest_seeds).toEqual([]);
  });
});
