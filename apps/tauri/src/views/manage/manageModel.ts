import type { AppSummary, DownloadTaskItem, InstalledApp, UpdateItem, UpdateRule } from '../../types';
import { resolveInstalledAppName } from '../../utils/appHelper';
import { normalizeId } from '../../services/normalizeId';
import type { PlatformId } from '../../lib/platformFilter';

export type InstalledFilterTabId = 'all' | 'updatable' | 'frozen' | 'hidden' | 'downloads';
export type InstalledSortOrder = 'recent' | 'name';

const INSTALL_METHOD_LABELS: Readonly<Record<string, string>> = {
  msi: 'MSI',
  setup_exe: 'Setup',
  installer: 'Installer',
  portable_zip: 'Portable',
  portable_tarball: 'Portable',
  portable_binary: 'Portable',
  dmg: 'DMG',
  pkg: 'PKG',
  deb: 'DEB',
  rpm: 'RPM',
  appimage: 'AppImage',
  winget: 'WinGet',
  external: 'External',
  scanned: 'Local',
  system_import: 'Local',
  npm: 'npm',
  pnpm: 'pnpm',
  yarn: 'Yarn',
  bun: 'Bun',
};

/** 将后端 `install_method` 字段映射为简短规范的技术标签；未知值安全回退原串或空。 */
export function formatInstallMethodLabel(method?: string): string {
  if (!method) return '';
  const key = method.trim().toLowerCase();
  if (!key) return '';
  return Object.prototype.hasOwnProperty.call(INSTALL_METHOD_LABELS, key)
    ? INSTALL_METHOD_LABELS[key] : method.trim();
}

const INSTALL_METHOD_PLATFORMS: Readonly<Record<string, PlatformId>> = {
  msi: 'windows',
  setup_exe: 'windows',
  winget: 'windows',
  dmg: 'macos',
  pkg: 'macos',
  deb: 'linux',
  rpm: 'linux',
  appimage: 'linux',
};

/** 按安装方式推断兜底平台，无法判定的本地安装视为当前宿主平台。 */
export function inferInstalledFallbackPlatforms(
  installMethod?: string,
  hostPlatform: PlatformId = 'windows',
): string[] {
  const key = installMethod?.trim().toLowerCase() ?? '';
  return [Object.prototype.hasOwnProperty.call(INSTALL_METHOD_PLATFORMS, key)
    ? INSTALL_METHOD_PLATFORMS[key] : hostPlatform];
}

interface InstalledRuleStats {
  /** 「全部」签：未隐藏的条数。 */
  allCount: number;
  updatableCount: number;
  frozenCount: number;
  hiddenCount: number;
}

/** 选出有已装行、未隐藏且未锁定的可用更新项（保持已装列表顺序）。 */
export function selectUpdatableInstalled(
  installedApps: InstalledApp[],
  rulesByAppId: ReadonlyMap<string, UpdateRule>,
  updatesById: ReadonlyMap<string, UpdateItem>,
): UpdateItem[] {
  const out: UpdateItem[] = [];
  for (const app of installedApps) {
    const key = normalizeId(app.app_id);
    const rule = rulesByAppId.get(key);
    if (rule?.is_hidden || rule?.is_frozen) continue;
    const update = updatesById.get(key);
    if (update) out.push(update);
  }
  return out;
}

/** 汇总已安装应用的全部/可更新/已锁定计数（排除已隐藏应用）。 */
export function computeInstalledStats(
  installedApps: InstalledApp[],
  rulesByAppId: ReadonlyMap<string, UpdateRule>,
  updatesById: ReadonlyMap<string, UpdateItem> = new Map(),
): InstalledRuleStats {
  let allCount = 0;
  let frozenCount = 0;
  let hiddenCount = 0;
  let updatableCount = 0;

  for (const app of installedApps) {
    const key = normalizeId(app.app_id);
    const rule = rulesByAppId.get(key);
    if (rule?.is_hidden) {
      hiddenCount++;
      continue;
    }
    allCount++;
    if (rule?.is_frozen) frozenCount++;
    else if (updatesById.has(key)) updatableCount++;
  }
  return { allCount, updatableCount, frozenCount, hiddenCount };
}

