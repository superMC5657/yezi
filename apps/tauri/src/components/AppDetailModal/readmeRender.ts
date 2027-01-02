import { useEffect, useMemo, useState, useSyncExternalStore } from 'react';
import { Marked } from 'marked';
import markedFootnote from 'marked-footnote';
import Slugger, { slug } from 'github-slugger';
import { nameToEmoji } from 'gemoji';
import hljs from 'highlight.js/lib/common';
import powershell from 'highlight.js/lib/languages/powershell';
import { PROJECT_CONFIG } from '../../config/projectConfig';
import type { PreparedReadme } from '../../services/api/catalog';
import { sanitizeHtml, splitSrcsetCandidates } from '../../utils/sanitize';
import { scrollBehavior } from '../../lib/motion';

hljs.registerLanguage('powershell', powershell);
hljs.registerAliases(['pwsh', 'ps1'], { languageName: 'powershell' });

const ALERT = /^>\s*\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\][^\n]*\n((?:^>[^\n]*\n?)*)/gim;
export type AlertKind = 'note' | 'tip' | 'important' | 'warning' | 'caution';

/** GitHub 提示块（`> [!NOTE]` 等）转为带标题的容器，标题由调用方按界面语言给出。 */
export function readmeAlerts(markdown: string, title: (kind: AlertKind) => string): string {
  if (!markdown || !markdown.includes('[!')) return markdown;
  return markdown.replace(ALERT, (_match, type: string, body: string) => {
    const kind = type.toLowerCase() as AlertKind;
    const text = body.split('\n').map(line => line.replace(/^>\s?/, '')).join('\n').trim();
    return `\n<div class="markdown-alert markdown-alert-${kind}">\n<div class="markdown-alert-title">${title(kind)}</div>\n\n${text}\n\n</div>\n`;
  });
}

/** 相对图片和相对链接在各托管源上的根地址。 */
export function readmeBases(owner: string, repo: string, forgeHost: string) {
  const host = forgeHost || 'github.com';
  if (host === 'github.com') {
    return {
      rawBaseUrl: `https://raw.githubusercontent.com/${owner}/${repo}/HEAD/`,
      repoBaseUrl: `https://github.com/${owner}/${repo}/blob/HEAD/`,
    };
  }
  if (host.includes('gitlab')) {
    return {
      rawBaseUrl: `https://${host}/${owner}/${repo}/-/raw/HEAD/`,
      repoBaseUrl: `https://${host}/${owner}/${repo}/-/blob/HEAD/`,
    };
  }
  return {
    rawBaseUrl: `https://${host}/${owner}/${repo}/raw/branch/main/`,
    repoBaseUrl: `https://${host}/${owner}/${repo}/src/branch/main/`,
  };
}

