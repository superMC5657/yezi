import { noClaudeId, validatePendingDraft } from './draftValidation';
// 只引类型：services/custom 的运行时依赖 services/api，提前求值会抢在 mock 安装前判定 isTauri。
import type { DraftEntryWire, DraftItemWire, DraftStatus } from '../../services/custom';
import type { AppSummary } from '../../types';
import type { RepoDraft } from '../../services/api/catalog';
import { DRAFT_ALREADY_CATALOGED, DRAFT_ID_CONFLICT } from '../../services/customDraftErrors';
import { parseCanonicalCoord, parseGithubRepo } from '../../services/normalizeId';
import { OFFICIAL_CATEGORIES, type OfficialCategory } from '../../utils/appHelper';
import { PROJECT_CONFIG, parseLicenseGate } from '../../config/projectConfig';
import { demoStore, isCatalogedId, persistDemo, resolveAnyAppSummary } from '../demoState';
import { argStr, nowSecs, warnUnknownArgs, type InvokeArgs } from './common';

export { parseLicenseGate };

/**
 * 「收录」草稿域 mock：读写 `DemoStore.customApps`，模拟状态流转门禁、列表排序与 Issue 预填生成。
 */

/** 与后端 `catalog.submit_issue_url` 同值。 */
const CATALOG_REPO_ISSUES_NEW_URL = PROJECT_CONFIG.catalog.submitIssueUrl;

/** 与 `services/custom.isCollectedStatus` 同口径（`local_collected` 为存储同义值）。 */
function isCollectedStatus(status: string): boolean {
  return status === 'collected' || status === 'local_collected';
}

function load(): DraftEntryWire[] {
  const rows = demoStore().customApps;
  for (const row of rows) row.version_token ??= crypto.randomUUID();
  return rows;
}

function persist(): void {
  persistDemo('customApps');
}

function find(id: string): DraftEntryWire {
  const key = id.trim().toLowerCase();
  const hit = load().find((e) => e.id.toLowerCase() === key);
  if (!hit) throw new Error(`草稿不存在: ${key}`);
  return hit;
}

function snapshot(e: DraftEntryWire): DraftEntryWire {
  return { ...e, item: { ...e.item }, can_delete_archive: e.archived && !isCatalogedId(e.id) };
}

function setStatus(e: DraftEntryWire, status: DraftStatus, prUrl: string | null): DraftEntryWire {
  e.version_token = crypto.randomUUID();
  e.status = status;
  e.pr_url = prUrl;
  e.updated_at = nowSecs();
  persist();
  return snapshot(e);
}

export function handleListCustomApps(a: InvokeArgs): DraftEntryWire[] {
  warnUnknownArgs(['includeArchived'], a, 'handleListCustomApps');
  const includeArchived = a['includeArchived'] === true;
  return load()
    .filter((e) => includeArchived || !e.archived)
    .sort((x, y) => y.updated_at - x.updated_at)
    .map(snapshot);
}

// 演示站没有桌面服务，使用摘要中的平台和关键词预填可编辑字段。
function demoDraftPlatforms(source: string[], text: string): string[] {
  const platforms = [...new Set(source.map(p => p.trim().toLowerCase()).filter(p => p && p !== 'other'))];
  if (platforms.length) return platforms;
  const android = /android/i.test(text);
  const ios = /ios|iphone|ipad/i.test(text);
  if (android !== ios) return [android ? 'android' : 'ios'];
  const desktop = [
    ['windows', /windows|win32|win64|winui|wpf/i],
    ['macos', /macos|mac os|darwin|appkit|cocoa/i],
    ['linux', /linux|appimage|flatpak|(?:^|[\W_])deb(?:$|[\W_])/i],
  ] as const;
  const matches = desktop.filter(([, pattern]) => pattern.test(text));
  return (matches.length === 1 ? matches : desktop).map(([platform]) => platform);
}

const demoCategories: [OfficialCategory, string, RegExp][] = [
  ['system', '系统实用', /remote|desktop|cleaner|launcher|file manager/i],
  ['network', '网络工具', /network|transfer|download|torrent|proxy|vpn/i],
  ['media', '影音视听', /player|video|audio|music|stream|record/i],
  ['security', '安全隐私', /password|security|crypto|2fa|otp|authenticator/i],
  ['dev', '开发工具', /editor|terminal|git|code|developer|api/i],
  ['graphics', '图形设计', /image|paint|photo|screenshot|3d|svg/i],
  ['office', '效率办公', /note|markdown|pdf|office|todo|calendar/i],
  ['reading', '学习阅读', /book|reader|rss|epub|feed/i],
  ['ops', '极客运维', /docker|kubernetes|monitor|database|server/i],
  ['games', '休闲游戏', /game|emulator|arcade/i],
];

