/**
 * Canonical App Id 前端归一入口（与后端 `crates/yezi-model/src/coord.rs` 解析分支对齐）。
 * 可解析坐标转为 canonical id，不可解析回退 `trim().toLowerCase()`。
 */

type CanonicalForge = 'github' | 'codeberg' | 'gitea' | 'gitlab';

interface ParsedCanonicalCoord {
  id: string;
  forge: CanonicalForge;
  forge_host: string;
  owner: string;
  repo: string;
}

/** forge 前缀短语法别名表（后端 `RepositoryUrlParser` 分支 2 同表）。 */
const FORGE_PREFIX_ALIASES: Record<string, CanonicalForge> = {
  github: 'github',
  gh: 'github',
  codeberg: 'codeberg',
  cb: 'codeberg',
  gitea: 'gitea',
  gt: 'gitea',
  gitlab: 'gitlab',
  gl: 'gitlab',
};

const FORGE_DEFAULT_HOSTS: Record<CanonicalForge, string> = {
  github: 'github.com',
  codeberg: 'codeberg.org',
  gitea: 'gitea.com',
  gitlab: 'gitlab.com',
};

/** URL 才有默认端口。前缀短语法传入的端口按原值保留。 */
function normalizeUrlHost(raw: string, https: boolean): string {
  const host = raw.trim().toLowerCase();
  const port = https ? ':443' : ':80';
  const bare = host.endsWith(port) ? host.slice(0, -port.length) : host;
  return bare.endsWith('.') && !bare.endsWith('..') ? bare.slice(0, -1) : bare;
}

/** 只用域名判断 forge，完整 host（含自建端口）仍参与 ID 构造。 */
function hostnameOf(host: string): string | null {
  const [domain, port, extra] = host.split(':');
  if (extra !== undefined || (port !== undefined && (!/^\d+$/.test(port) || +port < 1 || +port > 65535))) {
    return null;
  }
  const name = domain.replace(/\.$/, '');
  if (name.length > 253 || !name.split('.').every(label => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/i.test(label))) {
    return null;
  }
  return name;
}

function gitlabInstance(hostname: string): boolean {
  return hostname === 'intranet' || hostname.includes('gitlab');
}

function forgeFromHost(hostname: string): CanonicalForge {
  for (const forge of ['github', 'codeberg', 'gitlab'] as const) {
    const domain = FORGE_DEFAULT_HOSTS[forge];
    if (hostname === domain || hostname.endsWith('.' + domain)) return forge;
  }
  return gitlabInstance(hostname) ? 'gitlab' : 'gitea';
}

