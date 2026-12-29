import backendConfigToml from '../../../../config/yezi.toml?raw';
import { parseTomlSections, unquoteTomlString } from './toml';

export interface RuntimeConfigPayload {
  online_search_page_size: number;
  recent_view_display_limit: number;
  web_base_url: string;
  app_repo: string;
  launchpad_discussions_repo: string;
  launchpad_submit_issue_url: string;
}

export interface ProjectConfigSnapshot {
  compileLocks: string[];
  plugins: {
    bundledIndexSha256: string;
    market: Readonly<{
      indexUrl: string; rootKey: string; officialKey: string;
      indexBytes: number; timeoutSeconds: number; lifetimeSeconds: number; downloads: number;
    }>;
    limits: Readonly<Record<string, number>>;
    targets: Readonly<Record<string, { version: string; bytes: number; size: number; url: string; entry: string; sha256: string; binary: string }>>;
  };
  limits: {
    onlineSearchPageSize: number;
    recentViewDisplayLimit: number;
  };
  layout: {
    sidebarWidth: number;
    sidebarMinWidth: number;
    sidebarMaxWidth: number;
  };
  cache: {
    detailTtlMinutes: number;
  };
  catalog: {
    readmeBadgeMarkers: string[];
    defaultSourceUrl: string;
    submitIssueUrl: string;
  };
  launchpad: {
    defaultSourceUrl: string;
    discussionsRepo: string;
    submitIssueUrl: string;
    submitWebUrl: string;
  };
  site: {
    webBaseUrl: string;
    appRepo: string;
  };
  licenseGate: {
    enabled: boolean;
    allowed: string[];
  };
}

const FALLBACK_CONFIG: ProjectConfigSnapshot = {
  plugins: { bundledIndexSha256: '', limits: {}, targets: {}, market: {
    indexUrl: '', rootKey: '', officialKey: '', indexBytes: 0, timeoutSeconds: 0, lifetimeSeconds: 0, downloads: 0,
  } },
  compileLocks: ['app', 'plugins', 'updater', 'layout', 'license_gate', 'launchpad', 'trends', 'site'],
  limits: {
    onlineSearchPageSize: 20,
    recentViewDisplayLimit: 8,
  },
  layout: {
    sidebarWidth: 220,
    sidebarMinWidth: 180,
    sidebarMaxWidth: 280,
  },
  cache: {
    detailTtlMinutes: 60,
  },
  catalog: {
    readmeBadgeMarkers: [],
    defaultSourceUrl: '',
    submitIssueUrl: 'https://github.com/superMC5657/yezi-catalog/issues/new',
  },
  launchpad: {
    defaultSourceUrl: 'https://raw.githubusercontent.com/superMC5657/yezi-launchpad/main/launchpad.json',
    discussionsRepo: 'superMC5657/yezi-launchpad',
    submitIssueUrl: 'https://github.com/superMC5657/yezi-launchpad/issues/new?template=submit-launchpad.yml',
    submitWebUrl: 'https://yezi-webx.pages.dev/launchpad/submit',
  },
  site: {
    webBaseUrl: 'https://yezi-webx.pages.dev',
    appRepo: 'superMC5657/yezi',
  },
  licenseGate: {
    enabled: true,
    allowed: [],
  },
};

function strField(section: Record<string, string> | undefined, key: string, fallback: string): string {
  const raw = section?.[key];
  if (!raw) return fallback;
  const parsed = unquoteTomlString(raw);
  const trimmed = parsed?.trim();
  return trimmed ? trimmed : fallback;
}

function intField(section: Record<string, string> | undefined, key: string, fallback: number): number {
  const raw = section?.[key];
  if (!raw) return fallback;
  const n = Number(raw);
  return Number.isInteger(n) && n >= 0 ? n : fallback;
}

/** `limits.recent_view_display_limit` 的上限，与后端 `RECENT_VIEW_DISPLAY_MAX` 一致。 */
const RECENT_VIEW_DISPLAY_MAX = 30;

function isValidRecentViewDisplayLimit(raw: unknown): raw is number {
  return typeof raw === 'number' && Number.isInteger(raw) && raw >= 1 && raw <= RECENT_VIEW_DISPLAY_MAX;
}

