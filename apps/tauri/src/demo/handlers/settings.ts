import type {
  CustomScanDirEntry,
  DeepLinkAction,
  ImportUserDataCounts,
  ProxyTestResult,
  RuntimeConfigPayload,
  TrendBoardId,
  TrendBoardResponse,
} from '../../types';
import { demoSources } from './catalogSources';
import { PROJECT_CONFIG } from '../../config/projectConfig';
import { demoTrendBoard } from '../fixtures';
import { demoStore, persistDemo } from '../demoState';
import { parseCollectionDeepLink } from '../../utils/collectionShare';
import { argStr, warnUnknownArgs, type InvokeArgs } from './common';
import { handleGetInstalledApps } from './installer';

export function handleGetRuntimeConfig(): RuntimeConfigPayload {
  return {
    online_search_page_size: PROJECT_CONFIG.limits.onlineSearchPageSize,
    recent_view_display_limit: PROJECT_CONFIG.limits.recentViewDisplayLimit,
    web_base_url: PROJECT_CONFIG.site.webBaseUrl,
    app_repo: PROJECT_CONFIG.site.appRepo,
    launchpad_discussions_repo: PROJECT_CONFIG.launchpad.discussionsRepo,
    launchpad_submit_issue_url: PROJECT_CONFIG.launchpad.submitIssueUrl,
  };
}

export function handleGetSettings(displayDefaults: {
  ui_scale: string;
  font_size: string;
  theme?: string;
  language?: string;
}): Record<string, string> {
  const result: Record<string, string> = {
    ...demoStore().settings,
    ui_scale: displayDefaults.ui_scale,
    font_size: displayDefaults.font_size,
  };
  const legacy = result.catalog_source_url?.trim();
  delete result.catalog_source_url;
  try {
    const raw = result.catalog_source_urls ?? JSON.stringify(legacy ? [legacy] : []);
    result.catalog_source_urls = demoSources(raw, true);
  } catch {
    result.catalog_source_urls = '[]';
  }
  if (displayDefaults.theme) {
    result.theme = displayDefaults.theme;
  }
  if (displayDefaults.language) {
    result.language = displayDefaults.language;
  }
  return result;
}

export function handleSaveSetting(a: InvokeArgs): boolean {
  const key = argStr(a, 'key');
  if (key === 'catalog_source_url') throw new Error('Unknown setting');
  const value = a['value'];
  if (key && typeof value !== 'undefined') {
    demoStore().settings[key] = key === 'catalog_source_urls' ? demoSources(String(value)) : String(value);
    if (key === 'catalog_source_urls') delete demoStore().settings.catalog_source_url;
    persistDemo('settings');
  }
  return true;
}

/* eslint-disable no-control-regex */
const CONTROL_CHARS = /[\u0000-\u001f\u007f]/;
/* eslint-enable no-control-regex */

/** 与后端 `scanner::scan_dirs::validate_and_normalize` 同口径的演示站校验（错误文案一致）。 */
function isProtectedSystemScanDir(path: string): boolean {
  const lower = path.trim().toLowerCase();
  if (/^%(windir|systemroot)%([\\/]|$)/.test(lower)) return true;
  const win = lower.replace(/^(\\\\\?\\|\/\/\?\/)/, '').replace(/\//g, '\\').replace(/\\+$/, '');
  if (/^[a-z]:\\(windows|programdata\\microsoft)(\\|$)/.test(win)) return true;
  const unix = lower.replace(/\\/g, '/').replace(/\/+$/, '') || '/';
  return (
    ['/', '/bin', '/sbin', '/usr', '/etc', '/var', '/system', '/library'].includes(unix) ||
    ['/bin/', '/sbin/', '/etc/', '/system/'].some((p) => unix.startsWith(p))
  );
}

function normalizeAndValidateDemoScanDirs(dirs: unknown): string[] {
  if (!Array.isArray(dirs)) throw new Error('custom_scan_dirs 必须是 JSON 字符串数组');
  if (dirs.length > 20) throw new Error('自定义扫描路径最多支持 20 个目录');
  const out: string[] = [];
  const seen = new Set<string>();
  for (const raw of dirs) {
    if (typeof raw !== 'string') throw new Error('custom_scan_dirs 必须是 JSON 字符串数组');
    if (CONTROL_CHARS.test(raw)) throw new Error('自定义扫描路径不得包含控制字符');
    const trimmed = raw.trim();
    if (!trimmed) throw new Error('自定义扫描路径不能为空');
    if (trimmed.startsWith('\\\\') || trimmed.startsWith('//')) {
      throw new Error(`不支持网络共享路径 (UNC): ${trimmed}`);
    }
    if (trimmed === '/' || trimmed === '\\' || /^[a-zA-Z]:[\\/]*$/.test(trimmed)) {
      throw new Error(`不允许添加磁盘或文件系统根目录: ${trimmed}`);
    }
    if (isProtectedSystemScanDir(trimmed)) {
      throw new Error(`不允许添加系统关键目录: ${trimmed}`);
    }
    const stripped = trimmed === '~' ? trimmed : trimmed.replace(/[\\/]+$/, '') || trimmed;
    const windowsLike = /^[a-zA-Z]:/.test(stripped) || stripped.includes('\\');
    const key = windowsLike ? stripped.replace(/\//g, '\\').toLowerCase() : stripped;
    if (!seen.has(key)) {
      seen.add(key);
      out.push(stripped);
    }
  }
  return out;
}

export function handleListCustomScanDirs(): CustomScanDirEntry[] {
  const raw = demoStore().settings['custom_scan_dirs'];
  let dirs: string[] = [];
  if (raw) {
    try {
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed)) {
        dirs = parsed.filter((x): x is string => typeof x === 'string');
      }
    } catch {
      dirs = [];
    }
  }
  return dirs.map((path) => ({ path, exists: !path.toLowerCase().includes('missing') }));
}

