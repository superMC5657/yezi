import backendConfigToml from '../../src-tauri/config.toml?raw';

export interface RuntimeConfigPayload {
  default_mirror_url: string;
  online_search_page_size: number;
  web_base_url: string;
  app_repo: string;
  doforce_url: string;
  launchpad_discussions_repo: string;
  launchpad_submit_issue_url: string;
}

export interface ProjectConfigSnapshot {
  compileLocks: string[];
  network: {
    defaultMirrorUrl: string;
  };
  limits: {
    onlineSearchPageSize: number;
  };
  cache: {
    detailTtlMinutes: number;
  };
  catalog: {
    defaultSourceUrl: string;
    submitIssueUrl: string;
  };
  launchpad: {
    defaultSourceUrl: string;
    discussionsRepo: string;
    submitIssueUrl: string;
    submitWebUrl: string;
  };
  trends: {
    doforceUrl: string;
    doforceHost: string;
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
  compileLocks: ['license_gate', 'launchpad', 'trends', 'site', 'catalog.submit_issue_url'],
  network: {
    defaultMirrorUrl: 'https://gh-proxy.com',
  },
  limits: {
    onlineSearchPageSize: 20,
  },
  cache: {
    detailTtlMinutes: 60,
  },
  catalog: {
    defaultSourceUrl: 'https://raw.githubusercontent.com/superMC5657/yezi-catalog/main/catalog.json',
    submitIssueUrl: 'https://github.com/superMC5657/yezi-catalog/issues/new',
  },
  launchpad: {
    defaultSourceUrl: 'https://raw.githubusercontent.com/superMC5657/yezi-launchpad/main/launchpad.json',
    discussionsRepo: 'superMC5657/yezi-launchpad',
    submitIssueUrl: 'https://github.com/superMC5657/yezi-launchpad/issues/new?template=submit-launchpad.yml',
    submitWebUrl: 'https://yezi-web.pages.dev/launchpad/submit',
  },
  trends: {
    doforceUrl: 'https://trend.doforce.dpdns.org/repo',
    doforceHost: 'trend.doforce.dpdns.org',
  },
  site: {
    webBaseUrl: 'https://yezi-web.pages.dev',
    appRepo: 'superMC5657/yezi',
  },
  licenseGate: {
    enabled: true,
    allowed: [],
  },
};

function stripTomlComment(line: string): string {
  let inDouble = false;
  let inSingle = false;
  let escaped = false;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (inDouble) {
      if (escaped) {
        escaped = false;
      } else if (ch === '\\') {
        escaped = true;
      } else if (ch === '"') {
        inDouble = false;
      }
      continue;
    }
    if (inSingle) {
      if (ch === "'") inSingle = false;
      continue;
    }
    if (ch === '"') inDouble = true;
    else if (ch === "'") inSingle = true;
    else if (ch === '#') return line.slice(0, i);
  }
  return line;
}

