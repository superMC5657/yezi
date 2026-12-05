import React, { useMemo } from 'react';
import { tauriApi } from '../../services/api';
import { useResolvedMarkdownImages } from '../../services/assetCache';
import { renderDiscussionMarkdown } from './discussionFormat';

/** 讨论正文渲染：链接与图片点击统一经系统浏览器打开（仅 http/https），远端图片在真实 Tauri 下经后端缓存转 data: URI。 */
export const DiscussionMarkdown: React.FC<{ body: string; className?: string }> = ({ body, className }) => {
  const baseHtml = useMemo(() => renderDiscussionMarkdown(body), [body]);
  const origImgSrcs = useMemo(() => {
    if (!baseHtml || !baseHtml.includes('<img')) return [] as string[];
    const doc = new DOMParser().parseFromString(baseHtml, 'text/html');
    return Array.from(doc.querySelectorAll('img')).map((el) => (el.getAttribute('src') || '').trim());
  }, [baseHtml]);
  const html = useResolvedMarkdownImages(baseHtml);
  const onClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const target = e.target as HTMLElement;
    const anchor = target.closest('a');
    if (!anchor && target.tagName !== 'IMG') return;
    let href: string | null = null;
    if (anchor) {
      href = anchor.getAttribute('href');
    } else {
      const src = target.getAttribute('src');
      if (src && /^https?:\/\//i.test(src)) {
        href = src;
      } else {
        const imgs = Array.from(e.currentTarget.querySelectorAll('img'));
        const idx = imgs.indexOf(target as HTMLImageElement);
        href = idx >= 0 ? (origImgSrcs[idx] || null) : null;
      }
    }
    e.preventDefault();
    if (href && /^https?:\/\//i.test(href)) void tauriApi.openUrl(href);
  };
  if (!html) return null;
  return (
    <div
      className={`readme-markdown-body launchpad-markdown ${className ?? ''}`.trim()}
      onClick={onClick}
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
};