export function handleSaveCustomScanDirs(a: InvokeArgs): CustomScanDirEntry[] {
  warnUnknownArgs(['dirs', 'previousDirs'], a, 'handleSaveCustomScanDirs');
  const dirs = normalizeAndValidateDemoScanDirs(a['dirs']);
  const previous = normalizeAndValidateDemoScanDirs(a['previousDirs']);
  const current = handleListCustomScanDirs().map(({ path }) => path);
  const normalized = normalizeAndValidateDemoScanDirs([
    ...current.filter(path => !previous.includes(path) || dirs.includes(path)),
    ...dirs.filter(path => !previous.includes(path)),
  ]);
  demoStore().settings['custom_scan_dirs'] = JSON.stringify(normalized);
  persistDemo('settings');
  return normalized.map((path) => ({ path, exists: !path.toLowerCase().includes('missing') }));
}

export function handleSwitchMirror(a?: InvokeArgs): boolean {
  const mirrorId = a ? argStr(a, 'mirrorId').trim() : '';
  if (mirrorId) {
    demoStore().settings['active_mirror'] = mirrorId;
    persistDemo('settings');
  }
  return true;
}

export function handleTestProxy(): ProxyTestResult {
  return { success: true, latency_ms: 80, message: 'demo' };
}

const DEMO_BOARDS: readonly TrendBoardId[] = ['daily', 'weekly', 'monthly', 'new', 'rising', 'healthy'];

export function handleGetTrendBoard(a: InvokeArgs): TrendBoardResponse {
  const raw = argStr(a, 'board');
  const board: TrendBoardId = (DEMO_BOARDS as readonly string[]).includes(raw)
    ? (raw as TrendBoardId)
    : 'weekly';
  return demoTrendBoard(board);
}

export function handleOpenUrl(a: InvokeArgs): null {
  const url = argStr(a, 'url').trim();
  try {
    const native = (window as unknown as { __YEZI_DEMO_NATIVE_OPEN__?: typeof window.open })
      .__YEZI_DEMO_NATIVE_OPEN__;
    if (url && /^https?:\/\//i.test(url) && typeof native === 'function') {
      native.call(window, url, '_blank', 'noopener,noreferrer');
    }
  } catch {
    // 沙箱环境中执行空操作
  }
  return null;
}

export function handleGetCliDeepLink(): null {
  return null;
}

export function handleHandleDeepLink(a?: InvokeArgs): DeepLinkAction {
  const url = a ? argStr(a, 'url') : '';
  const collection = parseCollectionDeepLink(url);
  if (collection) {
    return { action: 'collection', payload: collection };
  }
  throw new Error('demo: deep links are disabled in the live demo');
}

export function handleImportUserData(): ImportUserDataCounts {
  return {
    favorites_added: 0,
    watched_added: 0,
    settings_applied: 0,
    custom_apps_restored: 0,
    custom_apps_skipped: 0,
    custom_apps_failed: 0,
    custom_apps_invalid: false,
  };
}

const DEMO_EXPORT_DIR = 'C:\\Users\\Demo\\AppData\\Roaming\\com.yezi.app\\logs';

export function handleZlogGetDir(): string {
  return DEMO_EXPORT_DIR;
}

export function handleZlogExportBundle(): string | null {
  return `${DEMO_EXPORT_DIR}\\yezi-logs-demo.zip`;
}

export function handleExportBackupTo(a: InvokeArgs) {
  warnUnknownArgs(['fileName'], a, 'handleExportBackupTo');
  const store = demoStore();
  return {
    path: `${DEMO_EXPORT_DIR}\\${argStr(a, 'fileName') || 'export.json'}`,
    installed: handleGetInstalledApps().length,
    favorites: store.favorites.size,
    watched: store.watched.size,
  };
}

function uiPrefKey(a: InvokeArgs): string {
  const key = argStr(a, 'key').trim();
  if (!/^ui\.[a-zA-Z0-9_-]+(?:\.[a-zA-Z0-9_-]+)+$/.test(key)) throw new Error('Invalid preference key');
  return key;
}

export function handleUiPrefsGet(a: InvokeArgs): string | null {
  warnUnknownArgs(['key'], a, 'handleUiPrefsGet');
  return demoStore().uiPrefs.get(uiPrefKey(a)) ?? null;
}

export function handleUiPrefsSet(a: InvokeArgs): string {
  warnUnknownArgs(['key', 'value', 'onlyIfMissing'], a, 'handleUiPrefsSet');
  const key = uiPrefKey(a);
  const value = argStr(a, 'value').trim();
  JSON.parse(value);
  const prefs = demoStore().uiPrefs;
  const existing = prefs.get(key);
  if (a['onlyIfMissing'] === true && existing !== undefined) return existing;
  prefs.set(key, value);
  persistDemo('uiPrefs');
  return value;
}
