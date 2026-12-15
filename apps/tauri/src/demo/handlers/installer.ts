import {
  isInstalledVersionEditable,
  isNodePmSource,
  type DownloadAssetResult,
  type DownloadProgressPayload,
  type InstalledApp,
  type UpdateItem,
  type UpdateRule,
} from '../../types';
import { buildDemoUpdates, summaryToInstalled } from '../fixtures';
import { demoStore, emitDemoEvent, persistDemo, resolveAnyAppSummary } from '../demoState';
import { argNum, argStr, delay, nowSecs, warnUnknownArgs, type InvokeArgs } from './common';

function setInstalled(list: InstalledApp[]): void {
  demoStore().installed = list;
  persistDemo('installed');
}

function withoutApp(appId: string): InstalledApp[] {
  const key = appId.toLowerCase();
  return demoStore().installed.filter((i) => i.app_id.toLowerCase() !== key);
}

interface ActiveDemoDownload {
  attemptId?: number;
  cancelled: boolean;
  phase: 'downloading' | 'installing';
}

const activeDemoDownloads = new Map<string, ActiveDemoDownload>();

async function simulateDemoDownload(
  taskId: string,
  assetName: string,
  enterInstallingPhase: boolean,
  attemptId?: number,
): Promise<void> {
  const key = taskId.trim().toLowerCase();
  const entry: ActiveDemoDownload = { attemptId, cancelled: false, phase: 'downloading' };
  activeDemoDownloads.set(key, entry);
  const total = 20 * 1024 * 1024;
  try {
    for (let step = 1; step <= 5; step += 1) {
      if (entry.cancelled) {
        emitDemoEvent('yezi://download-progress', {
          attempt_id: attemptId,
          task_id: taskId,
          downloaded_bytes: Math.floor((total * (step - 1)) / 5),
          total_bytes: total,
          speed_bytes_per_sec: 0,
          state: 'cancelled',
          message: '下载已取消',
          file_name: assetName,
        });
        throw new Error('download-cancelled: 下载已取消');
      }
      const payload: DownloadProgressPayload = {
        attempt_id: attemptId,
        task_id: taskId,
        downloaded_bytes: Math.floor((total * step) / 5),
        total_bytes: total,
        speed_bytes_per_sec: 5 * 1024 * 1024,
        state: 'downloading',
        file_name: assetName,
      };
      emitDemoEvent('yezi://download-progress', payload);
      await delay(220);
      if (entry.cancelled) {
        emitDemoEvent('yezi://download-progress', {
          attempt_id: attemptId,
          task_id: taskId,
          downloaded_bytes: Math.floor((total * step) / 5),
          total_bytes: total,
          speed_bytes_per_sec: 0,
          state: 'cancelled',
          message: '下载已取消',
          file_name: assetName,
        });
        throw new Error('download-cancelled: 下载已取消');
      }
    }
    emitDemoEvent('yezi://download-progress', {
      attempt_id: attemptId,
      task_id: taskId,
      downloaded_bytes: total,
      total_bytes: total,
      speed_bytes_per_sec: 5 * 1024 * 1024,
      state: 'verified',
      file_name: assetName,
    });
    if (enterInstallingPhase) {
      entry.phase = 'installing';
      emitDemoEvent('yezi://download-progress', {
        attempt_id: attemptId,
        task_id: taskId,
        downloaded_bytes: total,
        total_bytes: total,
        speed_bytes_per_sec: 0,
        state: 'installing',
        file_name: assetName,
      });
    }
  } finally {
    if (activeDemoDownloads.get(key) === entry) {
      activeDemoDownloads.delete(key);
    }
  }
}

