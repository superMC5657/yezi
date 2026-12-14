import type { AppSummary, TrendBoardResponse, TrendRepo, TrendRepoResponseItem } from '../../types';

/** 趋势榜单测试夹具（榜单快照、trending HTML 片段、doforce 数据及富卡构造器）。 */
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

export function boardFixture(): TrendRepo[] {
  return [
    makeTrendRepo({ id: 'acme/atlas', stars: 12000, starsGained: 120, forks: 400, category: 'dev' }),
    makeTrendRepo({ id: 'acme/dune', stars: 9000, starsGained: 2500, forks: 100, category: 'dev' }),
    makeTrendRepo({ id: 'acme/beacon', stars: 1500, starsGained: 1400, forks: 200, category: 'media' }),
    makeTrendRepo({ id: 'acme/comet', stars: 400, starsGained: 380, forks: 60, category: 'media' }),
  ];
}

/** 将 TrendRepo 还原为 GitHub Search item 结构（增量未知，不含 starsGained 口径）。 */
export function ghItemOf(r: TrendRepo): Record<string, unknown> {
  return {
    full_name: r.id,
    stargazers_count: r.stars,
    forks_count: r.forks,
    description: r.description,
    html_url: `https://github.com/${r.id}`,
  };
}

/** github.com/trending 页片段：3 个 Box-row，覆盖单数/逗号/缺 span/三段链接/k 缩写。 */
export function trendingHtmlFixture(): string {
  return [
    '<div class="Box">',
    '<article class="Box-row">',
    '<h2 class="h3 lh-condensed"><a href="/acme/atlas">atlas</a></h2>',
    '<p class="col-9 color-fg-muted my-1 pr-4">Atlas desc</p>',
    '<div class="f6 color-fg-muted mt-2">',
    '<a class="muted-link d-inline-block mr-3" href="/acme/atlas/stargazers">12,000</a>',
    '<a class="muted-link d-inline-block mr-3" href="/acme/atlas/forks">400</a>',
    '<span class="d-inline-block float-sm-right">1,234 stars today</span>',
    '</div>',
    '</article>',
    '<article class="Box-row">',
    '<h2 class="h3 lh-condensed"><a href="/acme/beacon">beacon</a></h2>',
    '<p class="col-9 color-fg-muted my-1 pr-4">Beacon desc</p>',
    '<div class="f6 color-fg-muted mt-2">',
    '<a class="muted-link d-inline-block mr-3" href="/acme/beacon/stargazers">1,500</a>',
    '<span class="d-inline-block float-sm-right">1 star today</span>',
    '</div>',
    '</article>',
    '<article class="Box-row">',
    '<a class="d-inline-block" href="/acme/comet/stargazers">1.2k</a>',
    '<h2 class="h3 lh-condensed"><a href="/acme/comet">comet</a></h2>',
    '<div class="f6 color-fg-muted mt-2">',
    '<a class="muted-link d-inline-block mr-3" href="/acme/comet/forks">60</a>',
    '</div>',
    '</article>',
    '</div>',
  ].join('\n');
}

/** doforce 条目夹具：rising 与 healthy 榜单排序结果相反，用于区分榜单选择。 */
export function doforceFixture(): Record<string, unknown>[] {
  return [
    {
      repo: '/acme/atlas',
      desc: 'Atlas desc',
      lang: 'TypeScript',
      stars: 12000,
      forks: 5000,
      change: 300,
      build_by: [{ username: 'u1' }],
    },
    {
      repo: '/acme/dune',
      desc: 'Dune desc',
      lang: 'Rust',
      stars: 9000,
      forks: 100,
      change: 2500,
    },
    {
      repo: '/acme/beacon',
      desc: 'Beacon desc',
      lang: 'Python',
      stars: 1500,
      forks: 200,
      change: 1400,
    },
  ];
}

/** doforce 边缘条目：缺 change（ghost）与字符串数字 change（str）。 */
export function doforceEdgeFixture(): Record<string, unknown>[] {
  return [
    { repo: '/acme/ghost', desc: 'Ghost desc', lang: 'Go', stars: 50, forks: 2 },
    { repo: '/acme/str', desc: 'Str desc', lang: 'Java', stars: 800, forks: 30, change: '1,234' },
  ];
}

export function repoIds(repos: TrendRepo[]): string[] {
  return repos.map((r) => r.id);
}

/** 将 `TrendRepo` 转为后端 `get_trend_board` 的 snake_case 响应项。 */
export function toTrendRepoResponseItem(r: TrendRepo): TrendRepoResponseItem {
  return {
    id: r.id,
    name: r.name,
    owner: r.owner,
    repo: r.repo,
    stars: r.stars,
    ...(r.starsGained !== undefined ? { stars_gained: r.starsGained } : {}),
    ...(r.forks !== undefined ? { forks: r.forks } : {}),
    ...(r.description !== undefined ? { description: r.description } : {}),
    ...(r.url !== undefined ? { url: r.url } : {}),
  };
}

/** 构造与 `trendingHtmlFixture` 对齐的后端 `get_trend_board` 响应夹具。 */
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