function unquoteTomlString(raw: string): string | null {
  const s = raw.trim();
  if (s.startsWith('"') && s.endsWith('"') && s.length >= 2) {
    return s
      .slice(1, -1)
      .replace(/\\"/g, '"')
      .replace(/\\\\/g, '\\');
  }
  if (s.startsWith("'") && s.endsWith("'") && s.length >= 2) {
    return s.slice(1, -1);
  }
  return null;
}

function parseTomlSections(toml: string): Record<string, Record<string, string>> {
  const sections: Record<string, Record<string, string>> = {};
  let current = '';
  const lines = toml.split(/\r?\n/);

  for (let i = 0; i < lines.length; i++) {
    const clean = stripTomlComment(lines[i]).trim();
    if (!clean) continue;

    const headerMatch = /^\[([a-zA-Z0-9_.-]+)\]$/.exec(clean);
    if (headerMatch) {
      current = headerMatch[1];
      if (!sections[current]) sections[current] = {};
      continue;
    }

    const eqIdx = clean.indexOf('=');
    if (eqIdx === -1) continue;
    const key = clean.slice(0, eqIdx).trim();
    let val = clean.slice(eqIdx + 1).trim();

    if (val.startsWith('[') && !val.endsWith(']')) {
      while (i + 1 < lines.length && !val.includes(']')) {
        i++;
        const nextClean = stripTomlComment(lines[i]).trim();
        if (nextClean) val += ` ${nextClean}`;
      }
    }

    if (!sections[current]) sections[current] = {};
    sections[current][key] = val;
  }

  return sections;
}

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

function hostFromUrl(rawUrl: string, fallback: string): string {
  try {
    const host = new URL(rawUrl).hostname.toLowerCase();
    return host || fallback;
  } catch {
    return fallback;
  }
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

/** 解析后端 `config.toml` 的 `[license_gate]` 段作为唯一许可名单来源。 */
export function parseLicenseGate(toml: string): { enabled: boolean; allowed: string[] } {
  return parseLicenseGateSection(parseTomlSections(toml)['license_gate']);
}

/** 解析 `src-tauri/config.toml` 原文为前端只读配置快照（缺段回退基线默认）。 */
export function parseProjectConfig(toml: string): ProjectConfigSnapshot {
  const sections = parseTomlSections(toml);
  const defaultMirrorUrl = strField(
    sections['network'],
    'default_mirror_url',
    FALLBACK_CONFIG.network.defaultMirrorUrl,
  ).replace(/\/+$/, '');
  const doforceUrl = strField(sections['trends'], 'doforce_url', FALLBACK_CONFIG.trends.doforceUrl);
  const onlineSearchPageSize = Math.max(
    1,
    intField(sections['limits'], 'online_search_page_size', FALLBACK_CONFIG.limits.onlineSearchPageSize),
  );

  return {
    compileLocks: strArrayField(sections['compile_locks'], 'locked', FALLBACK_CONFIG.compileLocks),
    network: {
      defaultMirrorUrl: defaultMirrorUrl || FALLBACK_CONFIG.network.defaultMirrorUrl,
    },
    limits: {
      onlineSearchPageSize,
    },
    cache: {
      detailTtlMinutes: intField(sections['cache'], 'detail_ttl_minutes', FALLBACK_CONFIG.cache.detailTtlMinutes),
    },
    catalog: {
      defaultSourceUrl: strField(sections['catalog'], 'default_source_url', FALLBACK_CONFIG.catalog.defaultSourceUrl),
      submitIssueUrl: strField(sections['catalog'], 'submit_issue_url', FALLBACK_CONFIG.catalog.submitIssueUrl),
    },
    launchpad: {
      defaultSourceUrl: strField(sections['launchpad'], 'default_source_url', FALLBACK_CONFIG.launchpad.defaultSourceUrl),
      discussionsRepo: strField(sections['launchpad'], 'discussions_repo', FALLBACK_CONFIG.launchpad.discussionsRepo),
      submitIssueUrl: strField(sections['launchpad'], 'submit_issue_url', FALLBACK_CONFIG.launchpad.submitIssueUrl),
      submitWebUrl: strField(sections['launchpad'], 'submit_web_url', FALLBACK_CONFIG.launchpad.submitWebUrl),
    },
    trends: {
      doforceUrl,
      doforceHost: hostFromUrl(doforceUrl, FALLBACK_CONFIG.trends.doforceHost),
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
  defaultMirrorUrl?: string;
  onlineSearchPageSize?: number;
  webBaseUrl?: string;
  appRepo?: string;
  doforceUrl?: string;
  launchpadDiscussionsRepo?: string;
  launchpadSubmitIssueUrl?: string;
}

let runtimeOverride: RuntimeConfigOverride = {};

/** 应用来自后端 `get_runtime_config` 的运行期有效配置（非法值自动忽略）。 */
export function applyRuntimeConfigOverride(
  payload: Partial<RuntimeConfigPayload> | null | undefined,
): void {
  if (!payload) return;
  if (isValidHttpsOverride(payload.default_mirror_url)) {
    runtimeOverride.defaultMirrorUrl = payload.default_mirror_url.trim().replace(/\/+$/, '');
  }
  if (
    typeof payload.online_search_page_size === 'number' &&
    Number.isInteger(payload.online_search_page_size) &&
    payload.online_search_page_size >= 1 &&
    payload.online_search_page_size <= 50
  ) {
    runtimeOverride.onlineSearchPageSize = payload.online_search_page_size;
  }
  if (isValidHttpsOverride(payload.web_base_url)) {
    runtimeOverride.webBaseUrl = payload.web_base_url.trim().replace(/\/+$/, '');
  }
  if (isValidRepoCoordOverride(payload.app_repo)) {
    runtimeOverride.appRepo = payload.app_repo.trim();
  }
  if (isValidHttpsOverride(payload.doforce_url)) {
    runtimeOverride.doforceUrl = payload.doforce_url.trim();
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

export function getDefaultMirrorUrl(): string {
  return runtimeOverride.defaultMirrorUrl ?? PROJECT_CONFIG.network.defaultMirrorUrl;
}

export function getOnlineSearchPageSize(): number {
  return runtimeOverride.onlineSearchPageSize ?? PROJECT_CONFIG.limits.onlineSearchPageSize;
}

export function getDoforceUrl(): string {
  return runtimeOverride.doforceUrl ?? PROJECT_CONFIG.trends.doforceUrl;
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
