import React, { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { TFunction } from 'i18next';
import { marked } from 'marked';
import { tauriApi, type ReadmeVariant } from '../../services/api';
import { sanitizeHtml } from '../../utils/sanitize';
import { useResolvedMarkdownImages } from '../../services/assetCache';
import { normalizeId } from '../../services/normalizeId';
import { scrollBehavior } from '../../lib/motion';
import { hasActiveTextSelectionIn } from '../../utils/browserLockdown';

// GitHub Markdown 块级引用 Alerts 预处理器（支持 [!NOTE], [!TIP], [!IMPORTANT], [!WARNING], [!CAUTION]）
function preprocessGitHubAlerts(markdown: string, t?: TFunction): string {
  if (!markdown || !markdown.includes('[!')) return markdown;
  const alertRegex = /^>\s*\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\][^\n]*\n((?:^>[^\n]*\n?)*)/gim;
  return markdown.replace(alertRegex, (_match, type, body) => {
    const alertType = type.toLowerCase();
    const cleanBody = body
      .split('\n')
      .map((line: string) => line.replace(/^>\s?/, ''))
      .join('\n')
      .trim();
    const titleKey = `detail.readme.alert_${alertType}`;
    const defaultTitles: Record<string, string> = {
      note: 'Note',
      tip: 'Tip',
      important: 'Important',
      warning: 'Warning',
      caution: 'Caution',
    };
    const titleText = t ? (t(titleKey as any) as string) : (defaultTitles[alertType] || type);
    return `\n<div class="markdown-alert markdown-alert-${alertType}">\n<div class="markdown-alert-title">${titleText}</div>\n\n${cleanBody}\n\n</div>\n`;
  });
}

type ReadmeLang = 'zh-CN' | 'en-US';

function defaultLangFromI18n(lng?: string): ReadmeLang {
  if (lng && lng.toLowerCase().startsWith('zh')) return 'zh-CN';
  return 'en-US';
}

// README 变体内存缓存：appId（小写）维度存 variants + mtime，TTL 复用详情 30min。
// 命中且未过期直接复用，不调 getReadmeVariants；语言切换只切 activeMarkdown，不触发重拉。
const README_VARIANTS_TTL_MS = 30 * 60 * 1000;
const README_VARIANTS_LIMIT = 48;

interface ReadmeVariantsCacheEntry {
  variants: ReadmeVariant[];
  mtime: number;
}

const readmeVariantsCache = new Map<string, ReadmeVariantsCacheEntry>();

function rememberVariants(key: string, entry: ReadmeVariantsCacheEntry) {
  readmeVariantsCache.delete(key);
  readmeVariantsCache.set(key, entry);
  if (readmeVariantsCache.size > README_VARIANTS_LIMIT) {
    readmeVariantsCache.delete(readmeVariantsCache.keys().next().value!);
  }
}

function readmeCacheKey(appId: string): string {
  return normalizeId(appId);
}

/** 清理 README 变体内存缓存（传 appId 精准清理，否则全清）。 */
export function clearReadmeVariantsCache(appId?: string): void {
  if (appId) {
    readmeVariantsCache.delete(readmeCacheKey(appId));
  } else {
    readmeVariantsCache.clear();
  }
}

if (typeof window !== 'undefined') {
  window.addEventListener('yezi:oauth-changed', () => {
    readmeVariantsCache.clear();
  });
}

function normalizeReadmeVariants(input: unknown): ReadmeVariant[] {
  const list = Array.isArray(input)
    ? (input as ReadmeVariant[])
    : (input as { variants?: unknown } | null | undefined) &&
        Array.isArray((input as { variants?: unknown }).variants)
      ? ((input as { variants: ReadmeVariant[] }).variants as ReadmeVariant[])
      : [];
  return (list || []).filter(
    (v) =>
      v &&
      (v.lang === 'zh-CN' || v.lang === 'en-US') &&
      typeof v.markdown === 'string',
  );
}

/**
 * AppDetailModal README Hook：处理警示框预处理、HTML 净化、链接/图片回退，
 * 并以局部 state 管理双语 README 变体切换。
 */