/** 按规则表生成大小写归一的规则查找索引。 */
export function buildRulesMap(updateRules: UpdateRule[] = []): Map<string, UpdateRule> {
  const map = new Map<string, UpdateRule>();
  for (const rule of updateRules) {
    map.set(normalizeId(rule.app_id), rule);
  }
  return map;
}

/** 按可用更新列表生成小写规范 app_id → 更新项索引，供已装行就地呈现版本差与升级动作。 */
export function buildUpdatesMap(updates: UpdateItem[] = []): Map<string, UpdateItem> {
  return new Map(updates.map((u) => [normalizeId(u.app_id), u]));
}

/** 按目录应用列表生成小写规范 id 查找索引，供各管理视图复用。 */
export function buildCatalogLookup(apps: readonly AppSummary[] = []): Map<string, AppSummary> {
  return new Map(apps.map((a) => [a.id.toLowerCase(), a]));
}

/** 页内搜索词命中判定：显示名、原始名、app_id 或安装路径包含关键词（大小写不敏感，空词恒命中）。 */
export function matchesInstalledSearch(app: InstalledApp, catalogById: ReadonlyMap<string, AppSummary>, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return (
    resolveInstalledAppName(app, catalogById).toLowerCase().includes(q) ||
    app.app_name.toLowerCase().includes(q) ||
    app.app_id.toLowerCase().includes(q) ||
    Boolean(app.install_path && app.install_path.toLowerCase().includes(q))
  );
}

/** 已安装列表筛选 + 搜索 + 排序纯函数。 */
export function filterAndSortInstalledApps(
  installedApps: InstalledApp[],
  catalogById: ReadonlyMap<string, AppSummary>,
  rulesByAppId: ReadonlyMap<string, UpdateRule>,
  tab: InstalledFilterTabId,
  searchQuery: string,
  sortOrder: InstalledSortOrder,
  updatesById: ReadonlyMap<string, UpdateItem> = new Map(),
): InstalledApp[] {
  const filtered = installedApps.filter((app) => {
    const key = normalizeId(app.app_id);
    const rule = rulesByAppId.get(key);
    if (Boolean(rule?.is_hidden) !== (tab === 'hidden')) return false;
    if (tab === 'updatable' && (rule?.is_frozen || !updatesById.has(key))) return false;
    if (tab === 'frozen' && !rule?.is_frozen) return false;
    return matchesInstalledSearch(app, catalogById, searchQuery);
  });

  if (sortOrder === 'name') {
    return [...filtered].sort((a, b) =>
      resolveInstalledAppName(a, catalogById).localeCompare(resolveInstalledAppName(b, catalogById)),
    );
  }

  return [...filtered].sort((a, b) => (b.installed_at || 0) - (a.installed_at || 0));
}

/** 下载分页搜索词命中判定：匹配应用名、文件名或规范 ID（大小写不敏感）。 */
export function matchesDownloadTaskSearch(task: DownloadTaskItem, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return (
    task.appName.toLowerCase().includes(q) ||
    task.assetName.toLowerCase().includes(q) ||
    task.rawAppId.toLowerCase().includes(q) ||
    task.appId.toLowerCase().includes(q)
  );
}

/** 下载分页过滤与排序：进行中任务置顶，其余按结束/开始时间倒序。 */
export function filterAndSortDownloadTasks(
  tasks: readonly DownloadTaskItem[],
  searchQuery: string,
): DownloadTaskItem[] {
  const isActive = (s: DownloadTaskItem['status']) => s === 'downloading' || s === 'installing';
  return tasks
    .filter((task) => matchesDownloadTaskSearch(task, searchQuery))
    .sort((a, b) => {
      const aActive = isActive(a.status);
      const bActive = isActive(b.status);
      if (aActive !== bActive) return aActive ? -1 : 1;
      return (b.finishedAt ?? b.startedAt) - (a.finishedAt ?? a.startedAt);
    });
}
