import type { ReleaseTarget } from '../../types';
import type { CheckReport } from './checkReport';
import { listen } from '@tauri-apps/api/event';
import type {
  CancellationStage,
  DownloadAssetResult,
  DownloadProgressPayload,
  InstallMode,
  InstallDirPreview,
  InstallPlacement,
  PackageCommandReport,
  InstalledApp,
  UpdateCheckProgressPayload,
  UpdateItem,
  UpdateRule,
} from '../../types';
import { CMD } from '../api';
import { normalizeId } from '../normalizeId';
import { isTauri, tauriInvoke } from './client';

export async function cachedCardActions(ids: string[]): Promise<Record<string, string>> {
  return isTauri ? tauriInvoke(CMD.cachedCardActions, {ids}) : {};
}

export async function getInstalledApps(): Promise<InstalledApp[]> {
  return tauriInvoke<InstalledApp[]>(CMD.getInstalledApps);
}

// Scope IPC events to their originating invocation, not just the application.
// This also covers the standalone detail view and legacy update entry points.
let nextAttempt = Date.now();
const activeAttempts = new Map<string, number>();

async function withAttempt<T>(appId: string, run: (attemptId: number) => Promise<T>): Promise<T> {
  const key = normalizeId(appId);
  if (activeAttempts.has(key)) throw new Error('A transfer is already in progress for this app.');
  const attemptId = ++nextAttempt;
  activeAttempts.set(key, attemptId);
  try {
    return await run(attemptId);
  } finally {
    if (activeAttempts.get(key) === attemptId) activeAttempts.delete(key);
  }
}

function notifyHistoryChanged() {
  window.dispatchEvent(new Event('yezi:installation-history-changed'));
}

/** 将具名安装意图映射到现有调用签名，未设置的尾部选项不传递。 */
export function installArgs(appId: string, request: {
  mode: InstallMode;
  assetName?: string;
  customInstallDir?: string;
  allowUnverified?: boolean;
  approval?: string;
  placement?: InstallPlacement;
  bindingToken?: string;
  expectedVersion?: string;
  expectedInstallDir?: string;
  releaseTarget?: ReleaseTarget;
}): Parameters<typeof installApp> {
  const args: Parameters<typeof installApp> = [
    appId, request.assetName, request.customInstallDir, request.allowUnverified, request.mode,
    request.approval, request.placement, request.bindingToken, request.expectedVersion,
    request.expectedInstallDir, request.releaseTarget,
  ];
  while (args.length > 5 && args.at(-1) === undefined) args.pop();
  return args;
}

export async function installApp(
  appId: string,
  assetName?: string,
  customInstallDir?: string,
  // 无校验清单资产默认被后端拒绝，仅在用户确认后传 true 放行。
  allowUnverified?: boolean,
  mode?: InstallMode,
  approval?: string,
  placement?: InstallPlacement,
  bindingToken?: string,
  expectedVersion?: string,
  expectedInstallDir?: string,
  releaseTarget?: ReleaseTarget,
): Promise<InstalledApp> {
  return withAttempt(appId, async (attemptId) => {
    try {
      return await tauriInvoke<InstalledApp>(CMD.installApp, {
      attemptId,
      appId,
      assetName: assetName || null,
      customInstallDir: customInstallDir || null,
      ...(placement !== undefined ? { placement } : {}),
      ...(bindingToken ? { bindingToken } : {}),
      ...(releaseTarget ? { releaseTarget } : {}),
      ...(expectedVersion !== undefined ? { expectedVersion } : {}),
      ...(expectedInstallDir !== undefined ? { expectedInstallDir } : {}),
      allowUnverified: allowUnverified ?? null,
      mode: mode ?? null,
      approval: approval ?? null,
      });
    } catch (error) {
      const publicError = normalizeInstallError(error);
      if (publicError instanceof Error && installPendingKind(publicError)) {
        Object.assign(publicError, { attemptId });
      }
      throw publicError;
    } finally {
      // Failed and cancelled installers can also leave a history entry.
      notifyHistoryChanged();
    }
  });
}

/** 后端拒绝无校验清单资产安装的机器可读错误前缀。 */
export const UNVERIFIED_ASSET_MARKER = 'unverified-asset-required:';

interface InstallApproval {
  readonly token: string;
  readonly assetFileName: string;
}

class UnverifiedInstallError extends Error {
  readonly #approval?: InstallApproval;