function validCoordSegment(s: string): boolean {
  return s !== '' && s !== '.' && s !== '..' && !/[?#/\\:@%\s]/.test(s);
}

function cleanRepoPart(repo: string): string {
  return repo.split(/[?#]/, 1)[0].replace(/\.git$/i, '');
}

function gitlabHostPrefix(first: string): boolean {
  return /[.:]/.test(first) || /^(gitlab|intranet)$/i.test(first);
}

/** canonical id 构造（后端 `UniversalRepoCoord::to_app_id` 镜像，调用方统一小写）。 */
function toAppId(forge: CanonicalForge, host: string, owner: string, repo: string): string {
  if (forge === 'github' && host === 'github.com') return `${owner}/${repo}`;
  const ambiguousGroup = forge === 'gitlab' && owner.includes('/') && gitlabHostPrefix(owner.split('/')[0]);
  if (host === FORGE_DEFAULT_HOSTS[forge] && !ambiguousGroup) return `${forge}:${owner}/${repo}`;
  if (forge === 'gitlab' && !gitlabHostPrefix(host)) return `gitlab:${host}./${owner}/${repo}`;
  return `${forge}:${host}/${owner}/${repo}`;
}

function buildParsedCoord(
  forge: CanonicalForge,
  host: string,
  owner: string,
  repo: string,
): ParsedCanonicalCoord | null {
  if (!validCoordSegment(repo)) return null;
  if (forge === 'gitlab') {
    if (repo.startsWith('.') || owner.split('/').some(group => group.startsWith('.') || !validCoordSegment(group))) return null;
  } else if (!validCoordSegment(owner)) return null;
  return {
    id: toAppId(forge, host, owner, repo).toLowerCase(),
    forge,
    forge_host: host,
    owner,
    repo,
  };
}

function gitlabProject(host: string, path: string): ParsedCanonicalCoord | null {
  const sections = path.replace(/\/$/, '').split('/');
  const repo = sections.pop();
  if (!repo || !sections.length) return null;
  return buildParsedCoord('gitlab', host, sections.join('/'), cleanRepoPart(repo));
}

/** 保留填写时的仓库大小写，查询键与 Rust RepositoryUrlParser 对齐。 */
function parseRepoCoord(input: unknown): ParsedCanonicalCoord | null {
  if (typeof input !== 'string' || /\p{Cc}/u.test(input)) return null;
  const s = input.trim();
  const https = s.startsWith('https://');
  if (https || s.startsWith('http://')) {
    const raw = s.slice(https ? 8 : 7);
    const parts = raw.split('/').filter(Boolean);
    if (parts.length < 3) return null;
    const host = normalizeUrlHost(parts[0], https);
    const hostname = hostnameOf(host);
    if (!hostname) return null;
    const forge = /^[^.:]+\.$/.test(parts[0]) ? 'gitlab' : forgeFromHost(hostname);
    if (forge === 'gitlab') {
      const path = raw.slice(raw.indexOf('/') + 1).split(/[?#]/, 1)[0].split('/-/', 1)[0];
      return gitlabProject(host, path);
    }
    return buildParsedCoord(forge, host, parts[1].trim(), cleanRepoPart(parts[2].trim()));
  }

  const colon = s.indexOf(':');
  const forge = colon < 0 ? 'github' : FORGE_PREFIX_ALIASES[s.slice(0, colon).toLowerCase()];
  if (typeof forge !== 'string' || (colon < 0 && s.includes(' '))) return null;
  const path = s.slice(colon + 1);
  if (forge === 'gitlab') {
    const [first, ...rest] = path.split('/');
    if (rest.length >= 2 && rest[1] && gitlabHostPrefix(first)) {
      const host = first.toLowerCase().replace(/^([^.:]+)\.$/, '$1');
      return hostnameOf(host) ? gitlabProject(host, rest.join('/')) : null;
    }
    return gitlabProject(FORGE_DEFAULT_HOSTS.gitlab, path);
  }
  const parts = path.split('/').filter(Boolean);
  const customHost = colon >= 0 && parts.length === 3;
  if (!customHost && parts.length !== 2) return null;
  const host = customHost ? parts[0].trim().toLowerCase() : FORGE_DEFAULT_HOSTS[forge];
  if (customHost && !hostnameOf(host)) return null;
  return buildParsedCoord(forge, host, parts[parts.length - 2].trim(), cleanRepoPart(parts[parts.length - 1].trim()));
}

/** 查询和匹配使用全小写坐标。 */
export function parseCanonicalCoord(input: unknown): ParsedCanonicalCoord | null {
  const coord = parseRepoCoord(input);
  return coord && { ...coord, owner: coord.owner.toLowerCase(), repo: coord.repo.toLowerCase() };
}

/** 投稿输入框在预检前用相同的坐标语法区分候选仓库。最终身份由核心预检确认。 */
export function parseLaunchpadCoord(input: string): ParsedCanonicalCoord | null {
  if (typeof input !== 'string') return null;
  const text = input.trim();
  return parseRepoCoord(text.includes(':') ? text : text.replace(/^@+/, '').trim());
}

export function projectUrl(coord: Pick<ParsedCanonicalCoord, 'forge' | 'forge_host' | 'owner' | 'repo'>): string {
  const host = coord.forge_host;
  const marker = coord.forge === 'gitlab' && !/[.:]/.test(host) && !gitlabInstance(host.toLowerCase()) ? '.' : '';
  return `https://${host}${marker}/${coord.owner}/${coord.repo}`;
}

/** 识别用户填写的 GitHub 仓库（后端 `parse_github_repo` 对应）：可带 `@`，网址可省略协议。 */
export function parseGithubRepo(input: string): ParsedCanonicalCoord | null {
  const text = input.trim().replace(/^@+/, '');
  const coord = parseRepoCoord(text) ?? parseRepoCoord('https://' + text);
  if (coord?.forge !== 'github' || coord.forge_host.replace(/^www\./, '') !== FORGE_DEFAULT_HOSTS.github) return null;
  return buildParsedCoord('github', FORGE_DEFAULT_HOSTS.github, coord.owner, coord.repo);
}

/** 解析 canonical id；不可解析时返回 null。 */
export function canonicalAppId(id: unknown): string | null {
  return parseRepoCoord(id)?.id ?? null;
}

/** id 归一（后端 `canonical_lookup_id` 同语义）：可解析直取 canonical，不可解析回退 `trim().toLowerCase()`，非字符串按空处理。 */
export function normalizeId(id: unknown): string {
  if (typeof id !== 'string') return '';
  const trimmed = id.trim();
  if (!trimmed) return '';
  return canonicalAppId(trimmed) ?? trimmed.toLowerCase();
}

/** 裸 owner/repo 仅表示默认 GitHub 宿主，非默认端口也有独立的规范键。 */
export function coordKeyOf(
  { id, owner, repo, forge }: { id?: unknown; owner?: unknown; repo?: unknown; forge?: unknown },
  idKey = normalizeId(id),
): string {
  const source = typeof forge === 'string' ? forge.trim().toLowerCase() : '';
  // local: 等内部标识可能仍需按所属 GitHub 坐标识别私有仓库。
  if ((idKey.includes(':') && canonicalAppId(idKey)?.includes(':')) || (source && source !== 'github')) return '';
  if (typeof owner !== 'string' || typeof repo !== 'string') return '';
  const o = owner.trim();
  const r = repo.trim();
  return o && r ? normalizeId(`${o}/${r}`) : '';
}

/** 归一去重保序：去空 + 按小写去重。 */
export function normalizeIdSet(ids: Iterable<unknown>): string[] {
  return [...normalizeIdLowerSet(ids)];
}

/** 归一并去重的 id 集合。 */
export function normalizeIdLowerSet(ids: Iterable<unknown>): Set<string> {
  const out = new Set<string>();
  for (const raw of ids) {
    const k = normalizeId(raw);
    if (k) out.add(k);
  }
  return out;
}
