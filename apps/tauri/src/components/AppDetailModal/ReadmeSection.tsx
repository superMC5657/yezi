import React from 'react';
import { PluginCommands } from '../plugins/Commands';
import { createPortal } from 'react-dom';
import { CopyIcon } from '../CopyIcon';
import { useCopy } from '../useCopy';
import { AlertTriangle, RotateCcw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AppDetailViewModel } from '../../types';
import { ReadmePreview, type Gallery } from './ReadmePreview';
import { jumpToReadme } from './readmeDocument';
import { ASSET_PLACEHOLDER_SRC } from '../../services/assetCache';
import { useDetailReadme } from './useDetailReadme';

interface ReadmeSectionProps {
  app: AppDetailViewModel;
  displayDesc: string;
  showSkeleton: boolean;
  onRetry?: (id: string) => void;
}

export const ReadmeSection = React.memo(function ReadmeSection({
  app,
  displayDesc,
  showSkeleton,
  onRetry,
}: ReadmeSectionProps) {
  const { t } = useTranslation();

  // README 文档渲染（见 useDetailReadme，含 zh-CN / en-US 变体局部切换）
  // AppDetail 若已带 readme_variants 则直接复用，不重调 getReadmeVariants；语言切换只切 activeMarkdown
  const {
    activeMarkdown, activeLanguage, readmeHtmlProps, headings, pending,
    readmeContainerRef,
    handleReadmeClick,
    handleReadmeImageErrorCapture,
    readmeLang,
    setReadmeLang,
    hasZhVariant,
    hasEnVariant,
    isVariantsLoading,
  } = useDetailReadme({
    readmeMarkdown: app.readme_markdown,
    owner: app.owner,
    repo: app.repo,
    forgeHost: app.forge_host,
    appId: app.id,
    readmeVariants: app.readme_variants ?? undefined,
    isRefreshing: app.isRefreshing,
    refreshSeq: app.readmeRefreshSeq,
  });

  const body = React.useRef<HTMLDivElement | null>(null);
  // 主题替换 HTML 时，屏外图片可能重新进入懒加载。只为同一篇文档保留已知尺寸。
  const sizes = React.useMemo(() => new Map<number, [number, number]>(), [app.id, activeMarkdown]);
  React.useLayoutEffect(() => {
    const listeners = new AbortController();
    const images = body.current?.querySelectorAll<HTMLImageElement>('img.readme-zoomable');
    images?.forEach((image, i) => {
      if (image.hasAttribute('width') || image.hasAttribute('height')) return;
      const loaded = () => {
        if (!image.naturalWidth || !image.naturalHeight || image.src === ASSET_PLACEHOLDER_SRC) return;
        sizes.set(i, [image.naturalWidth, image.naturalHeight]);
        image.style.removeProperty('width');
        image.style.removeProperty('aspect-ratio');
      };
      const size = sizes.get(i);
      if (size) {
        image.style.width = size[0] + 'px';
        image.style.aspectRatio = size.join(' / ');
      }
      if (image.complete) loaded();
      image.addEventListener('load', loaded, { signal: listeners.signal });
    });
    return () => listeners.abort();
  }, [sizes, readmeHtmlProps, app.loadError]);
  const [gallery, setGallery] = React.useState<Gallery | null>(null);
  const [codeHeaders, setCodeHeaders] = React.useState<HTMLElement[]>([]);
  const { copiedKey, failedKey, copy, reset } = useCopy();
  React.useLayoutEffect(() => {
    reset();
    setCodeHeaders(Array.from(body.current?.querySelectorAll<HTMLElement>('.readme-code-head') ?? []));
  }, [readmeHtmlProps, app.loadError, reset]);
  const [contents, setContents] = React.useState(false);
  const [replaced, setReplaced] = React.useState(false);
  React.useEffect(() => {
    setGallery(null);
    setContents(false);
  }, [app.id, readmeLang, readmeHtmlProps]);
  React.useEffect(() => {
    const close = () => setGallery(null);
    window.addEventListener('yezi:oauth-changed', close);
    return () => window.removeEventListener('yezi:oauth-changed', close);
  }, []);
  const mount = React.useCallback((el: HTMLDivElement | null) => {
    body.current = el;
    readmeContainerRef(el);
  }, [readmeContainerRef]);
  function openImage(target: HTMLElement) {
    const images = Array.from(body.current?.querySelectorAll<HTMLImageElement>('img.readme-zoomable:not(a img)') ?? [])
      // 屏外懒加载图片已经获得本地 URL，但解码前 naturalWidth 仍为零。
      .filter(img => img.src && img.src !== ASSET_PLACEHOLDER_SRC && (!img.complete || img.naturalWidth > 0));
    const index = images.findIndex(img => img === target);
    if (index !== -1) setGallery({ images, index });
  }
  function click(e: React.MouseEvent<HTMLDivElement>) {
    const target = e.target as HTMLElement;
    if (target.matches('img.readme-zoomable') && !target.closest('a')) openImage(target);
    else handleReadmeClick(e);
  }
  return (
    <div className="readme-preview">
      {codeHeaders.map((header, index) => {
        const key = String(index);
        const copied = copiedKey === key;
        return createPortal(
          <button type="button" className="btn-fluent btn-compact btn-ghost"
            aria-label={copied ? t('readme.copied') : undefined}
            onClick={() => {
              const code = header.nextElementSibling?.querySelector('code');
              if (code) void copy(key, code.textContent ?? '');
            }}>
            <CopyIcon copied={copied} />
            {failedKey === key ? t('readme.failed') : t('readme.copy')}
          </button>, header, key);
      })}
      {gallery && <ReadmePreview gallery={gallery} close={() => setGallery(null)} />}
      {app.loadError ? (
        <div style={{ padding: '36px 20px', textAlign: 'center' }}>
          <div style={{ fontSize: 'var(--font-md)', color: 'var(--status-warning)', marginBottom: '12px', display: 'flex', alignItems: 'center', justifyContent: 'center', gap: '6px' }}>
            <AlertTriangle size={15} strokeWidth={1.5} />
            <span>{t('detail.readme.load_failed', { error: app.loadError })}</span>
          </div>
          {onRetry && (
            <button
              type="button"
              className="btn-fluent btn-secondary btn-compact"
              onClick={() => onRetry(app.id)}
            >
              <RotateCcw size={13} strokeWidth={1.5} />
              <span>{t('detail.readme.retry')}</span>
            </button>
          )}
        </div>
      ) : (
        <>
          <div
            className="readme-lang-header"
            style={{
              display: 'flex',
              alignItems: 'center',
              gap: '12px',
              flexWrap: 'wrap',
              marginBottom: '12px',
            }}
          >
            <div
              style={{
                flex: '1 1 160px',
                minWidth: 0,
                display: 'flex',
                alignItems: 'center',
                gap: '8px',
              }}
            >
              <h4
                style={{
                  margin: 0,
                  whiteSpace: 'nowrap',
                  overflow: 'hidden',
                  textOverflow: 'ellipsis',
                }}
              >
                README
              </h4>
              {headings.length > 1 && !replaced && (
                <button type="button" className="btn-fluent btn-compact btn-ghost"
                  aria-expanded={contents} onClick={() => setContents(!contents)}>
                  {t('readme.contents')}
                </button>
              )}
            </div>
            <div
              role="group"
              aria-label={t('readme.lang_switch_label')}
              title={t('readme.lang_switch_label')}
              style={{
                display: 'flex',
                gap: '4px',
                flexShrink: 0,
                marginLeft: 'auto',
              }}
            >
              <button
                type="button"
                className={`btn-fluent btn-compact ${readmeLang === 'zh-CN' ? 'btn-fill' : 'btn-ghost'}`}
                onClick={() => setReadmeLang('zh-CN')}
                disabled={!hasZhVariant || isVariantsLoading}
                aria-pressed={readmeLang === 'zh-CN'}
                aria-label={`${t('readme.lang_switch_label')}: ${t('readme.lang_zh')}`}
                title={t('readme.lang_zh')}
              >
                <span>{t('readme.lang_zh')}</span>
              </button>
              <button
                type="button"
                className={`btn-fluent btn-compact ${readmeLang === 'en-US' ? 'btn-fill' : 'btn-ghost'}`}
                onClick={() => setReadmeLang('en-US')}
                disabled={!hasEnVariant || isVariantsLoading}
                aria-pressed={readmeLang === 'en-US'}
                aria-label={`${t('readme.lang_switch_label')}: ${t('readme.lang_en')}`}
                title={t('readme.lang_en')}
              >
                <span>{t('readme.lang_en')}</span>
              </button>
            </div>
          </div>
          {activeMarkdown && !app.isLoading && !app.isRefreshing && !isVariantsLoading && (
            <PluginCommands appId={app.id} text={activeMarkdown} kind="readme" language={activeLanguage}
              onReplace={setReplaced} />
          )}
          {contents && headings.length > 1 && !replaced && (
            <nav className="readme-outline" aria-label={t('readme.contents')}>
              {headings.map(({ id, title, level }, index) => (
                <button type="button" key={index} style={{ paddingInlineStart: level * 12 }}
                  onClick={() => {
                    setContents(false);
                    const root = body.current;
                    requestAnimationFrame(() => { if (root && body.current === root) jumpToReadme(root, id); });
                  }}>{title}</button>
              ))}
            </nav>
          )}
          {(pending || app.isLoading) && !readmeHtmlProps.__html ? (
            showSkeleton ? (
              <div style={{ padding: '28px 24px', display: 'flex', flexDirection: 'column', gap: '12px' }}>
                <div className="skeleton-box" style={{ width: '38%', height: '24px' }} />
                <div className="skeleton-box" style={{ width: '95%', height: '14px' }} />
                <div className="skeleton-box" style={{ width: '82%', height: '14px' }} />
                <div className="skeleton-box" style={{ width: '88%', height: '14px' }} />
                <div className="skeleton-box" style={{ width: '60%', height: '14px' }} />
                <div style={{ display: 'flex', alignItems: 'center', gap: '8px', marginTop: '12px', color: 'var(--text-tertiary)', fontSize: 'var(--font-base)' }}>
                  <span className="spinner-icon" />
                  <span>{t('detail.readme.loading_doc')}</span>
                </div>
              </div>
            ) : (
              <div style={{ padding: '28px 24px', color: 'var(--text-tertiary)', fontSize: 'var(--font-base)', lineHeight: '1.6' }}>
                {displayDesc}
              </div>
            )
          ) : (
            <div
              className="readme-markdown-body"
              hidden={replaced}
              ref={mount}
              dangerouslySetInnerHTML={readmeHtmlProps}
              onClick={click}
              onKeyDown={e => {
                if ((e.key === 'Enter' || e.key === ' ') && (e.target as HTMLElement).matches('img.readme-zoomable')) {
                  e.preventDefault();
                  openImage(e.target as HTMLElement);
                }
              }}
              onErrorCapture={handleReadmeImageErrorCapture}
            />
          )}
        </>
      )}
    </div>
  );
});