  constructor(approval?: InstallApproval) {
    super('This release asset has no official SHA-256 checksum.');
    this.#approval = approval;
  }

  getApproval(): InstallApproval | undefined {
    return this.#approval;
  }
}

export function installPendingKind(error: unknown): 'restart_required' | 'install_needs_verification' | undefined {
  if (error && typeof error === 'object' && 'kind' in error
    && (error.kind === 'restart_required' || error.kind === 'install_needs_verification')) return error.kind;
  return undefined;
}

export function releaseChanged(error: unknown): boolean {
  return !!error && typeof error === 'object' && 'kind' in error && error.kind === 'release_changed';
}

export function isAlreadyCurrent(error: unknown): boolean {
  return !!error && typeof error === 'object' && 'kind' in error && error.kind === 'already_current';
}

/** IPC 文案与机器字段分离；缺失或含不安全文件名的旧回包仍拒绝放行。 */
function normalizeInstallError(error: unknown): unknown {
  if (error instanceof UnverifiedInstallError) return error;
  if (error && typeof error === 'object' && 'kind' in error &&
      (installPendingKind(error) || isAlreadyCurrent(error) || releaseChanged(error)) &&
      'message' in error && typeof error.message === 'string') {
    return Object.assign(new Error(error.message), {kind: error.kind});
  }
  if (error && typeof error === 'object' && 'kind' in error && error.kind === 'package_command'
    && 'message' in error && typeof error.message === 'string') {
    return error instanceof Error ? error : Object.assign(new Error(error.message), error);
  }
  const message = error instanceof Error ? error.message : String(error);
  if (!message.startsWith(UNVERIFIED_ASSET_MARKER)) return error;

  const fields = /\ninstall-asset:([^\n]+)\ninstall-approval:([a-f0-9]{64})$/.exec(message);
  if (fields) {
    try {
      const assetFileName: unknown = JSON.parse(fields[1]);
      if (
        typeof assetFileName === 'string' && assetFileName.trim() &&
        assetFileName !== '.' && assetFileName !== '..' &&
        !/[\\/\p{Cc}\p{Bidi_Control}\u2028\u2029]/u.test(assetFileName)
      ) {
        return new UnverifiedInstallError({ assetFileName, token: fields[2] });
      }
    } catch {
      // 不完整的字段不能授权；仍返回不含 IPC 数据的错误。
    }
  }
  return new UnverifiedInstallError();
}

export function readInstallApproval(error: unknown): InstallApproval | undefined {
  const normalized = normalizeInstallError(error);
  return normalized instanceof UnverifiedInstallError ? normalized.getApproval() : undefined;
}

/** 用户可见错误禁止包含确认令牌、机器前缀或未经检查的文件名。 */
function publicInstallerText(text: string): string {
  // These are private bridge fields, not natural-language vendor prefixes.
  return text.split(/\r?\n/).map(line => line.split(/install-(?:approval|asset):/, 1)[0].trimEnd())
    .filter(Boolean).join('\n');
}

export function packageCommandReport(error: unknown): PackageCommandReport | undefined {
  if (!error || typeof error !== 'object') return undefined;
  const r = error as Partial<PackageCommandReport>;
  if (r.kind === 'package_command' && r.stage === 'system_handoff' && typeof r.tool === 'string'
    && (r.operation === 'install' || r.operation === 'update' || r.operation === 'download')
    && (r.reason_code === 'process_exit' || r.reason_code === 'authorization_or_start' ||
       (r.reason_code === 'dependency_details' && typeof r.repair_details === 'string' && /^deb-repair-details:[a-f0-9]{64}$/.test(r.repair_details)))
    && (r.exit_code === null || Number.isSafeInteger(r.exit_code))
    && typeof r.diagnostic === 'string' && typeof r.message === 'string') {
      const report = r as PackageCommandReport;
      return {...report, message: publicInstallerText(report.message), diagnostic: publicInstallerText(report.diagnostic)};
    }
  return undefined;
}

export function integrityFailureMessage(error: unknown): string | undefined {
  if (error && typeof error === 'object' && 'kind' in error && error.kind === 'integrity_mismatch' &&
      'message' in error && typeof error.message === 'string') return publicInstallerText(error.message);
  return undefined;
}

export function installErrorMessage(error: unknown, unverifiedMessage: string): string {
  const integrity = integrityFailureMessage(error);
  if (integrity !== undefined) return integrity;
  const normalized = normalizeInstallError(error);
  return normalized instanceof UnverifiedInstallError ? unverifiedMessage : publicInstallerText(normalized instanceof Error ? normalized.message : String(normalized));
}

