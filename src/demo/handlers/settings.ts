import type {
  CustomScanDirEntry,
  DeepLinkAction,
  ImportUserDataCounts,
  ProxyTestResult,
} from '../../types';
import { demoTrendsTextForUrl } from '../fixtures';
import { demoStore, persistDemo } from '../demoState';
import { parseCollectionDeepLink } from '../../utils/collectionShare';
import { argStr, warnUnknownArgs, type InvokeArgs } from './common';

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
  const value = a['value'];
  if (key && typeof value !== 'undefined') {
    demoStore().settings[key] = String(value);
    persistDemo('settings');
  }
  return true;
}

function normalizeAndValidateDemoScanDirs(dirs: unknown): string[] {
  if (!Array.isArray(dirs)) throw new Error('custom_scan_dirs must be an array');
  if (dirs.length > 20) throw new Error('自定义扫描路径最多支持 20 个目录');
  const out: string[] = [];
  const seen = new Set<string>();
  for (const raw of dirs) {
    if (typeof raw !== 'string') throw new Error('invalid scan path');
    const trimmed = raw.trim();
    if (!trimmed) throw new Error('自定义扫描路径不能为空');
    if (trimmed.startsWith('\\\\') || trimmed.startsWith('//')) {
      throw new Error(`不支持网络共享路径 (UNC): ${trimmed}`);
    }
    const stripped = trimmed.replace(/[\\/]+$/, '');
    if (
      trimmed === '/' ||
      /^[a-zA-Z]:[\\/]*$/.test(trimmed) ||
      /^[a-zA-Z]:\\windows(\\|$)/i.test(stripped.replace(/\//g, '\\')) ||
      /^\/(bin|sbin|usr|etc|var|system|library)$/i.test(stripped.replace(/\\/g, '/'))
    ) {
      throw new Error(`不允许添加磁盘根目录或系统关键目录: ${trimmed}`);
    }
    const key = stripped.replace(/\//g, '\\').toLowerCase();
    if (!seen.has(key)) {
      seen.add(key);
      out.push(stripped || trimmed);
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
  warnUnknownArgs(['dirs'], a, 'handleSaveCustomScanDirs');
  const normalized = normalizeAndValidateDemoScanDirs(a['dirs']);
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

export function handleFetchTrendsText(a: InvokeArgs): string {
  return demoTrendsTextForUrl(argStr(a, 'url'));
}

export function handleOpenUrl(a: InvokeArgs): null {
  const url = argStr(a, 'url').trim();
  try {
    const native = (window as unknown as { __ZSTORE_DEMO_NATIVE_OPEN__?: typeof window.open })
      .__ZSTORE_DEMO_NATIVE_OPEN__;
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
  };
}

const DEMO_EXPORT_DIR = 'C:\\Users\\Demo\\AppData\\Local\\com.zstore.app\\logs';

export function handleExportBackupFile(a: InvokeArgs): string | null {
  const fileName = argStr(a, 'fileName') || 'export.json';
  return `${DEMO_EXPORT_DIR}\\${fileName}`;
}

export function handleZlogGetDir(): string {
  return DEMO_EXPORT_DIR;
}

export function handleZlogExportBundle(): string | null {
  return `${DEMO_EXPORT_DIR}\\zstore-logs-demo.zip`;
}
