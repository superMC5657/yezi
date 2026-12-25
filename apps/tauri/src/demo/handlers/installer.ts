import {
  isInstalledVersionEditable,
  isNodePmSource,
  type DownloadAssetResult,
  type DownloadProgressPayload,
  type InstallPlacement,
  type InstalledApp,
  type UpdateItem,
  type UpdateRule,
} from '../../types';
import type { UninstallOutcome } from '../../services/api/installer';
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
  if (a.expectedVersion !== undefined && argStr(a, 'expectedVersion') !== hit.latest_version) {
    throw new Error('更新版本已变化，请重新检查更新');
  }
  const mode = argStr(a, 'mode');
  const assetArg = argStr(a, 'assetName');
  const customInstallDir = argStr(a, 'customInstallDir').trim();
  const placement = argStr(a, 'placement');
  const existing = demoStore().installed.find((i) => i.app_id.toLowerCase() === hit.id.toLowerCase());
  const isUpdate = Boolean(existing) && (mode === 'update' || (mode === '' && !assetArg && !customInstallDir));
  const bindingToken = argStr(a, 'bindingToken');
  if (bindingToken) {
    const plan = consume(bindingToken);
    if (!existing || !isUpdate || plan.app !== existing || plan.action !== 'bind_update'
      || a.allowUnverified || a.approval) throw new Error('Expired binding');
    demoStore().boundFiles.add(existing);
    demoStore().removalGrants.delete(existing);
  }
  if (isUpdate && existing && existing.install_scope === 'external_inplace'
    && existing.install_method === 'portable_binary' && !demoStore().boundFiles.has(existing)) {
    throw new Error('Binding required');
  }
  const defaultAsset = a.expectedInstallDir !== undefined
    ? `${hit.repo}-${hit.latest_version}-windows-x64.zip`
    : `${hit.repo}-${hit.latest_version}-windows-x64.msi`;
  const assetName = assetArg || (isUpdate && existing ? existing.asset_name : defaultAsset);
  const fresh = isUpdate ? undefined : demoFreshLocation(hit.id, assetName, placement, customInstallDir);
  if (a.expectedInstallDir !== undefined) {
    const target = demoInstallDir(hit.id, placement === 'shared' ? 'shared' : 'portable', customInstallDir, !!demoBundleName(assetName));
    if (!fresh || existing || target !== argStr(a, 'expectedInstallDir')) {
      throw new Error('安装位置已变化，请重新选择安装位置');
    }
  }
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
          ...fresh,
          ...(fresh && placement === 'shared' ? {
            install_path: demoSharedFile(fresh.install_path, `${hit.repo.toLowerCase()}.exe`),
          } : {}),
          asset_name: assetName,
        };
  if (isUpdate && existing) {
    const store = demoStore();
    if (!store.installed.includes(existing)) throw new Error('Installation changed');
    if (store.boundFiles.has(existing)) store.boundFiles.add(installed);
    if (store.toolCommands.has(existing)) store.toolCommands.add(installed);
  }
  setInstalled([...withoutApp(hit.id), installed]);
  const replaced = existing && existing.version !== installed.version ? existing.version : undefined;
  demoStore().history.unshift({
    id: crypto.randomUUID(), installation_id: null, name: installed.app_name, app_id: installed.app_id,
    action: existing && (isUpdate || replaced) ? 'update' : 'install', previous_version: replaced,
    created: nowSecs(), version: installed.version, status: 'completed', target: installed.install_path,
    size_bytes: null, backup: null, can_restore: false, can_delete: false, can_rescan: false,
  });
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

const DEMO_DIRS = {
  portable: 'C:\\Users\\Demo\\AppData\\Local\\Programs\\yezi-apps',
  shared: 'C:\\Users\\Demo\\.local\\bin',
};

function demoJoin(dir: string, name: string): string {
  return dir.replace(/[\\/]$/, '') + (dir.includes('\\') ? '\\' : '/') + name;
}

function demoArchiveKind(name: string) {
  if (/\.zip$/i.test(name)) return 'portable_zip';
  if (/\.(?:tar(?:\.gz|\.xz)?|tgz)$/i.test(name)) return 'portable_tarball';
  return undefined;
}

function demoBundleName(name: string): string | undefined {
  return /^(.+\.app)\.(?:zip|tar(?:\.gz|\.xz)?|tgz)$/i.exec(name)?.[1];
}