/** 任意可解析卡片（精选、本地库、广场、趋势或合法坐标）都可安装；更新场景保留原安装路径与作用域。 */
export async function handleInstallApp(a: InvokeArgs): Promise<InstalledApp> {
  const appId = argStr(a, 'appId');
  const hit = resolveAnyAppSummary(appId);
  if (!hit) throw new Error(`demo: unknown app "${appId}"`);
  const mode = argStr(a, 'mode');
  const assetArg = argStr(a, 'assetName');
  const customInstallDir = argStr(a, 'customInstallDir');
  const existing = demoStore().installed.find((i) => i.app_id.toLowerCase() === hit.id.toLowerCase());
  const isUpdate = Boolean(existing) && (mode === 'update' || (mode === '' && !assetArg && !customInstallDir));
  const assetName =
    assetArg || (isUpdate && existing ? existing.asset_name : `${hit.repo}-${hit.latest_version}-windows-x64.msi`);
  await simulateDemoDownload(hit.id, assetName, true, argNum(a, 'attemptId'));
  const now = Math.floor(Date.now() / 1000);
  const base = summaryToInstalled(hit);
  const installed: InstalledApp =
    isUpdate && existing
      ? {
          ...base,
          installed_at: now,
          install_method: existing.install_method,
          install_path: existing.install_path,
          ...(existing.install_scope !== undefined ? { install_scope: existing.install_scope } : {}),
          ...(existing.uninstall_command !== undefined ? { uninstall_command: existing.uninstall_command } : {}),
          asset_name: assetName,
        }
      : {
          ...base,
          installed_at: now,
          ...(customInstallDir ? { install_path: customInstallDir } : {}),
          asset_name: assetName,
        };
  setInstalled([...withoutApp(hit.id), installed]);
  return installed;
}

export function handleCancelDownload(a: InvokeArgs): boolean {
  const key = argStr(a, 'appId').trim().toLowerCase();
  if (!key) return false;
  const entry = activeDemoDownloads.get(key);
  if (!entry || entry.phase !== 'downloading' || entry.attemptId !== argNum(a, 'attemptId')) return false;
  entry.cancelled = true;
  return true;
}

export async function handleDownloadAsset(a: InvokeArgs): Promise<DownloadAssetResult> {
  const appId = argStr(a, 'appId');
  if (!appId.trim()) throw new Error('demo: appId is required');
  const assetName = argStr(a, 'assetName') || `${appId}-demo.msi`;
  await simulateDemoDownload(appId, assetName, false, argNum(a, 'attemptId'));
  return {
    file_path: `C:\\Users\\Demo\\Downloads\\${assetName}`,
    file_name: assetName,
    dir: 'C:\\Users\\Demo\\Downloads',
    sha256: 'demo',
    verified: true,
  };
}

export function handleUninstallApp(a: InvokeArgs): boolean {
  setInstalled(withoutApp(argStr(a, 'appId')));
  return true;
}

export function handleUnmanageApp(a: InvokeArgs): boolean {
  setInstalled(withoutApp(argStr(a, 'appId')));
  return true;
}

export function handleLaunchApp(): boolean {
  return true;
}

/** 演示：无静态版本源的应用探测出一个固定版本并标记为 `probed`。 */
export function handleProbeAppVersion(a: InvokeArgs): string {
  warnUnknownArgs(['appId'], a, 'handleProbeAppVersion');
  const key = argStr(a, 'appId').toLowerCase();
  const list = demoStore().installed;
  const hit = list.find((i) => i.app_id.toLowerCase() === key);
  if (!hit) throw new Error(`demo: unknown app "${argStr(a, 'appId')}"`);
  if (isNodePmSource(hit.install_method)) {
    throw new Error('包管理器托管的应用版本取自 package.json，无需探测');
  }
  if (!isInstalledVersionEditable(hit)) {
    throw new Error('该应用已有版本号，无需探测');
  }
  const version = hit.version.trim() || '1.0.0';
  setInstalled(list.map((i) => (i === hit ? { ...i, version, version_source: 'probed' } : i)));
  demoStore().cachedUpdates = null;
  return version;
}

