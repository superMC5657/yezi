import { describe, expect, it } from 'vitest';
import filterFixture from '../../../../tests/fixtures/launchpad-filter.json';
import type { LaunchpadEntry } from '../types';
import { matchesLaunchpadFilter, isLaunchpadFilterActive } from './launchpadFilter';

describe('matchesLaunchpadFilter', () => {
  const entries = filterFixture.entries.map((e) => ({
    summary: { id: e.id, name: e.name, owner: e.id.split('/')[0], repo: e.id.split('/')[1], category: e.category, description: e.description },
    maker_note: e.maker_note,
    maker: { login: e.maker },
  }) as unknown as LaunchpadEntry);

  it.each(filterFixture.cases)('$name', (item) => {
    const filter = {
      query: item.query ?? '',
      category: item.category ?? '',
    };
    const ids = entries.filter((e) => matchesLaunchpadFilter(e, filter)).map((e) => e.summary.id);
    expect(ids).toEqual(item.expect);
    if (ids.length < entries.length) expect(isLaunchpadFilterActive(filter)).toBe(true);
  });
});
