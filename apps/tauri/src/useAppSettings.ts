import { useLatestCallback } from './app/hooks/mountCtx';
import { useMemo, useEffect, useRef, useState } from 'react';
import { AppSettings } from './types';
import { tauriApi, DEFAULT_SETTINGS } from './services/api';
import i18n, { changeUiLanguage, resolveLanguage } from './i18n';
import { appZoomFactor, fontScaleFor } from './utils/density';
import { syncWindowTheme, watchWindowClosing } from './services/desktop';
import { useCatalogSync } from './app/hooks/useCatalogSync';
import { notifyToast } from './useToasts';

/** 详情缓存 TTL 有效挡位（分钟，0 表示每次实时校验）。 */
const DETAIL_CACHE_TTL_VALID_MINUTES = [0, 10, 60, 360, 1440];

/** 按后端持久化规则归一化设置值，确保前端 state 与落库值一致。 */
function normalizeSettingLikeBackend<K extends keyof AppSettings>(
  key: K,
  value: AppSettings[K],
): AppSettings[K] {
  if (key === 'detail_cache_ttl_minutes') {
    const n = Number(value);
    return (
      DETAIL_CACHE_TTL_VALID_MINUTES.includes(n)
        ? n
        : DEFAULT_SETTINGS.detail_cache_ttl_minutes
    ) as AppSettings[K];
  }
  if (key === 'watch_notify_frequency') {
    return (
      value === 'startup' || value === 'daily' ? value : DEFAULT_SETTINGS.watch_notify_frequency
    ) as AppSettings[K];
  }
  return value;
}

