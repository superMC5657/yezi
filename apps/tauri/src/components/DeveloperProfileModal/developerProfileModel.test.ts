import { describe, expect, it } from 'vitest';
import type { TFunction } from 'i18next';
import type { DeveloperRepoItem } from '../../types';
import {
  computeLanguageBreakdown,
  computeTotalStars,
  filterAndSortOtherRepos,
  formatRelativePushTime,
  getAccountRoleI18nKey,
  isFollowableAccountType,
  languageColor,
  partitionDeveloperRepos,
  resolveAccountType,
} from './developerProfileModel';

function makeRepo(overrides: Partial<DeveloperRepoItem> = {}): DeveloperRepoItem {
  return {
    id: 'alice/tool',
    name: 'tool',
    full_name: 'alice/tool',
    description: 'desc',
    html_url: 'https://github.com/alice/tool',
    stars: 0,
    forks: 0,
    language: 'Rust',
    has_releases: false,
    in_catalog: false,
    latest_release_tag: null,
    is_fork: false,
    is_archived: false,
    pushed_at: '2026-12-01T00:00:00Z',
    ...overrides,
  };
}

describe('developerProfileModel', () => {
  it('partitions cataloged apps and sorts cataloged by stars desc then name', () => {
    const repos = [
      makeRepo({ id: 'a/other', name: 'other', in_catalog: false, stars: 500 }),
      makeRepo({ id: 'a/zeta', name: 'Zeta', in_catalog: true, stars: 10 }),
      makeRepo({ id: 'a/alpha', name: 'Alpha', in_catalog: true, stars: 10 }),
      makeRepo({ id: 'a/top', name: 'Top', in_catalog: true, stars: 99 }),
    ];

    const { cataloged, others } = partitionDeveloperRepos(repos);
    expect(cataloged.map((r) => r.name)).toEqual(['Top', 'Alpha', 'Zeta']);
    expect(others.map((r) => r.name)).toEqual(['other']);
  });

  it('filters forks by default, matches query across name/desc/language, and sorts cleanly', () => {
    const repos = [
      makeRepo({ id: 'a/forked', name: 'forked-lib', is_fork: true, stars: 999, pushed_at: '2026-12-04T00:00:00Z' }),
      makeRepo({ id: 'a/newer', name: 'newer', stars: 2, pushed_at: '2026-12-03T00:00:00Z', language: 'Go' }),
      makeRepo({ id: 'a/starred', name: 'starred', stars: 120, pushed_at: '2026-11-01T00:00:00Z', description: 'fast CLI' }),
    ];

    const defaultUpdated = filterAndSortOtherRepos(repos, {
      sortBy: 'updated',
      query: '',
      includeForks: false,
    });
    expect(defaultUpdated.map((r) => r.name)).toEqual(['newer', 'starred']);

    const withForksByStars = filterAndSortOtherRepos(repos, {
      sortBy: 'stars',
      query: '',
      includeForks: true,
    });
    expect(withForksByStars.map((r) => r.name)).toEqual(['forked-lib', 'starred', 'newer']);

    const searchByLang = filterAndSortOtherRepos(repos, {
      sortBy: 'updated',
      query: 'go',
      includeForks: false,
    });
    expect(searchByLang.map((r) => r.name)).toEqual(['newer']);

    const searchByDesc = filterAndSortOtherRepos(repos, {
      sortBy: 'updated',
      query: 'CLI',
      includeForks: false,
    });
    expect(searchByDesc.map((r) => r.name)).toEqual(['starred']);
  });

  it('computes non-fork language breakdown capping top segments and folding tail into other', () => {
    const repos = [
      makeRepo({ id: 'a/1', language: 'Rust' }),
      makeRepo({ id: 'a/2', language: 'Rust' }),
      makeRepo({ id: 'a/3', language: 'Go' }),
      makeRepo({ id: 'a/4', language: 'TypeScript' }),
      makeRepo({ id: 'a/5', language: 'Python' }),
      makeRepo({ id: 'a/6', language: 'Zig' }),
      makeRepo({ id: 'a/7', language: 'Lua' }),
      makeRepo({ id: 'a/8', language: 'Java', is_fork: true }),
      makeRepo({ id: 'a/9', language: null }),
    ];

    const segments = computeLanguageBreakdown(repos, 5);
    expect(segments).toHaveLength(6);
    expect(segments[0]).toMatchObject({ language: 'Rust', count: 2, percent: 29 });
    expect(segments[5]).toMatchObject({ language: null, count: 1, isOther: true });
    expect(languageColor('Rust')).not.toBe('var(--text-tertiary)');
    expect(languageColor('UnknownLangXYZ')).toBe('var(--text-tertiary)');
  });

  it('computes non-fork star total and formats relative push time', () => {
    const repos = [
      makeRepo({ stars: 10, is_fork: false }),
      makeRepo({ stars: 5, is_fork: false }),
      makeRepo({ stars: 200, is_fork: true }),
    ];
    expect(computeTotalStars(repos)).toBe(15);

    const mockT = ((key: string, vars?: Record<string, unknown>) =>
      vars?.count !== undefined ? `${key}:${vars.count}` : key) as unknown as TFunction;

    const now = Date.parse('2026-12-04T12:00:00Z');
    expect(formatRelativePushTime(null, mockT, now)).toBeNull();
    expect(formatRelativePushTime('invalid', mockT, now)).toBeNull();
    expect(formatRelativePushTime('2026-12-04T08:00:00Z', mockT, now)).toBe('developer_profile.pushed_today');
    expect(formatRelativePushTime('2026-11-29T12:00:00Z', mockT, now)).toBe('developer_profile.pushed_days_ago:5');
    expect(formatRelativePushTime('2026-09-20T12:00:00Z', mockT, now)).toBe('developer_profile.pushed_months_ago:2');
    expect(formatRelativePushTime('2024-10-01T12:00:00Z', mockT, now)).toBe('developer_profile.pushed_years_ago:2');
  });

  it('resolves account roles, followability, and role badge i18n keys', () => {
    expect(resolveAccountType({})).toBe('user');
    expect(resolveAccountType({ account_type: 'bot' })).toBe('bot');
    expect(resolveAccountType({ account_type: 'organization' })).toBe('organization');
    expect(resolveAccountType({ account_type: 'unknown' })).toBe('unknown');

    expect(isFollowableAccountType('user')).toBe(true);
    expect(isFollowableAccountType('organization')).toBe(true);
    expect(isFollowableAccountType('unknown')).toBe(true);
    expect(isFollowableAccountType('bot')).toBe(false);
    expect(isFollowableAccountType('mannequin')).toBe(false);
    expect(isFollowableAccountType('enterprise')).toBe(false);

    expect(getAccountRoleI18nKey('user')).toBeNull();
    expect(getAccountRoleI18nKey('unknown')).toBeNull();
    expect(getAccountRoleI18nKey('organization')).toBe('developer_profile.role_organization');
    expect(getAccountRoleI18nKey('bot')).toBe('developer_profile.role_bot');
    expect(getAccountRoleI18nKey('mannequin')).toBe('developer_profile.role_mannequin');
    expect(getAccountRoleI18nKey('enterprise')).toBe('developer_profile.role_enterprise');
  });
});