/** 演示：手动设置或清空无静态版本源应用的版本，并标记为 `manual`。 */
export function handleSetAppVersion(a: InvokeArgs): string {
  warnUnknownArgs(['appId', 'version'], a, 'handleSetAppVersion');
  const appId = argStr(a, 'appId');
  const key = appId.toLowerCase();
  const list = demoStore().installed;
  const hit = list.find((i) => i.app_id.toLowerCase() === key);
  if (!hit) throw new Error(`demo: unknown app "${appId}"`);
  if (isNodePmSource(hit.install_method)) {
    throw new Error('包管理器托管的应用版本取自 package.json，不支持手动修改');
  }
  if (!isInstalledVersionEditable(hit)) {
    throw new Error('该应用由系统或安装器自动识别版本，不支持手动修改');
  }
  const cleaned = argStr(a, 'version').trim();
  if (cleaned) {
    if (cleaned.length > 64 || /\s/.test(cleaned) || !/^[A-Za-z0-9._+-]+$/.test(cleaned) || !/\d/.test(cleaned)) {
      throw new Error('版本号格式无效');
    }
  }
  setInstalled(list.map((i) => (i === hit ? { ...i, version: cleaned, version_source: 'manual' } : i)));
  demoStore().cachedUpdates = null;
  return cleaned;
}

export function handleOpenFolder(): boolean {
  return true;
}

export function handleShowFileInFolder(): boolean {
  return true;
}

export function handleGetInstalledApps(): InstalledApp[] {
  return [...demoStore().installed];
}

export function handleCheckForUpdates(): UpdateItem[] {
  return buildDemoUpdates(demoStore().installed, loadRules());
}

// 缓存快照（DB 同形）：首读时冻结当前已安装集合对应的更新行，此后安装/卸载
// 不改变快照内容；与 live 的 check_for_updates（每次按现状重算）语义区分。
export function handleGetCachedUpdates(): UpdateItem[] {
  const store = demoStore();
  if (!store.cachedUpdates) {
    store.cachedUpdates = buildDemoUpdates([...store.installed], loadRules());
  }
  return store.cachedUpdates.map((u) => ({ ...u }));
}

// 更新规则（对齐 `db/rules.rs`）：读写 `DemoStore.updateRules`（种子见 seed.ts）

function loadRules(): UpdateRule[] {
  return demoStore().updateRules;
}

function isEmptyRule(r: UpdateRule): boolean {
  return !r.is_frozen && !r.is_hidden && r.skipped_version == null;
}

/** 单字段 upsert + 刷新 `updated_at`；三项都撤销的规则直接删除。 */
function upsertRule(appId: string, patch: Partial<Pick<UpdateRule, 'is_frozen' | 'is_hidden' | 'skipped_version'>>): void {
  const id = appId.trim().toLowerCase();
  if (!id) throw new Error('demo: app id is required');
  const list = loadRules();
  let rule = list.find((r) => r.app_id.toLowerCase() === id);
  if (!rule) {
    rule = { app_id: id, is_frozen: false, is_hidden: false, skipped_version: null, updated_at: 0 };
    list.push(rule);
  }
  Object.assign(rule, patch, { updated_at: nowSecs() });
  demoStore().updateRules = list.filter((r) => !isEmptyRule(r));
  persistDemo('updateRules');
}

export function handleGetUpdateRules(): UpdateRule[] {
  return [...loadRules()]
    .sort((x, y) => y.updated_at - x.updated_at)
    .map((r) => ({ ...r }));
}

/** 已锁定的应用不接受跳过版本设置。 */
export function handleSetAppSkipVersion(a: InvokeArgs): boolean {
  warnUnknownArgs(['appId', 'version'], a, 'handleSetAppSkipVersion');
  const appId = argStr(a, 'appId');
  const version = argStr(a, 'version') || null;
  const frozen = loadRules().some((r) => r.app_id.toLowerCase() === appId.toLowerCase() && r.is_frozen);
  if (version !== null && frozen) return true;
  upsertRule(appId, { skipped_version: version });
  return true;
}

/** 锁定时一并清掉跳过版本。 */
export function handleSetAppFrozen(a: InvokeArgs): boolean {
  warnUnknownArgs(['appId', 'isFrozen'], a, 'handleSetAppFrozen');
  const isFrozen = a['isFrozen'] === true;
  upsertRule(argStr(a, 'appId'), isFrozen ? { is_frozen: true, skipped_version: null } : { is_frozen: false });
  return true;
}

export function handleSetAppHidden(a: InvokeArgs): boolean {
  warnUnknownArgs(['appId', 'isHidden'], a, 'handleSetAppHidden');
  upsertRule(argStr(a, 'appId'), { is_hidden: a['isHidden'] === true });
  return true;
}

export function handleSelectFolder(): null {
  return null;
}