/** 后端主动取消下载的机器可读错误前缀。 */
export const DOWNLOAD_CANCELLED_MARKER = 'download-cancelled:';

export type { CancellationStage } from '../../types';

export function cancellationStage(error: unknown): CancellationStage | undefined {
  if (error && typeof error === 'object' && 'kind' in error && error.kind === 'cancelled' && 'stage' in error) {
    const stage = error.stage;
    if (stage === 'download' || stage === 'authorization' || stage === 'installer') return stage;
  }
  // The download-only command and Demo use the legacy machine prefix.
  const message = error instanceof Error ? error.message : String(error);
  return message.startsWith(DOWNLOAD_CANCELLED_MARKER) ? 'download' : undefined;
}

export function isCancelledDownloadError(err: unknown): boolean {
  return cancellationStage(err) !== undefined;
}

export async function downloadAsset(
  appId: string,
  assetName?: string,
  releaseTarget?: ReleaseTarget,
): Promise<DownloadAssetResult> {
  return withAttempt(appId, (attemptId) => tauriInvoke<DownloadAssetResult>(CMD.downloadAsset, {
    appId,
    ...(releaseTarget ? { releaseTarget } : {}),
    attemptId,
    assetName: assetName || null,
  }));
}

export async function reconciledInstallAttempts(): Promise<Map<string, number>> {
  type Frame = DownloadProgressPayload & { install_reconciled?: boolean };
  const frames = await tauriInvoke<Frame[]>(CMD.downloadProgressSnapshot);
  return new Map((Array.isArray(frames) ? frames : []).flatMap(f =>
    f.install_reconciled === true && (f.state === 'verified' || f.state === 'completed_unverified')
      && typeof f.attempt_id === 'number' ? [[normalizeId(f.task_id), f.attempt_id] as const] : []));
}

export async function cancelDownload(appId: string): Promise<boolean> {
  const attemptId = activeAttempts.get(normalizeId(appId));
  if (attemptId === undefined) return false;
  return tauriInvoke<boolean>(CMD.cancelDownload, { appId, attemptId });
}

export async function showFileInFolder(path: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.showFileInFolder, { path });
}

export async function openFolder(path: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.openFolder, { path });
}

export interface UninstallCandidate {
  id: number;
  kind: 'file' | 'directory' | 'registry';
  evidence: 'verified' | 'possible' | 'conflict' | 'blocked';
  target: string;
  reason: string;
  size_bytes: number | null;
  can_clean: boolean;
  can_open: boolean;
}

export type UninstallOutcome =
  | { kind: 'cancelled' }
  | { kind: 'needs_review'; message: string }
  | { kind: 'confirm'; app_id: string; name: string; version: string; source: string; target: string;
      package: string | null; uninstaller?: string | null; token: string; purge: boolean; external_single_file?: boolean }
  | { kind: 'done'; token: string; items: string[]; candidates: UninstallCandidate[];
      read_only?: string[]; warning: string | null };

export interface UninstallHistory {
  id: string;
  app_id: string;
  installation_id: string | null;
  can_restore: boolean;
  can_delete: boolean;
  can_rescan: boolean;
  name: string;
  version: string | null;
  /** The replaced version; only on an update that changed it. */
  previous_version?: string;
  action?: 'install' | 'update' | 'uninstall' | 'cleanup';
  target: string;
  created: number;
  status: 'scan' | 'exported' | 'removed' | 'restored' | 'corrupt' | 'quarantined'
    | 'install_needs_verification' | 'restart_required' | 'quarantine_pending' | 'deleting' | 'deleted' | 'restoring' | 'completed' | 'failed' | 'cancelled' | 'pending' | 'needs_review';
  backup: string | null;
  size_bytes: number | null;
}
export async function uninstallHistory(offset: number, count: number): Promise<UninstallHistory[]> {
  return tauriInvoke<UninstallHistory[]>(CMD.uninstallHistory, { offset, count });
}

export type LifecycleAction = 'restore' | 'delete_backup' | 'bind_file' | 'allow_removal'
  | 'revoke_removal' | 'path_add' | 'path_remove';
export type ToolAction = Exclude<LifecycleAction, 'restore' | 'delete_backup'>;
export interface ToolOptions {
  terminal: boolean;
  actions: ToolAction[];
}
export async function toolOptions(appId: string): Promise<ToolOptions> {
  return tauriInvoke<ToolOptions>(CMD.toolOptions, { appId });
}