export function useDetailReadme(opts: {
  readmeMarkdown: string;
  owner: string;
  repo: string;
  forgeHost: string;
  appId?: string;
  /** AppDetail 已携带的变体（若有则直接复用，不调 getReadmeVariants）。 */
  readmeVariants?: ReadmeVariant[];
  /** 缓存 TTL，默认复用详情 30min。 */
  variantsTtlMs?: number;
  /** 详情手动刷新进行中：暂缓变体请求，避免抢跑在后端清空旧缓存之前。 */
  isRefreshing?: boolean;
  /** 手动强制刷新完成序号：递增时穿透并更新变体缓存。 */
  refreshSeq?: number;
}) {
  const {
    readmeMarkdown,
    owner,
    repo,
    forgeHost,
    appId,
    readmeVariants,
    variantsTtlMs,
    isRefreshing = false,
    refreshSeq,
  } = opts;
  const { t, i18n } = useTranslation();
  const uiLang = i18n?.language;
  const cacheKey = appId ? readmeCacheKey(appId) : '';

  const [variants, setVariants] = useState<ReadmeVariant[]>([]);
  const [variantsLoading, setVariantsLoading] = useState(false);
  const [readmeLang, setReadmeLangState] = useState<ReadmeLang>(() =>
    defaultLangFromI18n(uiLang),
  );
  // 用户手动切换后保持当前选择而不被自动归一化覆盖；appId / 界面语言变化时重置
  const hasUserSelectedRef = useRef(false);
  const lastRefreshRef = useRef<{ key: string; seq: number | undefined }>({
    key: cacheKey,
    seq: refreshSeq,
  });

  // appId 切换重置 + 界面语言切换默认跟随（局部 state，不动全局 i18n）
  useEffect(() => {
    hasUserSelectedRef.current = false;
    setReadmeLangState(defaultLangFromI18n(uiLang));
  }, [cacheKey, uiLang]);

  // 变体拉取：AppDetail 自带 / 内存缓存命中（30min 内）直接复用，不调接口；
  // 空结果不入缓存（避免瞬时超时或限流在 30min 内持续锁死语言切换）；
  // 手动强制刷新完成后穿透缓存重拉；语言切换只改 activeMarkdown，不进此 effect。
  useEffect(() => {
    let cancelled = false;
    if (!cacheKey) {
      setVariants([]);
      setVariantsLoading(false);
      return;
    }
    if (isRefreshing) {
      return;
    }
    if (lastRefreshRef.current.key !== cacheKey) {
      lastRefreshRef.current = { key: cacheKey, seq: refreshSeq };
    }
    const forceBypass = refreshSeq !== undefined && refreshSeq !== lastRefreshRef.current.seq;
    if (forceBypass) {
      lastRefreshRef.current = { key: cacheKey, seq: refreshSeq };
      readmeVariantsCache.delete(cacheKey);
    }
    const ttl = variantsTtlMs ?? README_VARIANTS_TTL_MS;
    // 1. AppDetail 已带变体 → 直接复用并回填缓存
    const preset = normalizeReadmeVariants(readmeVariants);
    if (!forceBypass && preset.length > 0) {
      setVariants(preset);
      setVariantsLoading(false);
      rememberVariants(cacheKey, { variants: preset, mtime: Date.now() });
      return;
    }
    // 2. 内存缓存命中且未过期 → 直接复用（仅缓存非空变体）
    const cached = readmeVariantsCache.get(cacheKey);
    if (!forceBypass && cached && cached.variants.length > 0 && Date.now() - cached.mtime < ttl) {
      rememberVariants(cacheKey, cached);
      setVariants(cached.variants);
      setVariantsLoading(false);
      return;
    }
    if (cached) readmeVariantsCache.delete(cacheKey);
    // README 页签挂载即拉取变体（语言切换只改 activeMarkdown，不重拉）。
    setVariants([]);
    setVariantsLoading(true);
    (async () => {
      try {
        const res = (await (tauriApi as unknown as {
          getReadmeVariants?: (id: string, forceRefresh?: boolean) => Promise<unknown>;
        }).getReadmeVariants?.(cacheKey, forceBypass)) as
          | { variants?: ReadmeVariant[] }
          | ReadmeVariant[]
          | null
          | undefined;
        if (cancelled) return;
        const list = normalizeReadmeVariants(res);
        setVariants(list);
        if (list.length > 0) {
          rememberVariants(cacheKey, { variants: list, mtime: Date.now() });
        }
      } catch {
        if (!cancelled) setVariants([]);
      } finally {
        if (!cancelled) setVariantsLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [cacheKey, readmeVariants, variantsTtlMs, isRefreshing, refreshSeq]);

  const hasZhVariant = useMemo(
    () => variants.some((v) => v.lang === 'zh-CN'),
    [variants],
  );
  const hasEnVariant = useMemo(
    () => variants.some((v) => v.lang === 'en-US'),
    [variants],
  );

  // 变体加载完成后按当前选中做一次对齐：无对应变体时回退到存在的那一侧，
  // 保证高亮与内容一致；若用户已手动选过则保持当前选择。
  useEffect(() => {
    if (variantsLoading) return;
    if (hasUserSelectedRef.current) return;
    if (!appId) return;
    let desired: ReadmeLang | null = null;
    if (hasZhVariant && hasEnVariant) {
      desired = defaultLangFromI18n(uiLang);
    } else if (hasZhVariant && !hasEnVariant) {
      desired = 'zh-CN';
    } else if (!hasZhVariant && hasEnVariant) {
      desired = 'en-US';
    } else {
      return;
    }
    if (desired !== readmeLang) {
      setReadmeLangState(desired);
    }
  }, [variantsLoading, hasZhVariant, hasEnVariant, uiLang, appId, readmeLang]);

  const activeMarkdown = useMemo(() => {
    const hit = variants.find((v) => v.lang === readmeLang);
    if (hit && hit.markdown) return hit.markdown;
    return readmeMarkdown;
  }, [variants, readmeLang, readmeMarkdown]);

  const { rawBaseUrl, repoBaseUrl } = useMemo(() => {
    const host = forgeHost || 'github.com';
    if (host.includes('github.com')) {
      return {
        rawBaseUrl: `https://raw.githubusercontent.com/${owner}/${repo}/HEAD/`,
        repoBaseUrl: `https://github.com/${owner}/${repo}/blob/HEAD/`,
      };
    }
    return {
      rawBaseUrl: `https://${host}/${owner}/${repo}/raw/branch/main/`,
      repoBaseUrl: `https://${host}/${owner}/${repo}/src/branch/main/`,
    };
  }, [owner, repo, forgeHost]);

  // 净化后的基准 HTML（同步首屏），本地缓存命中后再升级为替换版
  const baseReadmeHtml = useMemo(() => {
    if (!activeMarkdown) return '';
    const preprocessed = preprocessGitHubAlerts(activeMarkdown, t);
    const rawParsed = marked.parse(preprocessed, {
      async: false,
      gfm: true,
      breaks: false,
    }) as string;
    return sanitizeHtml(rawParsed, { rawBaseUrl, repoBaseUrl });
  }, [activeMarkdown, rawBaseUrl, repoBaseUrl, t]);

  // 图片收敛：真实 Tauri 下首屏不挂远端图片，经后端缓存解析为 data: 后回填（动态徽章保持原链）。
  const { htmlProps: readmeHtmlProps, containerRef: readmeContainerRef } = useResolvedMarkdownImages(baseReadmeHtml, appId);

  const setReadmeLang = (lang: ReadmeLang) => {
    hasUserSelectedRef.current = true;
    setReadmeLangState(lang);
  };

  // 拦截超链接点击：内部锚点平滑滚动定位，外链直通系统默认浏览器；拖选链接文字时不触发跳转
  const handleReadmeClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const target = (e.target as HTMLElement).closest('a');
    if (!target) return;
    if (hasActiveTextSelectionIn(target)) {
      e.preventDefault();
      return;
    }
    const href = target.getAttribute('href');
    if (!href) return;

    // 内部锚点平滑跳转
    if (href.startsWith('#')) {
      e.preventDefault();
      const rawFragment = href.slice(1);
      let anchorId = rawFragment;
      try {
        anchorId = decodeURIComponent(rawFragment);
      } catch {
        // 非法百分号编码时回退原始片段，不抛出未捕获异常
      }
      if (anchorId) {
        const escapedAnchorId =
          typeof CSS !== 'undefined' && typeof CSS.escape === 'function'
            ? CSS.escape(anchorId)
            : anchorId.replace(/["\\\n\r\f]/g, (ch) => `\\${ch.codePointAt(0)!.toString(16)} `);
        let targetEl: Element | null = document.getElementById(anchorId);
        if (!targetEl) {
          try {
            targetEl = document.querySelector(`[name="${escapedAnchorId}"]`);
          } catch {
            targetEl = null;
          }
        }
        if (targetEl) {
          targetEl.scrollIntoView({ behavior: scrollBehavior(), block: 'start' });
        }
      }
      return;
    }

    // 外部或仓库相对链接通过系统默认浏览器打开
    if (href.startsWith('http://') || href.startsWith('https://')) {
      e.preventDefault();
      e.stopPropagation();
      tauriApi.openUrl(href);
    }
  };

  // 图片加载失败时降灰降透明度并挂 title 提示，不自动重试。
  const handleReadmeImageErrorCapture = (e: React.SyntheticEvent<HTMLDivElement, Event>) => {
    const target = e.target as HTMLElement;
    if (target.tagName.toLowerCase() !== 'img') return;
    const img = target as HTMLImageElement;
    const currentSrc = img.getAttribute('src') || '';
    if (!currentSrc || img.dataset.hasFallbackAttempted === 'true') {
      return;
    }

    // 彻底无法加载时优雅降低可见度并标注悬浮提示，杜绝破损裂图破坏页面美观
    img.dataset.hasFallbackAttempted = 'true';
    img.style.opacity = '0.45';
    img.style.filter = 'grayscale(100%)';
    img.title = t('detail.readme.image_load_failed', { name: img.alt || currentSrc });
  };

  return {
    readmeHtmlProps,
    readmeContainerRef,
    handleReadmeClick,
    handleReadmeImageErrorCapture,
    readmeLang,
    setReadmeLang,
    hasZhVariant,
    hasEnVariant,
    isVariantsLoading: variantsLoading,
  };
}