function strArrayField(
  section: Record<string, string> | undefined,
  key: string,
  fallback: readonly string[],
): string[] {
  const raw = section?.[key];
  if (raw === undefined) return [...fallback];
  const bracketMatch = /^\[([\s\S]*)\]$/.exec(raw.trim());
  if (!bracketMatch) return [...fallback];
  const inner = bracketMatch[1];
  const out: string[] = [];
  for (const m of inner.matchAll(/"((?:[^"\\]|\\.)*)"|'([^']*)'/g)) {
    const rawVal = m[1] !== undefined ? m[1].replace(/\\"/g, '"').replace(/\\\\/g, '\\') : m[2];
    const trimmed = rawVal.trim();
    if (trimmed) out.push(trimmed);
  }
  return out;
}

function isValidHttpsOverride(raw: unknown): raw is string {
  return typeof raw === 'string' && raw.trim().startsWith('https://') && !/\s/.test(raw.trim());
}

function isValidRepoCoordOverride(raw: unknown): raw is string {
  if (typeof raw !== 'string') return false;
  const t = raw.trim();
  if (!t || /\s/.test(t)) return false;
  const parts = t.split('/');
  return parts.length === 2 && parts[0].length > 0 && parts[1].length > 0;
}

function parseLicenseGateSection(
  section: Record<string, string> | undefined,
): { enabled: boolean; allowed: string[] } {
  const enabled = section?.['enabled']?.trim() !== 'false';
  const allowed = strArrayField(section, 'allowed', []);
  return { enabled, allowed };
}

/** 解析后端 `config/yezi.toml` 的 `[license_gate]` 段作为唯一许可名单来源。 */
export function parseLicenseGate(toml: string): { enabled: boolean; allowed: string[] } {
  return parseLicenseGateSection(parseTomlSections(toml)['license_gate']);
}

function pluginConfig(sections: ReturnType<typeof parseTomlSections>): ProjectConfigSnapshot['plugins'] {
  const bundledIndexSha256 = strField(sections.plugins, 'bundled_index_sha256', '');
  const limits = Object.fromEntries(Object.keys(sections.plugins ?? {})
    .filter(key => key !== 'bundled_index_sha256')
    .map(key => [key, intField(sections.plugins, key, 0)]));
  const targets = Object.fromEntries(Object.entries(sections)
    .filter(([name]) => name.startsWith('plugins.') && name !== 'plugins.market')
    .map(([name, section]) => [name.slice('plugins.'.length), {
      version: strField(section, 'version', ''),
      bytes: intField(section, 'bytes', 0),
      size: intField(section, 'size', 0),
      url: strField(section, 'url', ''),
      entry: strField(section, 'entry', ''),
      sha256: strField(section, 'sha256', ''),
      binary: strField(section, 'binary', ''),
    }]));
  const section = sections['plugins.market'];
  const market = {
    indexUrl: strField(section, 'index_url', ''), rootKey: strField(section, 'root_key', ''),
    officialKey: strField(section, 'official_key', ''), indexBytes: intField(section, 'index_bytes', 0),
    timeoutSeconds: intField(section, 'timeout_seconds', 0), lifetimeSeconds: intField(section, 'lifetime_seconds', 0),
    downloads: intField(section, 'downloads', 0),
  };
  return { bundledIndexSha256, limits, targets, market };
}

/** 解析 `config/yezi.toml` 原文为前端只读配置快照（缺段回退基线默认）。 */
export function parseProjectConfig(toml: string): ProjectConfigSnapshot {
  const sections = parseTomlSections(toml);
  const onlineSearchPageSize = Math.max(
    1,
    intField(sections['limits'], 'online_search_page_size', FALLBACK_CONFIG.limits.onlineSearchPageSize),
  );
  const recentViewDisplayLimit = intField(
    sections['limits'],
    'recent_view_display_limit',
    FALLBACK_CONFIG.limits.recentViewDisplayLimit,
  );

  return {
    plugins: pluginConfig(sections),
    compileLocks: strArrayField(sections['compile_locks'], 'locked', FALLBACK_CONFIG.compileLocks),
    limits: {
      onlineSearchPageSize,
      recentViewDisplayLimit: isValidRecentViewDisplayLimit(recentViewDisplayLimit)
        ? recentViewDisplayLimit
        : FALLBACK_CONFIG.limits.recentViewDisplayLimit,
    },
    layout: {
      sidebarWidth: intField(sections['layout'], 'sidebar_width', FALLBACK_CONFIG.layout.sidebarWidth),
      sidebarMinWidth: intField(sections['layout'], 'sidebar_min_width', FALLBACK_CONFIG.layout.sidebarMinWidth),
      sidebarMaxWidth: intField(sections['layout'], 'sidebar_max_width', FALLBACK_CONFIG.layout.sidebarMaxWidth),
    },
    cache: {
      detailTtlMinutes: intField(sections['cache'], 'detail_ttl_minutes', FALLBACK_CONFIG.cache.detailTtlMinutes),
    },
    catalog: {
      readmeBadgeMarkers: strArrayField(sections['catalog'], 'readme_badge_markers', []),
      defaultSourceUrl: strField(sections['catalog'], 'default_source_url', FALLBACK_CONFIG.catalog.defaultSourceUrl),
      submitIssueUrl: strField(sections['catalog'], 'submit_issue_url', FALLBACK_CONFIG.catalog.submitIssueUrl),
    },
    launchpad: {
      defaultSourceUrl: strField(sections['launchpad'], 'default_source_url', FALLBACK_CONFIG.launchpad.defaultSourceUrl),
      discussionsRepo: strField(sections['launchpad'], 'discussions_repo', FALLBACK_CONFIG.launchpad.discussionsRepo),
      submitIssueUrl: strField(sections['launchpad'], 'submit_issue_url', FALLBACK_CONFIG.launchpad.submitIssueUrl),
      submitWebUrl: strField(sections['launchpad'], 'submit_web_url', FALLBACK_CONFIG.launchpad.submitWebUrl),
    },
    site: {
      webBaseUrl: strField(sections['site'], 'web_base_url', FALLBACK_CONFIG.site.webBaseUrl).replace(/\/+$/, ''),
      appRepo: strField(sections['site'], 'app_repo', FALLBACK_CONFIG.site.appRepo),
    },
    licenseGate: parseLicenseGateSection(sections['license_gate']),
  };
}