/** macOS 应用包只使用本次所选的父目录，其他安装优先用本次选择，再读保存的目录。 */
function demoInstallDir(appId: string, placement: InstallPlacement, dir: string, bundle: boolean): string | null {
  if (bundle) return placement === 'shared' ? null : dir.trim() || '/Applications';
  const configured = demoStore().settings[`${placement}_dir`]?.trim();
  const base = (dir.trim() || configured || DEMO_DIRS[placement])
    .replace(/^%LOCALAPPDATA%(?=[\\/]|$)/i, 'C:\\Users\\Demo\\AppData\\Local')
    .replace(/^(?:~|%USERPROFILE%)(?=[\\/]|$)/i, 'C:\\Users\\Demo')
    .replace(/^C:\\Users\\Demo[\\/].*$/i, path => path.replace(/\//g, '\\'));
  return placement === 'shared' ? base : demoJoin(base, appId.toLowerCase().replace(/[/:]/g, '-'));
}

function demoFreshLocation(
  appId: string, assetName: string, placement: string, dir: string,
): Pick<InstalledApp, 'install_method' | 'install_scope' | 'install_path'> | undefined {
  const archive = demoArchiveKind(assetName);
  if (!archive && !placement && !dir && /\.(?:msi|exe|msix|appx|dmg|pkg|deb|rpm|AppImage)$/i.test(assetName)
    && !/[-_]portable\.exe$/i.test(assetName)) return;
  const bundle = demoBundleName(assetName);
  const parent = demoInstallDir(appId, placement === 'shared' ? 'shared' : 'portable', dir, Boolean(bundle));
  if (parent === null) throw new Error('macOS 应用包不能放进共享目录');
  return {
    install_method: archive ?? 'portable_binary',
    install_scope: bundle ? 'macos_app' : 'yezi_portable',
    install_path: bundle ? demoJoin(parent, bundle) : parent,
  };
}

/** 与 Core 的 `short_path` 同口径：主目录写成 `~`，层级多时只留开头和最后两级。 */
function demoShortPath(path: string): string {
  const [root, ...rest] = path.replace('C:\\Users\\Demo', '~').split('\\');
  return (rest.length > 3 ? [root, '…', ...rest.slice(-2)] : [root, ...rest]).join('\\');
}

function demoSharedFile(dir: string, name: string): string {
  const target = demoJoin(dir, name);
  if (demoStore().installed.some(app => app.install_path === target)) throw new Error('Target already exists');
  return target;
}

function issue(app: InstalledApp, action: string, resource: string) {
  const { reviews } = demoStore();
  for (const [token, plan] of reviews) if (plan.resource === resource) reviews.delete(token);
  const token = crypto.randomUUID();
  reviews.set(token, { app, action, resource });
  return token;
}

function consume(token: string) {
  const { reviews } = demoStore();
  const plan = reviews.get(token);
  if (!plan || !reviews.delete(token)) throw new Error('Expired review');
  return plan;
}

export function handleUninstallApp(a: InvokeArgs): UninstallOutcome {
  const store = demoStore();
  const id = argStr(a, 'appId').toLowerCase();
  const app = store.installed.find(row => row.app_id.toLowerCase() === id);
  if (!app || a.purge) throw new Error('Invalid target');
  if (app.install_scope === 'external_inplace' && app.install_method === 'portable_binary'
    && !store.removalGrants.has(app)) throw new Error('Permission required');
  const token = argStr(a, 'token');
  if (!token) return {
    kind: 'confirm', token: issue(app, 'uninstall', id), purge: false, app_id: app.app_id,
    name: app.app_name, version: app.version, source: app.install_method, target: app.install_path, package: null,
    external_single_file: store.removalGrants.has(app),
  };
  const plan = consume(token);
  if (plan.action !== 'uninstall' || plan.app !== app) throw new Error('Expired review');
  const backup = crypto.randomUUID();
  store.backups.set(backup, app);
  store.history.unshift({
    id: backup, installation_id: crypto.randomUUID(), name: app.app_name, app_id: id,
    action: 'uninstall', created: nowSecs(), version: app.version, status: 'removed', target: app.install_path,
    size_bytes: null, backup: '/demo/backups/' + backup, can_restore: true, can_delete: true, can_rescan: false,
  });
  setInstalled(withoutApp(id));
  return { kind: 'done', token: '', items: [], candidates: [], warning: null };
}

export function handleDemoLifecycle(cmd: string, a: InvokeArgs) {
  const { history, installed, backups, reviews } = demoStore();
  const id = argStr(a, 'id');
  switch (cmd) {
    case 'preview_install_dir': {
      const asset = a.asset as { name?: string; kind?: string; os?: string } | undefined;
      const bundle = asset?.os === 'macos' && asset.kind === demoArchiveKind(asset.name ?? '')
        && Boolean(demoBundleName(asset.name ?? ''));
      const placement = argStr(a, 'placement') === 'shared' ? 'shared' : 'portable';
      const path = demoInstallDir(argStr(a, 'appId'), placement, argStr(a, 'dir'), bundle);
      if (path === null) return null;
      return { path, short: demoShortPath(path) };
    }
    case 'uninstall_history_page': {
      const offset = argNum(a, 'offset') ?? 0;
      return history.slice(offset, offset + (argNum(a, 'count') ?? 20));
    }
    case 'preview_file_consent': {
      const appId = argStr(a, 'appId').toLowerCase();
      const app = installed.find(row => row.app_id.toLowerCase() === appId);
      const action = argStr(a, 'action');
      if (!app || !['bind_file', 'allow_removal'].includes(action)) throw new Error('Invalid request');
      const binding = action === 'bind_file';
      if (app.install_scope !== 'external_inplace' || app.install_method !== 'portable_binary'
        || (binding ? demoStore().boundFiles : demoStore().removalGrants).has(app)) return null;
      return { token: issue(app, binding ? 'bind_update' : action, appId), target: app.install_path, detail: 'Demo · ' + appId };
    }
    case 'preview_action': {
      const action = argStr(a, 'action');
      const app = action === 'restore' || action === 'delete_backup'
        ? backups.get(id) : installed.find(row => row.app_id === id);
      if (!app || !['restore', 'delete_backup', 'bind_file', 'revoke_removal', 'allow_removal',
        'path_add', 'path_remove'].includes(action)) throw new Error('Invalid action');
      return { token: issue(app, action, id), target: app.install_path, detail: 'Demo · ' + id };
    }
    case 'apply_action': {
      const { app, resource, action } = consume(argStr(a, 'token'));
      if (action === 'uninstall') throw new Error('Invalid action');
      if (action === 'restore' || action === 'delete_backup') {
        const record = history.find(row => row.id === resource);
        if (!record || backups.get(resource) !== app) throw new Error('Expired backup');
        if (action === 'restore') {
          if (installed.some(row => row.app_id === app.app_id || row.install_path === app.install_path)) {
            throw new Error('Target already exists');
          }
          setInstalled([...installed, { ...app }]);
        }
        backups.delete(resource);
        record.status = action === 'restore' ? 'restored' : 'deleted';
        record.can_restore = record.can_delete = false;
      } else if (!installed.includes(app)) throw new Error('Expired review');
      else if (action === 'allow_removal') demoStore().removalGrants.add(app);
      else if (action === 'revoke_removal') demoStore().removalGrants.delete(app);
      else if (action === 'bind_file' || action === 'bind_update') {
        demoStore().boundFiles.add(app);
        demoStore().removalGrants.delete(app);
      }
      else if (action === 'path_add') demoStore().toolCommands.add(app);
      else if (action === 'path_remove') demoStore().toolCommands.delete(app);
      return;
    }
    case 'tool_options': {
      const app = installed.find(row => row.app_id === argStr(a, 'appId'));
      if (!app) throw new Error('Invalid app');
      if (app.install_scope === 'external_inplace' && app.install_method === 'portable_binary') {
        const bound = demoStore().boundFiles.has(app);
        const actions = bound ? [] : ['bind_file'];
        if (demoStore().removalGrants.has(app)) actions.push('revoke_removal');
        return { terminal: bound, actions };
      }
      const command = demoStore().toolCommands.has(app) ? 'path_remove' : 'path_add';
      return { terminal: true, actions: isNodePmSource(app.install_method) ? [] : [command] };
    }
    case 'launch_terminal':
      if (!installed.some(row => row.app_id === argStr(a, 'appId'))) throw new Error('Invalid app');
      return;
    case 'revoke_review':
      return reviews.delete(argStr(a, 'token'));
    case 'open_leftover_directory':
      // Demo never issues a leftover scan ticket. Never open a local path here.
      throw new Error('No demo leftover scan');
    default:
      throw new Error('No demo cleanup available');
  }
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

export function handleSelectFolder(): string {
  return '/demo/bin';
}