export function handleMoveInToDraft(a: InvokeArgs): DraftEntryWire {
  warnUnknownArgs(['app'], a, 'handleMoveInToDraft');
  const app = a['app'] as AppSummary | undefined;
  const coord = parseCanonicalCoord(app?.id);
  const forge = app?.forge?.trim().toLowerCase();
  if (!app || !coord || app.id.includes(':') || (forge && forge !== 'github')) {
    throw new Error('demo: expected GitHub owner/repo');
  }
  const owner = app.owner.trim() || coord.owner;
  const repo = app.repo.trim() || coord.repo;
  if (owner.toLowerCase() !== coord.owner || repo.toLowerCase() !== coord.repo) {
    throw new Error('demo: repository coordinates do not match the application ID');
  }
  const name = app.name.trim() || repo;
  const description = app.description.trim() || name;
  const text = [name, repo, description].join(' ');
  const platforms = demoDraftPlatforms(app.platforms, text);
  const lower = repo.toLowerCase();
  const dirs = [...new Set([repo, lower])];
  const candidates = [...new Set([...dirs, lower.replace(/[.-]/g, '')].filter(Boolean))];
  const source = app.category.trim().toLowerCase();
  const valid = OFFICIAL_CATEGORIES.find(key => key === source);
  const [category, categoryName] = valid
    ? [valid, app.category_name.trim() || valid]
    : demoCategories.find(([, , pattern]) => pattern.test(text + ' ' + (app.description_en ?? '')))
      ?? ['dev', '开发工具'];
  const version = app.latest_version?.trim();
  const homepage = app.homepage?.trim();
  const item: DraftItemWire = {
    ...app,
    id: coord.id, owner, repo, name, description, platforms, category,
    category_name: categoryName,
    icon: /^https?:\/\//i.test(app.icon.trim()) ? app.icon.trim() : '',
    homepage: homepage && /^https?:\/\//i.test(homepage) ? homepage : 'https://github.com/' + owner + '/' + repo,
    default_version: !version || /^(latest|\.\.\.)$/i.test(version) ? 'v0.1.0' : version,
    license: app.license.trim() || 'OpenSource',
    aliases: [...new Set([name.toLowerCase(), lower, coord.id])],
    install_dirs: dirs,
    search_subdirs: ['bin'],
    publishers: [owner],
    identifiers: Object.fromEntries(platforms.map(p => [
      p, p === 'windows' ? candidates.map(value => value + '.exe') : [...candidates],
    ])),
  };
  return persistCustomApp(item, 'move-in');
}

/** 演示站不联网：趋势、广场等示例数据里有的仓库带上资料，其余只填仓库坐标。 */
export function handleDraftFromRepo(a: InvokeArgs): RepoDraft {
  warnUnknownArgs(['repo'], a, 'handleDraftFromRepo');
  const coord = parseGithubRepo(argStr(a, 'repo'));
  if (!coord) return { status: 'invalid_repo' };
  const { id } = coord;
  if (load().some((e) => e.id.toLowerCase() === id)) return { status: 'draft_exists', id };
  if (isCatalogedId(id)) return { status: 'cataloged', id };
  return { status: 'created', entry: handleMoveInToDraft({ app: resolveAnyAppSummary(id) }) };
}

export function handleSaveCustomApp(a: InvokeArgs): DraftEntryWire {
  warnUnknownArgs(['item', 'intent'], a, 'handleSaveCustomApp');
  const item = a['item'] as DraftItemWire | undefined;
  if (!item || typeof item.id !== 'string' || !item.id) throw new Error('demo: invalid custom app payload');
  const intent = a['intent'];
  if (intent == null || intent === 'create') return persistCustomApp(item, intent ?? undefined);
  if (typeof intent !== 'object' || !('edit' in intent) || typeof intent.edit !== 'string') {
    throw new Error('demo: invalid draft write intent');
  }
  return persistCustomApp(item, 'edit', intent.edit);
}