export const PROJECT_CONFIG: ProjectConfigSnapshot = parseProjectConfig(backendConfigToml);

interface RuntimeConfigOverride {
  onlineSearchPageSize?: number;
  recentViewDisplayLimit?: number;
  webBaseUrl?: string;
  appRepo?: string;
  launchpadDiscussionsRepo?: string;
  launchpadSubmitIssueUrl?: string;
}

let runtimeOverride: RuntimeConfigOverride = {};

/** 应用来自后端 `get_runtime_config` 的运行期有效配置（非法值自动忽略）。 */
export function applyRuntimeConfigOverride(
  payload: Partial<RuntimeConfigPayload> | null | undefined,
): void {
  if (!payload) return;
  if (
    typeof payload.online_search_page_size === 'number' &&
    Number.isInteger(payload.online_search_page_size) &&
    payload.online_search_page_size >= 1 &&
    payload.online_search_page_size <= 50
  ) {
    runtimeOverride.onlineSearchPageSize = payload.online_search_page_size;
  }
  if (isValidRecentViewDisplayLimit(payload.recent_view_display_limit)) {
    runtimeOverride.recentViewDisplayLimit = payload.recent_view_display_limit;
  }
  if (isValidHttpsOverride(payload.web_base_url)) {
    runtimeOverride.webBaseUrl = payload.web_base_url.trim().replace(/\/+$/, '');
  }
  if (isValidRepoCoordOverride(payload.app_repo)) {
    runtimeOverride.appRepo = payload.app_repo.trim();
  }
  if (isValidRepoCoordOverride(payload.launchpad_discussions_repo)) {
    runtimeOverride.launchpadDiscussionsRepo = payload.launchpad_discussions_repo.trim();
  }
  if (isValidHttpsOverride(payload.launchpad_submit_issue_url)) {
    runtimeOverride.launchpadSubmitIssueUrl = payload.launchpad_submit_issue_url.trim();
  }
}

export function resetRuntimeConfigOverrideForTest(): void {
  runtimeOverride = {};
}

export function getOnlineSearchPageSize(): number {
  return runtimeOverride.onlineSearchPageSize ?? PROJECT_CONFIG.limits.onlineSearchPageSize;
}

/** 精选页「继续查看」最多展示的最近浏览应用数。 */
export function getRecentViewDisplayLimit(): number {
  return runtimeOverride.recentViewDisplayLimit ?? PROJECT_CONFIG.limits.recentViewDisplayLimit;
}

export function getWebBaseUrl(): string {
  return runtimeOverride.webBaseUrl ?? PROJECT_CONFIG.site.webBaseUrl;
}

export function getAppRepo(): string {
  return runtimeOverride.appRepo ?? PROJECT_CONFIG.site.appRepo;
}

export function getLaunchpadDiscussionsRepo(): string {
  return runtimeOverride.launchpadDiscussionsRepo ?? PROJECT_CONFIG.launchpad.discussionsRepo;
}

export function getLaunchpadSubmitIssueUrl(): string {
  return runtimeOverride.launchpadSubmitIssueUrl ?? PROJECT_CONFIG.launchpad.submitIssueUrl;
}
