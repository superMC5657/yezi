/** 收录页与本地库领域模型、线格式转换及「移入收录」操作入口。 */
import type { AppSummary } from '../types';
import { DEFAULT_ICON_BG } from '../styles/tokens';
import { tauriApi } from './api';
import { normalizeId } from './normalizeId';
import { isDraftAlreadyCataloged, isDraftIdConflict } from './customDraftErrors';

/** 草稿状态：`local_collected` 为存储层兼容同义值（判定与 `collected` 等同）。 */
export type DraftStatus = 'draft' | 'submitted' | 'collected' | 'local_collected';

/** 草稿条目（领域形状）：表单、列表、卡片摘要共用。 */
export interface DraftItem {
  id: string;
  name: string;
  owner: string;
  repo: string;
  release_repo?: string;
  icon: string;
  icon_bg: string;
  description: string;
  /** 空串表示未填（线格式 `null` 在转换口归一）。 */
  description_en: string;
  category: string;
  category_name: string;
  aliases: string[];
  default_version: string;
  license: string;
  /** 空串表示未填（线格式 `null` 在转换口归一）。 */
  homepage: string;
  install_dirs: string[];
  search_subdirs: string[];
  publishers: string[];
  platforms: string[];
  identifiers: Record<string, string[]>;
  alternatives?: string[];
  /** 后端真值透传，表单不编辑。 */
  stars?: number;
  forks?: number;
  /** 后端只读投影的入库日 `YYYY-MM-DD`；`itemToWire` 不写回。 */
  added_at?: string;
}

/** 草稿条目（领域形状）：status 已归一到 `DraftStatus`。 */
export interface DraftEntry {
  version_token?: string;
  can_delete_archive?: boolean;
  id: string;
  item: DraftItem;
  status: DraftStatus;
  pr_url?: string | null;
  archived: boolean;
  /** 本地新建条目缺席（后端行为必有）。 */
  updated_at?: number;
}

/** 草稿 payload 线格式（与后端 `CatalogItem` 同形，`is_verified` 入库强制 false）。 */
export interface DraftItemWire {
  id: string;
  name: string;
  owner: string;
  repo: string;
  release_repo?: string;
  icon: string;
  icon_bg: string;
  description: string;
  description_en?: string | null;
  category: string;
  category_name: string;
  aliases: string[];
  default_version: string;
  license: string;
  stars: number;
  forks: number;
  is_verified: boolean;
  homepage?: string | null;
  install_dirs: string[];
  search_subdirs: string[];
  publishers: string[];
  platforms: string[];
  identifiers: Record<string, string[]>;
  alternatives?: string[];
  /** 后端只读投影，读取时可能携带；保存 payload 永不包含。 */
  added_at?: string | null;
}

/** 后端 `custom_apps` 行（线格式）：与 Rust `CustomAppEntry` 同形。 */
export interface DraftEntryWire {
  version_token?: string;
  can_delete_archive?: boolean;
  id: string;
  item: DraftItemWire;
  status: string;
  pr_url?: string | null;
  created_at: number;
  updated_at: number;
  archived: boolean;
}

/** 本地收录态判定唯一口径（`collected` 与磁盘残留 `local_collected` 同义；归档与否由调用方另判）。 */
export function isCollectedStatus(status: unknown): boolean {
  return status === 'collected' || status === 'local_collected';
}

function draftStatusFromWire(status: string): DraftStatus {
  if (status === 'submitted') return 'submitted';
  if (isCollectedStatus(status)) return 'collected';
  return 'draft';
}

function itemFromWire(wire: DraftItemWire): DraftItem {
  return {
    id: wire.id,
    name: wire.name ?? '',
    owner: wire.owner ?? '',
    repo: wire.repo ?? '',
    ...(wire.release_repo ? {release_repo: wire.release_repo} : {}),
    icon: wire.icon ?? '',
    icon_bg: wire.icon_bg ?? '',
    description: wire.description ?? '',
    description_en: typeof wire.description_en === 'string' ? wire.description_en : '',
    category: wire.category ?? '',
    category_name: wire.category_name ?? '',
    aliases: wire.aliases ?? [],
    default_version: wire.default_version ?? 'v0.1.0',
    license: wire.license ?? '',
    homepage: typeof wire.homepage === 'string' ? wire.homepage : '',
    install_dirs: wire.install_dirs ?? [],
    search_subdirs: wire.search_subdirs ?? [],
    publishers: wire.publishers ?? [],
    platforms: wire.platforms ?? [],
    identifiers: wire.identifiers ?? {},
    ...(wire.alternatives && { alternatives: wire.alternatives }),
    stars: typeof wire.stars === 'number' && Number.isFinite(wire.stars) ? wire.stars : 0,
    forks: typeof wire.forks === 'number' && Number.isFinite(wire.forks) ? wire.forks : 0,
  };
}

