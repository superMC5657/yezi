import type { AppSummary, TrendBoardResponse, TrendRepo, TrendRepoResponseItem } from '../../types';

/** 趋势榜单与富卡测试夹具。 */
export function makeTrendRepo(overrides: Partial<TrendRepo> & { id: string }): TrendRepo {
  const [owner = 'acme', ...rest] = overrides.id.split('/');
  const repo = rest.join('/') || overrides.id;
  return {
    name: overrides.id,
    owner,
    repo,
    stars: 0,
    description: `${overrides.id} desc`,
    url: `https://github.com/${overrides.id}`,
    ...overrides,
    id: overrides.id,
  };
}

export function repoIds(repos: TrendRepo[]): string[] {
  return repos.map((r) => r.id);
}

export function trendBoardResponseFixture(overrides?: Partial<TrendBoardResponse>): TrendBoardResponse {
  const repos: TrendRepoResponseItem[] = [
    {
      id: 'acme/atlas',
      name: 'acme/atlas',
      owner: 'acme',
      repo: 'atlas',
      stars: 12000,
      stars_gained: 1234,
      forks: 400,
      description: 'Atlas desc',
      url: 'https://github.com/acme/atlas',
    },
    {
      id: 'acme/beacon',
      name: 'acme/beacon',
      owner: 'acme',
      repo: 'beacon',
      stars: 1500,
      stars_gained: 1,
      description: 'Beacon desc',
      url: 'https://github.com/acme/beacon',
    },
    {
      id: 'acme/comet',
      name: 'acme/comet',
      owner: 'acme',
      repo: 'comet',
      stars: 1200,
      forks: 60,
      url: 'https://github.com/acme/comet',
    },
  ];
  return {
    repos,
    growth_period: 'week',
    status: 'ok',
    stale: false,
    ...overrides,
  };
}

/**
 * enrich 成功夹具：模拟 `enrich_trend_repos` 返回的搜索式 AppSummary
 *（`fallback_summary` 口径：verified=false、无安装承诺、platforms 兜底 windows）。
 */
export function makeEnrichedApp(overrides: Partial<AppSummary> & { id: string }): AppSummary {
  const [owner = 'acme', ...rest] = overrides.id.split('/');
  const repo = rest.join('/') || overrides.id;
  return {
    name: repo,
    owner,
    repo,
    icon: '',
    icon_bg: 'linear-gradient(135deg, #475569, #334155)',
    description: `${overrides.id} enriched desc`,
    stars: 1500,
    forks: 200,
    license: 'MIT',
    latest_version: 'latest',
    category: 'dev',
    category_name: '开发工具',
    is_verified: false,
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: ['windows'],
    ...overrides,
    id: overrides.id,
  };
}

/** 富卡 IPC 中经当前时间成功验证的结果；普通 AppSummary 夹具仍不含线格式时间。 */
export function makeFreshTrendCard(overrides: Partial<AppSummary> & { id: string }) {
  return { ...makeEnrichedApp(overrides), updated_at: Math.floor(Date.now() / 1000) };
}
