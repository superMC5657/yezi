import type {
  CustomScanDirEntry,
  DeepLinkAction,
  ImportUserDataCounts,
  ProxyTestResult,
  RuntimeConfigPayload,
} from '../../types';
import { CMD } from '../api';
import { isTauri, tauriInvoke } from './client';

export async function switchMirror(mirrorId: string): Promise<boolean> {
  return tauriInvoke<boolean>(CMD.switchMirror, { mirrorId });
}

export async function testProxy(proxyUrl?: string): Promise<ProxyTestResult> {
  return tauriInvoke<ProxyTestResult>(CMD.testProxy, { proxyUrl: proxyUrl || null });
}

export async function fetchTrendsText(url: string): Promise<string> {
  if (!isTauri) {
    const res = await fetch(url);
    if (!res.ok) {
      const err = new Error(`trends text returned status ${res.status}`) as Error & {
        status: number;
      };
      err.status = res.status;
      throw err;
    }
    return res.text();
  }
  return tauriInvoke<string>(CMD.fetchTrendsText, { url });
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