export interface ActionPreview {
  token: string;
  target: string;
  detail: string;
}

export async function previewFileConsent(
  appId: string, action: 'bind_file' | 'allow_removal',
): Promise<ActionPreview | null> {
  return tauriInvoke<ActionPreview | null>(CMD.previewFileConsent, { appId, action });
}

export async function previewAction(id: string, action: LifecycleAction): Promise<ActionPreview> {
  return tauriInvoke<ActionPreview>(CMD.previewAction, { id, action });
}
export async function applyAction(token: string): Promise<void> {
  return tauriInvoke<void>(CMD.applyAction, { token });
}
export async function launchTerminal(appId: string, workDir?: string): Promise<void> {
  return tauriInvoke<void>(CMD.launchTerminal, { appId, workDir });
}
/** 新装会落到哪个目录；`dir` 缺省时用设置里的目录。 */
export async function previewInstallDir(
  appId: string, placement: InstallPlacement, dir: string | undefined,
  { name, kind, os }: Pick<import('../../types').ReleaseAsset, 'name' | 'kind' | 'os'>,
): Promise<InstallDirPreview | null> {
  return tauriInvoke<InstallDirPreview | null>(CMD.previewInstallDir, {
    appId, placement, dir: dir ?? null, asset: { name, kind, os },
  });
}
export async function revokeReview(token: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.revokeReview, { token });
}

export async function rescanLeftovers(id: string): Promise<Extract<UninstallOutcome, { kind: 'done' }>> {
  return tauriInvoke<Extract<UninstallOutcome, { kind: 'done' }>>(CMD.rescanLeftovers, { id });
}

export interface CleanupReport {
  cleaned: string[];
  failed: string[];
  backups: string[];
}

export async function previewUninstall(appId: string, purge = false): Promise<Extract<UninstallOutcome, { kind: 'confirm' }>> {
  const plan = await tauriInvoke<UninstallOutcome>(CMD.uninstallApp, { appId, purge });
  if (plan.kind !== 'confirm' || !plan.token || plan.purge !== purge || normalizeId(plan.app_id) !== normalizeId(appId)) {
    if ((plan.kind === 'confirm' || plan.kind === 'done') && plan.token) await revokeReview(plan.token);
    throw new Error('Invalid uninstall preview');
  }
  return plan;
}

export async function uninstallApp(appId: string, token: string, purge: boolean): Promise<UninstallOutcome> {
  return tauriInvoke<UninstallOutcome>(CMD.uninstallApp, { appId, token, purge }).finally(notifyHistoryChanged);
}

export async function openLeftoverDirectory(token: string, id: number): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.openLeftoverDirectory, { token, id });
}

export async function cleanLeftovers(token: string, selected: number[]): Promise<CleanupReport> {
  return tauriInvoke<CleanupReport>(CMD.cleanLeftovers, { token, selected }).finally(notifyHistoryChanged);
}

export async function unmanageApp(appId: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.unmanageApp, { appId });
}

export interface KeptBackupCleanup {
  removed: number;
  failed: number;
}
/** Reports whether any retained recovery copies remain on disk or in the history. */
export async function hasKeptBackups(): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.hasKeptBackups);
}

/** Deletes recovery copies earlier versions kept after uninstalls and upgrades. */
export async function clearKeptBackups(): Promise<KeptBackupCleanup> {
  return tauriInvoke<KeptBackupCleanup>(CMD.clearKeptBackups);
}

/** Windows removes app packages (MSIX) itself: opens Settings > Apps. */
export async function openInstalledAppsSettings(): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.openInstalledAppsSettings);
}

export async function launchApp(appId: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.launchApp, { appId });
}

/** 手动探测单个应用版本（运行其主程序的 `--version`），返回探测到的版本号并已写回安装记录。 */
export async function probeAppVersion(appId: string): Promise<string> {
  return tauriInvoke<string>(CMD.probeAppVersion, { appId });
}

/** 手动设置或清空无静态版本源应用的本地版本号，返回写回后的版本号。 */
export async function setAppVersion(appId: string, version: string): Promise<string> {
  return tauriInvoke<string>(CMD.setAppVersion, { appId, version });
}

export async function checkForUpdates(forceRefresh = false, fromInventory = false): Promise<CheckReport<UpdateItem>> {
  return tauriInvoke<CheckReport<UpdateItem>>(CMD.checkForUpdates, { forceRefresh, fromInventory });
}