/** 模拟持久层的编辑/创建规则；旧调用不传入意图，仍保留 upsert。 */
function persistCustomApp(
  item: DraftItemWire,
  intent?: 'create' | 'edit' | 'move-in',
  versionToken?: string,
): DraftEntryWire {
  const key = item.id.toLowerCase();
  const list = load();
  const existing = list.find((e) => e.id.toLowerCase() === key);
  const t = nowSecs();
  let payload = { ...item, id: key, is_verified: false };
  if (intent === 'edit') {
    if (!existing) throw new Error(`草稿不存在: ${key}`);
    if (existing.archived || existing.status !== 'draft') throw new Error(`条目已不在草稿中，无法保存: ${key}`);
    if (!versionToken || versionToken !== existing.version_token) throw new Error('条目已变更，请刷新后重试');
    const { install_dirs, search_subdirs, publishers, stars, forks } = existing.item;
    payload = { ...payload, install_dirs, search_subdirs, publishers, stars, forks };
  } else if (intent) {
    if (existing) throw new Error(`${DRAFT_ID_CONFLICT} 已存在相同 ID：${key}`);
    if (isCatalogedId(key)) throw new Error(`${DRAFT_ALREADY_CATALOGED} 应用目录里已有 ${key}`);
    if (intent === 'create') {
      payload = { ...payload, install_dirs: [], search_subdirs: [], publishers: [], stars: 0, forks: 0 };
    }
  }
  if (existing) {
    existing.version_token = crypto.randomUUID();
    existing.item = payload;
    existing.updated_at = t;
    persist();
    return snapshot(existing);
  }
  const created: DraftEntryWire = {
    id: key,
    item: payload,
    version_token: crypto.randomUUID(),
    status: 'draft',
    pr_url: null,
    created_at: t,
    updated_at: t,
    archived: false,
  };
  list.push(created);
  persist();
  return snapshot(created);
}

export function handleDeleteCustomApp(a: InvokeArgs): boolean {
  warnUnknownArgs(['id', 'versionToken'], a, 'handleDeleteCustomApp');
  const key = argStr(a, 'id').toLowerCase();
  const list = load();
  const idx = list.findIndex((e) => e.id.toLowerCase() === key);
  if (idx < 0 || (list[idx].archived && isCatalogedId(list[idx].id)) || list[idx].version_token !== argStr(a, 'versionToken')) return false;
  list.splice(idx, 1);
  persist();
  return true;
}

export function handleCollectLocalApp(a: InvokeArgs): DraftEntryWire {
  warnUnknownArgs(['id'], a, 'handleCollectLocalApp');
  const e = find(argStr(a, 'id'));
  if (e.archived) throw new Error(`草稿已转正归档，无需重复收录: ${e.id}`);
  if (e.status === 'submitted') throw new Error(`已提交行不可重复收录: ${e.id}`);
  return setStatus(e, 'collected', e.pr_url ?? null);
}

export function handleRevertCollectedApp(a: InvokeArgs): DraftEntryWire {
  warnUnknownArgs(['id'], a, 'handleRevertCollectedApp');
  const e = find(argStr(a, 'id'));
  if (e.archived) throw new Error(`草稿已转正归档，不可退回草稿: ${e.id}`);
  if (e.status === 'submitted') throw new Error(`已提交行不可退回草稿: ${e.id}`);
  if (!isCollectedStatus(e.status)) throw new Error(`仅已收录行可退回草稿: ${e.id}`);
  return setStatus(e, 'draft', null);
}

export function handleWithdrawSubmitted(a: InvokeArgs): DraftEntryWire {
  warnUnknownArgs(['id'], a, 'handleWithdrawSubmitted');
  const e = find(argStr(a, 'id'));
  if (e.archived) throw new Error(`已转正归档行不可标记为未提交: ${e.id}`);
  if (e.status !== 'submitted') throw new Error(`仅已提交行可标记为未提交: ${e.id}`);
  return setStatus(e, 'collected', null);
}

/** 与后端 `ensure_collected_for_pr` 同口径：仅已收录行可走 Issue 链路。 */
function ensureCollectedForPr(e: DraftEntryWire): void {
  if (e.status === 'submitted') throw new Error(`已提交行不可重复提交: ${e.id}`);
  if (!isCollectedStatus(e.status)) throw new Error('须先收录进本地再提交 Issue');
}

export function handleMarkCustomSubmitted(a: InvokeArgs): DraftEntryWire {
  warnUnknownArgs(['id', 'prUrl'], a, 'handleMarkCustomSubmitted');
  const prUrl = argStr(a, 'prUrl').trim();
  if (!prUrl) throw new Error('提交链接 pr_url 不可为空');
  if (!prUrl.startsWith('https://')) throw new Error('提交链接 pr_url 必须为 https 链接');
  const e = find(argStr(a, 'id'));
  if (e.archived) throw new Error(`草稿已转正归档，无需重复提交: ${e.id}`);
  ensureCollectedForPr(e);
  return setStatus(e, 'submitted', prUrl);
}

// Issue 预填（对齐 `normalize_pr_item` + `pr_single_payload_json`）

const IDENTIFIER_KEY_RANK: Record<string, number> = { windows: 0, linux: 1, macos: 2, android: 3, ios: 4 };

function inlineStrArray(arr: readonly string[]): string {
  return `[${arr.map((s) => JSON.stringify(s)).join(', ')}]`;
}

function nonBlank(s: string | null | undefined): s is string {
  return typeof s === 'string' && s.trim() !== '';
}

