import { useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type Ref } from 'react';
import { createPortal } from 'react-dom';
import { CopyIcon } from '../../tauri/src/components/CopyIcon';
import { useCopy } from '../../tauri/src/components/useCopy';
import { jumpToReadme } from '../../tauri/src/components/AppDetailModal/readmeRender';
import { ASSET_PLACEHOLDER_SRC, useMarkdownImages } from '../../tauri/src/services/markdownImages';
import type { Gallery } from './ImagePreview';
import { Notice } from './components';
import { copyOut, openLink, Platform, project } from './project';
import { shared, t } from './i18n';

function usePictures(appId: string, online: boolean) {
  const loaded = useMemo(() => new Map<string, string>(), [appId]);
  const [attempt, setAttempt] = useState(0);
  const [missing, setMissing] = useState(0);
  const source = useMemo(() => ({
    cached: (url: string) => loaded.get(url),
    async resolve(url: string) {
      const data = await project.readmeImage(appId, url).catch(() => null);
      if (data) loaded.set(url, data);
      return data ?? '';
    },
  }), [appId, loaded, attempt]);
  const retry = useCallback(() => setAttempt(value => value + 1), []);
  // Pictures that were missed offline are fetched once the connection returns.
  const before = useRef(online);
  useEffect(() => {
    const returned = online && !before.current;
    before.current = online;
    if (returned && missing) retry();
  }, [online, missing, retry]);
  return { source, missing, setMissing, retry };
}

/** Sanitized repository text. Links, copies and pictures leave the page only through named commands. */
export function Markdown({ html, appId, online, openImage, body, children }: {
  html: string; appId: string; online: boolean; openImage: (gallery: Gallery) => void;
  body?: Ref<HTMLDivElement>; children?: ReactNode;
}) {
  const clipboard = useContext(Platform)?.clipboard;
  const { source, missing, setMissing, retry } = usePictures(appId, online);
  const { htmlProps, containerRef } = useMarkdownImages(html, appId, source);
  const root = useRef<HTMLDivElement>(null);
  const [headers, setHeaders] = useState<HTMLElement[]>([]);
  const { copiedKey, failedKey, copy, reset } = useCopy();
  const mount = useCallback((node: HTMLDivElement | null) => {
    root.current = node;
    containerRef(node);
    if (typeof body === 'function') body(node);
    else if (body) body.current = node;
  }, [containerRef, body]);

  useLayoutEffect(() => {
    reset();
    setHeaders(Array.from(root.current?.querySelectorAll<HTMLElement>('.readme-code-head') ?? []));
  }, [htmlProps, reset]);

  useLayoutEffect(() => {
    const view = root.current;
    if (!view) return;
    // An answered picture still on the placeholder was not found. Without a source the page shows its text.
    const check = () => {
      let count = 0;
      for (const image of view.querySelectorAll<HTMLImageElement>('img[data-yezi-proxied-src]')) {
        if (image.hasAttribute('data-yezi-src')) continue;
        const src = image.getAttribute('src');
        if (src && src !== ASSET_PLACEHOLDER_SRC) continue;
        if (src) image.removeAttribute('src');
        image.classList.add('readme-missing');
        count++;
      }
      setMissing(count);
    };
    const broken = (event: Event) => {
      const image = event.target as HTMLImageElement;
      if (image.tagName === 'IMG') image.src = ASSET_PLACEHOLDER_SRC;
    };
    const observer = new MutationObserver(check);
    observer.observe(view, { subtree: true, attributes: true, attributeFilter: ['data-yezi-src', 'src'] });
    view.addEventListener('error', broken, true);
    check();
    return () => { observer.disconnect(); view.removeEventListener('error', broken, true); };
  }, [htmlProps, setMissing]);

  function activate(target: HTMLElement) {
    if (!target.matches('img.readme-zoomable') || target.closest('a')) return false;
    const images = Array.from(root.current!.querySelectorAll<HTMLImageElement>('img.readme-zoomable:not(a img)'))
      .filter(image => image.src && image.getAttribute('src') !== ASSET_PLACEHOLDER_SRC);
    const index = images.indexOf(target as HTMLImageElement);
    if (index >= 0) openImage({ index, images: images.map(image => ({ src: image.currentSrc || image.src, alt: image.alt })) });
    return true;
  }

  function click(event: React.MouseEvent<HTMLDivElement>) {
    const target = event.target as HTMLElement;
    if (activate(target)) return;
    const link = target.closest('a');
    if (!link) return;
    // Nothing in the text may navigate the WebView, including addresses the sanitizer left alone.
    event.preventDefault();
    const href = link.getAttribute('href') ?? '';
    if (href.startsWith('#')) jumpToReadme(event.currentTarget, href.slice(1));
    // The core accepts web pages only. Anything else, such as a mail address, is shown instead of doing nothing.
    else if (href) void openLink(href);
  }

  return <>
    {children}
    {clipboard && headers.map((header, index) => {
      const key = String(index);
      const copied = copiedKey === key;
      return createPortal(<button type="button" className="btn-fluent btn-ghost" aria-label={copied ? shared('readme', 'copied') : undefined}
        onClick={() => {
          const text = header.nextElementSibling?.querySelector('code')?.textContent;
          if (text) void copy(key, () => copyOut({ text }));
        }}>
        <CopyIcon copied={copied} size={16} />{failedKey === key ? shared('readme', 'failed') : shared('readme', 'copy')}
      </button>, header, key);
    })}
    {!!missing && <Notice retry={retry} subject={t('图片', 'images')}>{t('部分图片未能加载', 'Some images could not be loaded')}</Notice>}
    <div className="readme-markdown-body" ref={mount} dangerouslySetInnerHTML={htmlProps} onClick={click}
      onKeyDown={event => {
        if (event.key !== 'Enter' && event.key !== ' ') return;
        if (activate(event.target as HTMLElement)) event.preventDefault();
      }} />
  </>;
}
