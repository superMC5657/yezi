import { listen } from '@tauri-apps/api/event';
import type {
  CustomScanDirEntry,
  DeepLinkAction,
  ImportUserDataCounts,
  ProxyTestResult,
  RuntimeConfigPayload,
} from '../../types';
import { CMD } from '../api';
import { tauriInvoke } from './client';

export async function switchMirror(mirrorId: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.switchMirror, { mirrorId });
}

export async function testProxy(proxyUrl?: string): Promise<ProxyTestResult> {
  return tauriInvoke<ProxyTestResult>(CMD.testProxy, { proxyUrl: proxyUrl || null });
}

export async function getRuntimeConfig(): Promise<RuntimeConfigPayload> {
  return tauriInvoke<RuntimeConfigPayload>(CMD.getRuntimeConfig);
}

export async function getSettings(): Promise<Record<string, string>> {
  return tauriInvoke<Record<string, string>>(CMD.getSettings);
}

export async function saveSetting(key: string, value: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.saveSetting, { key, value });
}

export async function listCustomScanDirs(): Promise<CustomScanDirEntry[]> {
  return tauriInvoke<CustomScanDirEntry[]>(CMD.listCustomScanDirs);
}

export async function saveCustomScanDirs(dirs: string[]): Promise<CustomScanDirEntry[]> {
  return tauriInvoke<CustomScanDirEntry[]>(CMD.saveCustomScanDirs, { dirs });
}

export async function handleDeepLink(url: string): Promise<DeepLinkAction> {
  return tauriInvoke<DeepLinkAction>(CMD.handleDeepLink, { url });
}

export async function getCliDeepLink(): Promise<string | null> {
  return tauriInvoke<string | null>(CMD.getCliDeepLink);
}

export async function importUserData(json: string): Promise<ImportUserDataCounts> {
  return tauriInvoke<ImportUserDataCounts>(CMD.importUserData, { json });
}

export async function exportBackupFile(fileName: string, content: string): Promise<string | null> {
  return tauriInvoke<string | null>(CMD.exportBackupFile, { fileName, content });
}

export interface BackupExport {
  path: string;
  favorites: number;
  watched: number;
}

export function exportBackupTo(fileName: string) {
  return tauriInvoke<BackupExport | null>(CMD.exportBackupTo, { fileName });
}

export interface HostQuota {
  resource?: 'core' | 'search' | 'graphql';
  host: string;
  rate_limit_remaining: number | null;
  rate_limit_limit: number | null;
  rate_limit_reset: number | null;
}

export function listHostQuotas() {
  return tauriInvoke<HostQuota[]>(CMD.listHostQuotas);
}

export function onQuotaUpdated(handler: (quota: HostQuota) => void) {
  return listen<HostQuota>('yezi://quota-updated', ({ payload }) => handler(payload));
}

export function uiPrefsGet(key: string) {
  return tauriInvoke<string | null>(CMD.uiPrefsGet, { key });
}

export function uiPrefsSet(key: string, value: string, onlyIfMissing = false) {
  return tauriInvoke<string>(CMD.uiPrefsSet, { key, value, onlyIfMissing });
}

export async function getLogDir(): Promise<string> {
  return tauriInvoke<string>(CMD.zlogGetDir);
}

export async function exportLogBundle(): Promise<string | null> {
  return tauriInvoke<string | null>(CMD.zlogExportBundle);
}

export async function openUrl(url: string): Promise<void> {
  // 拒绝空串与非 http(s) 协议，避免误打开或谎报成功。
  const trimmed = (url ?? '').trim();
  if (!trimmed) throw new Error('empty url');
  if (!/^https?:\/\//i.test(trimmed)) throw new Error(`unsupported url scheme: ${trimmed}`);
  await tauriInvoke(CMD.openUrl, { url: trimmed });
}

/** Local snapshot with independent optional slices; omitted does not mean empty. */
export interface StartupSnapshot {
  generation: number;
  settings?: Record<string, string>;
  favorites?: string[];
  watched?: { app_id: string }[];
  watch_notifications?: import('../../types').WatchUpdatedPayload[];
  update_rules?: import('../../types').UpdateRule[];
  custom_apps?: import('../custom').DraftEntryWire[];
  cached_updates?: import('../../types').UpdateItem[];
  oauth_user?: import('../../types').OAuthUser | null;
  oauth_refresh_needed?: boolean;
  downloads: (import('../../types').DownloadProgressPayload & { updated_at: number })[];
  host_quotas?: HostQuota[];
  startup_catalog_sync_token?: number;
}

export function getStartupSnapshot() {
  return tauriInvoke<StartupSnapshot>(CMD.getStartupSnapshot);
}

export function getStartupCatalogSyncToken() {
  return tauriInvoke<number | null>(CMD.getStartupCatalogSyncToken);
}

export function acknowledgeStartupCatalogSync(token: number) {
  return tauriInvoke<boolean>(CMD.acknowledgeStartupCatalogSync, { token });
}