/** 正文是否需要核心先处理标题、图片和相对链接。 */
export function needsPreparation(markdown: string) {
  // Absolute images and external links already have all required information.
  return /[#<]|^.+\n[=-]+\s*$|:[\w+-]+:|\]:|\]\((?!https?:\/\/)/im.test(markdown);
}

function subscribeTheme(notify: () => void) {
  const observer = new MutationObserver(notify);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
  return () => observer.disconnect();
}

export type PrepareReadme = (
  markdown: string, owner: string, repo: string, host: string, dark: boolean,
) => Promise<PreparedReadme>;

/** 正文经核心处理后再渲染。`prepare` 在各次渲染间应保持同一引用，为 `null` 时由页面自行处理。 */
export function useReadmeDocument(
  markdown: string, owner: string, repo: string, host: string, prepare: PrepareReadme | null,
) {
  const dark = useSyncExternalStore(subscribeTheme, () => document.documentElement.dataset.theme === 'dark');
  const request = useMemo(() => ({ markdown, owner, repo, host, dark }), [markdown, owner, repo, host, dark]);
  const [answer, setAnswer] = useState<{ request: typeof request; data?: PreparedReadme }>();
  const send = needsPreparation(markdown) ? prepare : null;
  useEffect(() => {
    if (!send) return;
    let alive = true;
    send(request.markdown, request.owner, request.repo, request.host, request.dark).then(
      data => { if (alive) setAnswer({ request, data }); },
      () => { if (alive) setAnswer({ request }); },
    );
    return () => { alive = false; };
  }, [send, request]);
  // 主题重算期间保留同一份已准备好的正文，避免卸载长文档把外层滚动位置截断。
  const previous = answer?.request;
  const sameDocument = previous && previous.markdown === markdown && previous.owner === owner &&
    previous.repo === repo && previous.host === host;
  const current = send && sameDocument ? answer : undefined;
  return { dark: current?.request.dark ?? dark, pending: !!send && !current, document: current?.data };
}

interface RenderOptions {
  rawBaseUrl: string;
  repoBaseUrl: string;
  prepared?: PreparedReadme;
  dark: boolean;
  notes: string;
  back: string;
  preview: string;
}

export function renderReadme(md: string, opts: RenderOptions) {
  const headings: { id: string; title: string; level: number }[] = [];
  if (!md) return { html: '', headings };
  const parser = new Marked({ gfm: true, breaks: false }, markedFootnote({
    description: opts.notes, backRefLabel: opts.back, footnoteDivider: true,
  }), { renderer: {
    checkbox({ checked }) {
      return '<span class="readme-task" role="checkbox" aria-disabled="true" aria-checked="' +
        checked + '">' + (checked ? '☑' : '☐') + '</span> ';
    },
  } });
  let raw = parser.parse(md, { async: false });
  // Demo and offline bridge fallback. Keep untrusted HTML inert until sanitized.
  if (!opts.prepared && /<picture\b/i.test(raw)) {
    const fragment = document.createElement('template');
    fragment.innerHTML = raw;
    for (const picture of fragment.content.querySelectorAll('picture')) {
      const img = picture.querySelector('img') ?? document.createElement('img');
      const source = [...picture.querySelectorAll('source')].find(s =>
        /prefers-color-scheme/i.test(s.media) && s.media.toLowerCase().includes(opts.dark ? 'dark' : 'light'));
      const url = source && splitSrcsetCandidates(source.srcset)[0]?.split(/\s+/)[0];
      if (url) {
        img.removeAttribute('srcset');
        img.removeAttribute('sizes');
        img.setAttribute('src', url);
      }
      picture.replaceWith(img);
    }
    raw = fragment.innerHTML;
  }
  const template = document.createElement('template');
  template.innerHTML = sanitizeHtml(raw, { rawBaseUrl: opts.rawBaseUrl, repoBaseUrl: opts.repoBaseUrl, disableLinkDrag: true });
  const root = template.content;
  if (!opts.prepared) {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (!node.parentElement?.closest('pre,code,kbd') && node.nodeValue?.includes(':')) {
        node.nodeValue = node.nodeValue?.replace(/:([a-z0-9_+-]+):/gi, (raw, name) =>
          Object.prototype.hasOwnProperty.call(nameToEmoji, name) ? nameToEmoji[name] : raw) ?? '';
      }
    }
    for (const img of root.querySelectorAll('img')) {
      if (img.src.endsWith(opts.dark ? '#gh-light-mode-only' : '#gh-dark-mode-only')) img.remove();
    }
  }
  const slugger = new Slugger();
  const used = new Set<string>();
  for (const el of root.querySelectorAll('[id],a[name]')) {
    if (el.id) used.add(el.id);
    const name = el.getAttribute('name');
    if (name) used.add(name);
  }
  const outline = opts.prepared?.headings.filter(h => h.level);
  let index = 0;
  for (const el of root.querySelectorAll('h1,h2,h3,h4,h5,h6')) {
    const title = el.textContent?.trim();
    if (!title || el.classList.contains('sr-only')) continue;
    const level = Number(el.tagName[1]);
    const entry = outline?.[index];
    const matches = entry?.level === level && entry.title === title;
    if (!el.id) {
      let id = matches ? entry.id : '';
      if (!id || used.has(id)) {
        const base = slug(title) || 'readme-heading';
        do { id = slugger.slug(base); } while (used.has(id));
      }
      el.id = id;
      used.add(id);
    }
    if (matches || !outline) index++;
    headings.push({ title, level, id: el.id });
  }
  // 操作栏只挂到本次渲染生成的节点。
  for (const el of root.querySelectorAll('.readme-code-head')) el.classList.remove('readme-code-head');
  for (const code of root.querySelectorAll('pre > code')) {
    const pre = code.parentElement!;
    const language = code.className.match(/\blanguage-([\w+#.-]+)/)?.[1] ?? '';
    const text = code.textContent ?? '';
    if (language && hljs.getLanguage(language) && text.length < 100_000) {
      code.innerHTML = hljs.highlight(text, { language, ignoreIllegals: true }).value;
    }
    const header = document.createElement('div');
    header.className = 'readme-code-head';
    const label = document.createElement('span');
    label.textContent = language;
    header.append(label);
    pre.before(header);
  }
  for (const img of root.querySelectorAll<HTMLImageElement>('img:not(a img)')) {
    img.classList.remove('readme-zoomable');
    const url = img.src.toLowerCase();
    if (PROJECT_CONFIG.catalog.readmeBadgeMarkers.some(marker => url.includes(marker.toLowerCase()))) continue;
    img.classList.add('readme-zoomable');
    img.tabIndex = 0;
    if (!img.alt) img.setAttribute('aria-label', opts.preview);
    img.setAttribute('role', 'button');
  }
  return { html: template.innerHTML, headings };
}

export function jumpToReadme(root: HTMLElement, id: string) {
  const anchors = [...root.querySelectorAll<HTMLElement>('[id],a[name]')];
  const lookup = (fragment: string) => anchors.find(el =>
    el.id === fragment || el.getAttribute('name') === fragment);
  // marked-footnote 保留了编码后的 ID，普通标题则使用可读的 Unicode。
  let target = id ? lookup(id) : undefined;
  if (!target && id.includes('%')) {
    try { target = lookup(decodeURIComponent(id)); } catch { return; }
  }
  if (!target && id && id !== 'top') return;
  for (let el = target?.parentElement; el && el !== root; el = el.parentElement) {
    if (el.tagName === 'DETAILS') (el as HTMLDetailsElement).open = true;
  }
  (target ?? root).scrollIntoView({ behavior: scrollBehavior(), block: 'start' });
}