// 可用更新快照读（DB-only，零网络）：启动、登录与进入「我的应用」时直读上次手动检查的结果。
// 空快照即空列表（等手动 Refresh），调用方以 Array.isArray 防御后端缺席。
export async function getCachedUpdates(): Promise<UpdateItem[]> {
  return tauriInvoke<UpdateItem[]>(CMD.getCachedUpdates);
}

export async function onUpdateItemFound(callback: (item: UpdateItem) => void): Promise<() => void> {
  if (!isTauri) return () => {};
  return listen<UpdateItem & { resync_generation?: number }>('yezi://update-item-found', (e) => {
    if (e.payload.resync_generation === undefined) callback(e.payload);
  });
}

export async function onUpdateCheckProgress(
  callback: (payload: UpdateCheckProgressPayload) => void,
): Promise<() => void> {
  if (!isTauri) return () => {};
  return listen<UpdateCheckProgressPayload>('yezi://update-check-progress', (e) => {
    callback(e.payload);
  });
}

export async function onUpdateCheckFinished(
  callback: (payload: { total_checked: number; total_found: number }) => void,
): Promise<() => void> {
  if (!isTauri) return () => {};
  return listen<{ total_checked: number; total_found: number }>('yezi://update-check-finished', (e) => {
    callback(e.payload);
  });
}

export async function onDownloadProgress(
  callback: (payload: DownloadProgressPayload) => void,
  startup?: Promise<DownloadProgressPayload[]>,
): Promise<() => void> {
  if (!isTauri) return () => {};
  let disposed = false;
  const startupAttempts = new Map(activeAttempts);
  const observedLive = new Set<string>();
  // Capture a rejected startup promise before waiting for event registration.
  const initial = startup?.catch(() => undefined);
  let observingStartup = initial !== undefined;
  let racing: Set<string> | undefined;
  const activeKey = (frame: DownloadProgressPayload) => {
    const key = normalizeId(frame.task_id);
    const attempt = activeAttempts.get(key);
    return attempt !== undefined && attempt === frame.attempt_id ? key : undefined;
  };
  const unlisten = await listen<DownloadProgressPayload>('yezi://download-progress', (e) => {
    const key = activeKey(e.payload);
    if (disposed || !key) return;
    racing?.add(key);
    if (observingStartup) observedLive.add(key);
    callback(e.payload);
  });
  const resync = async () => {
    if (disposed || racing || activeAttempts.size === 0) return;
    const receivedDuringRead = new Set<string>();
    racing = receivedDuringRead;
    try {
      const snapshot = await tauriInvoke<DownloadProgressPayload[]>(CMD.downloadProgressSnapshot);
      if (!disposed && Array.isArray(snapshot)) {
        for (const frame of snapshot) {
          const key = activeKey(frame);
          if (key && !receivedDuringRead.has(key)) callback(frame);
        }
      }
    } catch {
      // A snapshot is advisory; the command receipt still settles the task.
    } finally {
      racing = undefined;
    }
  };
  const onVisibility = () => { if (document.visibilityState === 'visible') void resync(); };
  if (typeof document !== 'undefined') document.addEventListener('visibilitychange', onVisibility);
  if (initial) {
    void initial.then(snapshot => {
      if (disposed || !Array.isArray(snapshot)) return;
      for (const frame of snapshot) {
        const key = activeKey(frame);
        if (key && startupAttempts.get(key) === frame.attempt_id && !observedLive.has(key)) callback(frame);
      }
    }).finally(() => { observingStartup = false; observedLive.clear(); });
  } else {
    void resync();
  }
  return () => {
    disposed = true;
    if (typeof document !== 'undefined') document.removeEventListener('visibilitychange', onVisibility);
    unlisten();
  };
}

export async function getUpdateRules(): Promise<UpdateRule[]> {
  return tauriInvoke<UpdateRule[]>(CMD.getUpdateRules);
}

export async function setAppSkipVersion(appId: string, version: string | null): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.setAppSkipVersion, { appId, version });
}

export async function setAppFrozen(appId: string, isFrozen: boolean): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.setAppFrozen, { appId, isFrozen });
}

export async function setAppHidden(appId: string, isHidden: boolean): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.setAppHidden, { appId, isHidden });
}

export async function selectFolder(defaultPath?: string, title?: string): Promise<string | null> {
  return tauriInvoke<string | null>(CMD.selectFolder, { defaultPath, title });
}