/** epoch 秒 → UTC `YYYY-MM-DD`；非正或非有限数返回 `undefined`。 */
function formatUtcYmd(epochSecs?: number): string | undefined {
  if (typeof epochSecs !== 'number' || !Number.isFinite(epochSecs) || epochSecs <= 0) {
    return undefined;
  }
  return new Date(epochSecs * 1000).toISOString().slice(0, 10);
}

/** 后端行 → 领域条目（视图与 App 状态一律持有此形状）；`added_at` 优先取 item 投影，缺省由 `created_at` 推导。 */
export function entryFromWire(wire: DraftEntryWire): DraftEntry {
  const item = itemFromWire(wire.item);
  const explicitAddedAt =
    typeof wire.item.added_at === 'string' ? wire.item.added_at.trim() : '';
  const addedAt = explicitAddedAt || formatUtcYmd(wire.created_at);
  if (addedAt) item.added_at = addedAt;
  return {
    id: wire.id,
    item,
    status: draftStatusFromWire(wire.status),
    pr_url: wire.pr_url ?? null,
    archived: wire.archived,
    version_token: wire.version_token,
    can_delete_archive: wire.can_delete_archive,
    updated_at: wire.updated_at,
  };
}

/** 领域 item 转为保存 payload（空串归 `null`，`is_verified` 恒 false，`stars/forks` 保留已有行真值）。 */
export function itemToWire(
  item: DraftItem,
  existing?: Pick<DraftItem, 'stars' | 'forks'>,
): DraftItemWire {
  return {
    id: item.id,
    name: item.name,
    owner: item.owner,
    repo: item.repo,
    ...(item.release_repo?.trim() ? {release_repo: item.release_repo.trim()} : {}),
    icon: item.icon,
    icon_bg: item.icon_bg,
    description: item.description,
    description_en: item.description_en.trim() ? item.description_en : null,
    category: item.category,
    category_name: item.category_name,
    aliases: item.aliases,
    default_version: item.default_version,
    license: item.license,
    stars: existing?.stars ?? item.stars ?? 0,
    forks: existing?.forks ?? item.forks ?? 0,
    is_verified: false,
    homepage: item.homepage.trim() ? item.homepage : null,
    install_dirs: item.install_dirs,
    search_subdirs: item.search_subdirs,
    publishers: item.publishers,
    platforms: item.platforms,
    identifiers: item.identifiers,
    ...(item.alternatives && { alternatives: item.alternatives }),
  };
}

/** 草稿转为卡片摘要；纯 `draft` 且未归档时不带 `source` 以免误标为本地收录。 */
export function itemToSummary(
  item: DraftItem,
  status: DraftStatus,
  archived?: boolean,
): AppSummary & { source?: 'local'; status: string; archived?: boolean } {
  const hasCollectionRecord = archived === true || status !== 'draft';
  return {
    id: item.id,
    name: item.name || item.id,
    owner: item.owner,
    repo: item.repo,
    icon: item.icon,
    icon_bg: item.icon_bg || DEFAULT_ICON_BG,
    description: item.description,
    description_en: item.description_en || undefined,
    stars: typeof item.stars === 'number' && Number.isFinite(item.stars) ? item.stars : 0,
    forks: typeof item.forks === 'number' && Number.isFinite(item.forks) ? item.forks : 0,
    license: item.license,
    latest_version: item.default_version || 'v0.1.0',
    category: item.category || 'dev',
    category_name: item.category_name || item.category || 'dev',
    is_verified: false,
    forge: 'github',
    forge_host: 'github.com',
    homepage: item.homepage || null,
    platforms: [...(item.platforms ?? [])],
    ...(item.added_at ? { added_at: item.added_at } : {}),
    ...(hasCollectionRecord ? { source: 'local' as const } : {}),
    status,
    ...(archived === undefined ? {} : { archived }),
  };
}

/** 本地收录行 → 合并视图摘要（保留 status/archived，供去重与黄标）。 */
export function entryToCollectedSummary(
  entry: DraftEntry,
): AppSummary & { status: string; archived: boolean } {
  return itemToSummary(entry.item, entry.status, entry.archived) as AppSummary & {
    status: string;
    archived: boolean;
  };
}

/** 移入收录结果：成功时带回落库草稿（含 canonical id），失败带回原因供视图本地化提示。 */
interface MoveInResult {
  ok: boolean;
  id: string;
  item?: DraftItemWire;
  error?: string;
  conflict?: boolean;
  cataloged?: boolean;
}

export async function moveInToDraft(app: AppSummary): Promise<MoveInResult> {
  let entry: DraftEntryWire;
  try {
    entry = await tauriApi.moveInToDraft(app);
  } catch (e) {
    return {
      ok: false,
      id: normalizeId(app.id),
      error: e instanceof Error ? e.message : String(e),
      ...(isDraftAlreadyCataloged(e) && { cataloged: true }),
      ...(isDraftIdConflict(e) && { conflict: true }),
    };
  }
  window.dispatchEvent(
    new CustomEvent('yezi:custom-apps-changed', { detail: { id: entry.id } }),
  );
  return { ok: true, id: entry.id, item: entry.item };
}