/** 应用级外观与持久化设置 Hook。 */
export function useAppSettings() {
  const [theme, setTheme] = useState<'light' | 'dark'>(() => {
    if (typeof document !== 'undefined') {
      const current = document.documentElement.getAttribute('data-theme');
      if (current === 'light' || current === 'dark') return current;
    }
    return 'dark';
  });
  const [settings, setSettings] = useState<AppSettings>(() => ({
    ...DEFAULT_SETTINGS,
    language: i18n.language === 'en-US' ? 'en-US' : 'zh-CN',
  }));
  // 每个设置的写入序号：只有最后一次写入才回滚 / 回放副作用，避免在途旧写覆盖新值。
  const latestWriteSeq = useRef<Partial<Record<keyof AppSettings, number>>>({});
  const writeTails = useRef(new Map<keyof AppSettings, Promise<void>>());
  const committed = useRef({ ...settings });

  useEffect(() => watchWindowClosing(async () => {
    // 后端退出等待只能覆盖已经发出的 IPC；等待期间新增的写入也需要送达。
    while (writeTails.current.size > 0) {
      await Promise.allSettled(writeTails.current.values());
    }
  }), []);

  const sourcesValue = useRef(DEFAULT_SETTINGS.catalog_source_urls);
  const [sourcesLoaded, setSourcesLoaded] = useState(false);
  const catalogSync = useCatalogSync(sourcesLoaded, (value) => {
    sourcesValue.current = value;
    latestWriteSeq.current.catalog_source_urls = (latestWriteSeq.current.catalog_source_urls ?? 0) + 1;
    committed.current.catalog_source_urls = value;
    setSettings((prev) => ({ ...prev, catalog_source_urls: value }));
  });

  const applyFontSize = (sizeKey: string) => {
    document.documentElement.setAttribute('data-font-size', sizeKey);
    document.documentElement.style.setProperty('--font-scale', fontScaleFor(sizeKey));
  };

  /** 主题设置串（`light`/`dark`/`system`）→ 实际生效主题。 */
  const resolveEffectiveTheme = (t: string): 'light' | 'dark' => {
    if (t === 'light') return 'light';
    if (t === 'dark') return 'dark';
    const isDark = !!window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches;
    return isDark ? 'dark' : 'light';
  };

  /** 应用主题到 state + 根节点 `data-theme`（乐观应用与失败回滚同一路径）。 */
  const applyTheme = (t: string) => {
    const effective = resolveEffectiveTheme(t);
    setTheme(effective);
    document.documentElement.setAttribute('data-theme', effective);
  };

  const applyUiZoom = (scaleStr: string) => {
    const factor = appZoomFactor(scaleStr);
    if (factor === null) return;
    document.documentElement.style.setProperty('--app-zoom', `${factor}`);
  };

  /** 同步视觉设置到 DOM，供乐观更新与失败回滚共用。 */
  const applyVisualSetting = <K extends keyof AppSettings>(key: K, value: AppSettings[K]) => {
    if (key === 'theme') {
      applyTheme(String(value));
    } else if (key === 'font_size') {
      applyFontSize(String(value));
    } else if (key === 'ui_scale') {
      applyUiZoom(String(value));
    }
  };

  // 将持久化设置快照合并入 AppSettings 并应用主题 / 字号 / 缩放（导入备份后复用同一路径）
  const applyPersistedSettings = useLatestCallback((
    persisted: Record<string, string>,
    source?: 'startup',
    writesAtRead: Partial<Record<keyof AppSettings, number>> = { ...latestWriteSeq.current },
  ) => {
    const merged: AppSettings = { ...DEFAULT_SETTINGS };
    for (const [k, v] of Object.entries(persisted)) {
      if (k in merged) {
        if (typeof (DEFAULT_SETTINGS as any)[k] === 'boolean') {
          (merged as any)[k] = v === 'true';
        } else if (typeof (DEFAULT_SETTINGS as any)[k] === 'number') {
          // 显式判空：`0` 是合法挡位（TTL 实时校验档），不得被 truthy 兜底吞掉；
          // 非数字串（NaN）仍回默认。
          const n = Number(v);
          (merged as any)[k] =
            v === '' || v == null || !Number.isFinite(n) ? (DEFAULT_SETTINGS as any)[k] : n;
        } else {
          (merged as any)[k] = v;
        }
      }
    }
    if (!merged.download_dir) {
      merged.download_dir = DEFAULT_SETTINGS.download_dir;
    }
    merged.language = resolveLanguage(persisted.language);
    const preserve = new Set((Object.keys(merged) as (keyof AppSettings)[]).filter(key => {
      const live = latestWriteSeq.current[key] ?? 0;
      return live !== (writesAtRead[key] ?? 0) || (source === 'startup' && live !== 0)
        || writeTails.current.has(key);
    }));
    for (const key of Object.keys(merged) as (keyof AppSettings)[]) {
      if (!preserve.has(key)) Object.assign(committed.current, { [key]: merged[key] });
    }
    setSettings(prev => {
      const next = { ...merged };
      for (const key of preserve) Object.assign(next, { [key]: prev[key] });
      return next;
    });
    if (!preserve.has('catalog_source_urls')) {
      setSourcesLoaded(typeof persisted.catalog_source_urls === 'string');
      if (sourcesValue.current !== merged.catalog_source_urls) {
        sourcesValue.current = merged.catalog_source_urls;
        catalogSync.invalidateFeedback();
      }
    }
    if (!preserve.has('language')) void changeUiLanguage(merged.language).catch(() => undefined);
    if (!preserve.has('theme')) applyTheme(merged.theme);
    if (!preserve.has('font_size')) applyFontSize(merged.font_size);
    if (!preserve.has('ui_scale')) applyUiZoom(merged.ui_scale);
  });

  // Guard all keys, including DOM/i18n side effects. Startup IPC starts before App mounts.
  const captureSettingsSnapshot = useLatestCallback((source?: 'startup') => {
    if (source !== 'startup') catalogSync.noteImport();
    const writes = { ...latestWriteSeq.current };
    return (persisted: Record<string, string>) => applyPersistedSettings(persisted, source, writes);
  });

  const handleSelectMirror = useLatestCallback(async (mirrorId: string) => {
    if (!(await tauriApi.switchMirror(mirrorId))) {
      throw new Error(i18n.t('settings.mirror_replay_rejected'));
    }
    latestWriteSeq.current.active_mirror = (latestWriteSeq.current.active_mirror ?? 0) + 1;
    committed.current.active_mirror = mirrorId;
    setSettings((prev) => ({ ...prev, active_mirror: mirrorId }));
  });

  // 根据系统色彩偏好初始化主题（随后由 App 初始加载获取的持久化快照覆盖）
  useEffect(() => {
    const existing = document.documentElement.getAttribute('data-theme');
    if (existing === 'light' || existing === 'dark') {
      setTheme(existing);
      return;
    }
    const isDark = window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches;
    const initialTheme = isDark ? 'dark' : 'light';
    setTheme(initialTheme);
    document.documentElement.setAttribute('data-theme', initialTheme);
  }, []);

  // 跟随系统主题动态监听
  useEffect(() => {
    if (typeof window === 'undefined' || !window.matchMedia) return;    const mediaQuery = window.matchMedia('(prefers-color-scheme: dark)');
    const handleChange = (e: MediaQueryListEvent) => {
      if (settings.theme === 'system') {
        const nextTheme = e.matches ? 'dark' : 'light';
        setTheme(nextTheme);
        document.documentElement.setAttribute('data-theme', nextTheme);
      }
    };
    mediaQuery.addEventListener('change', handleChange);
    return () => mediaQuery.removeEventListener('change', handleChange);
  }, [settings.theme]);

  useEffect(() => {
    void syncWindowTheme(settings.theme === 'system' ? null : settings.theme);
  }, [settings.theme]);

  // 主题快速切换器
  const handleToggleTheme = useLatestCallback(() => {
    const next = theme === 'light' ? 'dark' : 'light';
    applyTheme(next);
    void handleUpdateSetting('theme', next);
  });

  const handleSetTheme = useLatestCallback((t: 'light' | 'dark' | 'system') => {
    applyTheme(t);
    void handleUpdateSetting('theme', t);
  });

  // 仅更新单项，保留其余设置。
  const handleUpdateSetting = useLatestCallback(async <K extends keyof AppSettings>(key: K, value: AppSettings[K]) => {
    const seq = (latestWriteSeq.current[key] ?? 0) + 1;
    latestWriteSeq.current[key] = seq;
    setSettings((prev) => ({ ...prev, [key]: value }));
    // 同键按提交顺序落库。即使已有更新的输入，上一笔成功值仍是失败时的回退点。
    const normalized = normalizeSettingLikeBackend(key, value);
    const save = async () => {
      if (!(await tauriApi.saveSetting(key, String(value)))) throw new Error(key);
      committed.current[key] = normalized;
    };
    const tail = writeTails.current.get(key);
    const write = tail ? tail.then(save, save) : save();
    writeTails.current.set(key, write);
    try {
      await write;
    } catch (e) {
      // 该键已被后续写入接手时不回滚：回滚会把在途/已生效的新值覆盖成旧快照。
      if (latestWriteSeq.current[key] === seq) {
        const previous = committed.current[key];
        setSettings((prev) => ({ ...prev, [key]: previous }));
        applyVisualSetting(key, previous);
      }
      notifyToast(i18n.t('settings.persist_failed', { error: String(e) }), 'error');
      return;
    } finally {
      if (writeTails.current.get(key) === write) writeTails.current.delete(key);
    }
    if (latestWriteSeq.current[key] !== seq) return;
    if (normalized !== value) {
      setSettings((prev) => ({ ...prev, [key]: normalized }));
    }

    if (key === 'language') {
      try {
        await changeUiLanguage(String(value));
      } catch (error) {
        if (latestWriteSeq.current.language === seq) {
          setSettings(prev => ({ ...prev, language: resolveLanguage(i18n.language) }));
          notifyToast(i18n.t('settings.persist_failed', { error: String(error) }), 'error');
        }
      }
    } else {
      applyVisualSetting(key, value);
    }
  });

  const handleToggleLanguage = useLatestCallback(() => {
    const nextLang = settings.language === 'zh-CN' ? 'en-US' : 'zh-CN';
    void handleUpdateSetting('language', nextLang);
  });

  return useMemo(() => ({
    theme,
    settings,
    applyPersistedSettings,
    captureSettingsSnapshot,
    handleToggleTheme,
    handleSetTheme,
    handleToggleLanguage,
    handleUpdateSetting,
    handleSelectMirror,
    catalogSync,
  }), [
    theme, settings, applyPersistedSettings, captureSettingsSnapshot, handleToggleTheme, handleSetTheme,
    handleToggleLanguage, handleUpdateSetting, handleSelectMirror, catalogSync,
  ]);
}