/** 生成单条 Issue 预填 JSON 载荷（2 空格缩进、内联字符串数组、省略空值字段并将副本 `is_verified` 置 true）。 */
function prPayloadJson(item: DraftItemWire): string {
  const fields: string[] = [];
  const put = (key: string, rendered: string): void => {
    fields.push(`  ${JSON.stringify(key)}: ${rendered}`);
  };
  put('id', JSON.stringify(item.id));
  put('name', JSON.stringify(item.name));
  put('owner', JSON.stringify(item.owner));
  put('repo', JSON.stringify(item.repo));
  if (item.release_repo) put('release_repo', JSON.stringify(item.release_repo));
  if (nonBlank(item.icon)) put('icon', JSON.stringify(item.icon));
  if (nonBlank(item.icon_bg)) put('icon_bg', JSON.stringify(item.icon_bg));
  if (nonBlank(item.description)) put('description', JSON.stringify(item.description));
  if (nonBlank(item.description_en)) put('description_en', JSON.stringify(item.description_en));
  put('category', JSON.stringify(item.category));
  put('category_name', JSON.stringify(item.category_name));
  if (item.aliases.length > 0) put('aliases', inlineStrArray(item.aliases));
  put('default_version', JSON.stringify(item.default_version));
  put('license', JSON.stringify(noClaudeId(item.license) ?? item.license));
  if (item.stars !== 0) put('stars', String(item.stars));
  if (item.forks !== 0) put('forks', String(item.forks));
  put('is_verified', 'true');
  if (nonBlank(item.homepage)) put('homepage', JSON.stringify(item.homepage));
  if (item.platforms.length > 0) put('platforms', inlineStrArray(item.platforms));
  const idKeys = Object.keys(item.identifiers)
    .filter((k) => item.identifiers[k].length > 0)
    .sort((x, y) => (IDENTIFIER_KEY_RANK[x] ?? 99) - (IDENTIFIER_KEY_RANK[y] ?? 99) || x.localeCompare(y));
  if (idKeys.length > 0) {
    const rows = idKeys.map(
      (k, i) => `    ${JSON.stringify(k)}: ${inlineStrArray(item.identifiers[k])}${i + 1 < idKeys.length ? ',' : ''}`,
    );
    put('identifiers', `{\n${rows.join('\n')}\n  }`);
  }
  return `{\n${fields.join(',\n')}\n}`;
}

function prIssueUrl(e: DraftEntryWire): string {
  const item = e.item;
  const special = noClaudeId(item.license);
  const title = `[收录申请] ${e.id}`;
  const body = [
    '## 收录申请（本地自维护草稿预填）',
    '',
    `- 应用：${item.name} (\`${e.id}\`)`,
    `- 源码仓：${item.owner}/${item.repo}`,
    `- 发布仓：${item.release_repo ?? item.id}`,
    `- 主页：${(item.homepage ?? '').trim()}`,
    `- 协议：${special ?? item.license}`,
    `- 分类：${item.category}（${item.category_name}）`,
    `- 版本：${item.default_version}`,
    `- 状态：${e.status}`,
    '',
    special ? 'No-Claude 特殊许可，需维护者人工复核上游 LICENSE 原文。' : '本地校验：已通过提交档 `validate_custom_item(strict)`（canonical id / 必填字段 / 许可名单），payload 见下方 JSON。',
    '',
    '### payload_json',
    '',
    '```json',
    prPayloadJson(item),
    '```',
    '',
  ].join('\n');
  return `${CATALOG_REPO_ISSUES_NEW_URL}?title=${encodeURIComponent(title)}&body=${encodeURIComponent(body)}`;
}

export function handleGetCustomAppPrUrl(a: InvokeArgs): string {
  warnUnknownArgs(['id'], a, 'handleGetCustomAppPrUrl');
  const e = find(argStr(a, 'id'));
  ensureCollectedForPr(e);
  return prIssueUrl(e);
}

export function handleGetCustomAppPrPayload(a: InvokeArgs): string {
  warnUnknownArgs(['id'], a, 'handleGetCustomAppPrPayload');
  const e = find(argStr(a, 'id'));
  ensureCollectedForPr(e);
  return prPayloadJson(e.item);
}

const LICENSE_GATE = PROJECT_CONFIG.licenseGate;

export function handleGetLicenseAllowlist(): { enabled: boolean; allowed: string[] } {
  return { enabled: LICENSE_GATE.enabled, allowed: [...LICENSE_GATE.allowed] };
}

export function handleValidateCustomDraft(a: InvokeArgs) {
  warnUnknownArgs(['item', 'strict'], a, 'handleValidateCustomDraft');
  const item = a['item'] as DraftItemWire;
  const strict = a['strict'] === true;
  const errors = validatePendingDraft(
    { ...item, homepage: item.homepage ?? '' }, strict ? 'submit' : 'draft', handleGetLicenseAllowlist(),
  );
  return Object.entries(errors).map(([field, code]) => ({ field, code }));
}
