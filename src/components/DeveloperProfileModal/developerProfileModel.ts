import type { TFunction } from 'i18next';
import type { DeveloperProfile, DeveloperRepoItem, GitHubAccountType } from '../../types';

export type DeveloperRepoSort = 'updated' | 'stars';

export interface LanguageSegment {
  language: string | null;
  count: number;
  percent: number;
  color: string;
  isOther?: boolean;
}

export interface PartitionedRepos {
  cataloged: DeveloperRepoItem[];
  others: DeveloperRepoItem[];
}

export interface OtherReposFilterOptions {
  sortBy: DeveloperRepoSort;
  query: string;
  includeForks: boolean;
}

const LANGUAGE_COLORS: Record<string, string> = {
  rust: '#ce6b43',
  typescript: '#3178c6',
  javascript: '#d6ba32',
  go: '#00add8',
  python: '#4b8bbe',
  c: '#778899',
  'c++': '#c05c7e',
  'c#': '#4b9b4b',
  java: '#b07219',
  kotlin: '#8b6cd9',
  swift: '#e06444',
  dart: '#2bb0b0',
  shell: '#6fa85b',
  bash: '#6fa85b',
  powershell: '#4674b8',
  vue: '#41b883',
  svelte: '#de5733',
  html: '#c85a3c',
  css: '#66539e',
  ruby: '#a83c3c',
  php: '#6874a8',
  zig: '#d49a3a',
  lua: '#4a5aa8',
  nix: '#6c8ec4',
  elixir: '#7f5ca8',
  haskell: '#6f5ca0',
};

/** Returns a muted GitHub-inspired accent color for a language dot or bar segment. */
export function languageColor(language?: string | null): string {
  const key = language?.trim().toLowerCase();
  if (!key) return 'var(--text-tertiary)';
  return LANGUAGE_COLORS[key] ?? 'var(--text-tertiary)';
}

/** Splits repos into cataloged apps (sorted by stars desc, name asc) and remaining repos. */
export function partitionDeveloperRepos(repos: DeveloperRepoItem[]): PartitionedRepos {
  const cataloged: DeveloperRepoItem[] = [];
  const others: DeveloperRepoItem[] = [];

  for (const repo of repos) {
    if (repo.in_catalog) cataloged.push(repo);
    else others.push(repo);
  }

  cataloged.sort((a, b) => b.stars - a.stars || a.name.localeCompare(b.name));
  return { cataloged, others };
}

function parseTimestampMs(iso?: string | null): number {
  if (!iso) return 0;
  const ms = Date.parse(iso);
  return Number.isFinite(ms) ? ms : 0;
}

/** Filters non-cataloged repos by fork visibility and search query, then sorts. */
export function filterAndSortOtherRepos(
  others: DeveloperRepoItem[],
  { sortBy, query, includeForks }: OtherReposFilterOptions,
): DeveloperRepoItem[] {
  const needle = query.trim().toLowerCase();

  const filtered = others.filter((repo) => {
    if (!includeForks && repo.is_fork) return false;
    if (!needle) return true;
    const haystacks = [repo.name, repo.description ?? '', repo.language ?? ''];
    return haystacks.some((h) => h.toLowerCase().includes(needle));
  });

  return [...filtered].sort((a, b) => {
    if (sortBy === 'stars') {
      return (
        b.stars - a.stars ||
        parseTimestampMs(b.pushed_at) - parseTimestampMs(a.pushed_at) ||
        a.name.localeCompare(b.name)
      );
    }
    return (
      parseTimestampMs(b.pushed_at) - parseTimestampMs(a.pushed_at) ||
      b.stars - a.stars ||
      a.name.localeCompare(b.name)
    );
  });
}

/** Computes non-fork language distribution capped to `maxSegments` plus an optional "other" bucket. */
export function computeLanguageBreakdown(
  repos: DeveloperRepoItem[],
  maxSegments = 5,
): LanguageSegment[] {
  const counts = new Map<string, { label: string; count: number }>();
  let total = 0;

  for (const repo of repos) {
    if (repo.is_fork) continue;
    const raw = repo.language?.trim();
    if (!raw) continue;
    const key = raw.toLowerCase();
    const existing = counts.get(key);
    if (existing) existing.count += 1;
    else counts.set(key, { label: raw, count: 1 });
    total += 1;
  }

  if (total === 0) return [];

  const sorted = [...counts.values()].sort(
    (a, b) => b.count - a.count || a.label.localeCompare(b.label),
  );

  const head = sorted.slice(0, maxSegments);
  const tailCount = sorted.slice(maxSegments).reduce((sum, item) => sum + item.count, 0);

  const segments: LanguageSegment[] = head.map((item) => ({
    language: item.label,
    count: item.count,
    percent: Math.round((item.count / total) * 100),
    color: languageColor(item.label),
  }));

  if (tailCount > 0) {
    segments.push({
      language: null,
      count: tailCount,
      percent: Math.max(1, Math.round((tailCount / total) * 100)),
      color: 'var(--border-highlight)',
      isOther: true,
    });
  }

  return segments;
}

/** Sums stars across non-fork repositories in the profile payload. */
export function computeTotalStars(repos: DeveloperRepoItem[]): number {
  let sum = 0;
  for (const repo of repos) {
    if (!repo.is_fork) sum += repo.stars;
  }
  return sum;
}

const DAY_MS = 86_400_000;

/** Formats a repository `pushed_at` ISO string into a concise localized relative label. */
export function formatRelativePushTime(
  pushedAt: string | null | undefined,
  t: TFunction,
  nowMs: number = Date.now(),
): string | null {
  if (!pushedAt) return null;
  const ts = Date.parse(pushedAt);
  if (!Number.isFinite(ts)) return null;

  const days = Math.max(0, Math.floor((nowMs - ts) / DAY_MS));
  if (days === 0) return t('developer_profile.pushed_today');
  if (days < 30) return t('developer_profile.pushed_days_ago', { count: days });
  if (days < 365) {
    return t('developer_profile.pushed_months_ago', { count: Math.max(1, Math.floor(days / 30)) });
  }
  return t('developer_profile.pushed_years_ago', { count: Math.floor(days / 365) });
}

/** Resolves normalized GitHub account role from `account_type`, defaulting to `'user'`. */
export function resolveAccountType(
  profile: Pick<DeveloperProfile, 'account_type'>,
): GitHubAccountType {
  return profile.account_type ?? 'user';
}

/** Returns whether GitHub allows following this account role. */
export function isFollowableAccountType(accountType: GitHubAccountType): boolean {
  return accountType !== 'bot' && accountType !== 'mannequin' && accountType !== 'enterprise';
}

export type AccountRoleI18nKey =
  | 'developer_profile.role_organization'
  | 'developer_profile.role_bot'
  | 'developer_profile.role_mannequin'
  | 'developer_profile.role_enterprise';

const ROLE_I18N_KEYS: Partial<Record<GitHubAccountType, AccountRoleI18nKey>> = {
  organization: 'developer_profile.role_organization',
  bot: 'developer_profile.role_bot',
  mannequin: 'developer_profile.role_mannequin',
  enterprise: 'developer_profile.role_enterprise',
};

/** Returns the i18n key for non-personal account role badges, or null for personal/unknown accounts. */
export function getAccountRoleI18nKey(accountType: GitHubAccountType): AccountRoleI18nKey | null {
  return ROLE_I18N_KEYS[accountType] ?? null;
}
