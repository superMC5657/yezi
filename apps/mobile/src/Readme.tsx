import { useId, useMemo, useRef, useState } from 'react';
import { ChevronDown } from 'lucide-react';
import {
  jumpToReadme, readmeAlerts, readmeBases, renderReadme, useReadmeDocument,
} from '../../tauri/src/components/AppDetailModal/readmeRender';
import { fetchReason, formatCheckedAt } from './format';
import { Loading, Notice } from './components';
import { ExternalLink } from './ExternalLink';
import type { Gallery } from './ImagePreview';
import { Markdown } from './Markdown';
import { project, type ReadmePage } from './project';
import type { useReadme } from './useReadme';
import { currentLanguage, shared, t } from './i18n';

export interface Repository { owner: string; repo: string; host: string }

/** Turns repository Markdown into sanitized HTML with the links and pictures of that repository. */
export function useRendered(markdown: string, { owner, repo, host }: Repository) {
  const language = currentLanguage();
  const { document, dark, pending } = useReadmeDocument(markdown, owner, repo, host, project.prepareReadme);
  const rendered = useMemo(() => renderReadme(
    pending ? '' : readmeAlerts(document?.markdown ?? markdown, kind => shared('document', `alert_${kind}`)),
    { ...readmeBases(owner, repo, host), prepared: document, dark,
      preview: shared('readme', 'preview'), notes: shared('readme', 'notes'), back: shared('readme', 'back') },
  ), [markdown, document, pending, dark, owner, repo, host, language]);
  return { ...rendered, pending };
}

/** Says which copy is on screen when something could not be read. */
function shownCopy(page: ReadmePage, { lang, read_at }: ReadmePage['variants'][number], failed: boolean) {
  if (!failed && !page.kept.includes(lang))
    return t('当前语言已是最新，其他语言没有读到。', ' This language is up to date. Another one could not be read.');
  return read_at
    ? t(`当前显示 ${formatCheckedAt(read_at)} 保存的正文。`, ` Showing the text saved at ${formatCheckedAt(read_at)}.`)
    : t('当前显示已保存的正文。', ' Showing the saved text.');
}

const languageName = (lang: string) => lang === 'zh-CN' ? shared('readme', 'lang_zh')
  : lang === 'en-US' ? shared('readme', 'lang_en') : t('原文', 'Original');

function Outline({ headings, jump }: { headings: { id: string; title: string; level: number }[]; jump: (id: string) => void }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return <>
    <button className="btn-fluent btn-ghost apk-disclosure" aria-expanded={open} aria-controls={id} onClick={() => setOpen(!open)}>
      {shared('readme', 'contents')}<ChevronDown aria-hidden="true" />
    </button>
    {open && <nav className="readme-outline" id={id} aria-label={shared('readme', 'contents')}>
      {headings.map(({ id, title, level }, index) =>
        <button key={index} style={{ paddingInlineStart: level * 12 }} onClick={() => {
          setOpen(false);
          // The list above the text closes first, so the heading ends up where it is measured.
          requestAnimationFrame(() => jump(id));
        }}>{title}</button>)}
    </nav>}
  </>;
}

export function Readme({ readme, online, source, language, setLanguage, openImage }: {
  readme: ReturnType<typeof useReadme>; online: boolean;
  /** Address of the source repository. */
  source: string;
  /** The choice made on this page. Otherwise the text follows the language of the app. */
  language?: string; setLanguage: (language: string) => void; openImage: (gallery: Gallery) => void;
}) {
  const { page, loading, failed, retry } = readme;
  const body = useRef<HTMLDivElement>(null);
  const wanted = language ?? currentLanguage();
  const variant = page?.variants.find(row => row.lang === wanted) ?? page?.variants[0];
  const next = useRendered(variant?.markdown ?? '', page ?? { owner: '', repo: '', host: '' });
  // The text on screen stays until the next one is ready, so changing the language does not move the page.
  const shown = useRef(next);
  if (!next.pending) shown.current = next;
  const { html, headings } = shown.current;
  const reason = failed ? t('读取失败', 'Could not load it') : page?.failure && fetchReason[page.failure]();

  return <section aria-labelledby="readme-title" className="readme-page">
    <div className="readme-heading">
      <h3 id="readme-title">README</h3>
      {(page?.variants.length ?? 0) > 1 && <div className="segmented-group" role="group" aria-label={shared('readme', 'lang_switch_label')}>
        {page!.variants.map(row => <button key={row.lang} className={`segmented-item${row === variant ? ' active' : ''}`}
          aria-pressed={row === variant}
          onClick={() => setLanguage(row.lang)}>{languageName(row.lang)}</button>)}
      </div>}
    </div>
    {!loading && reason && <Notice retry={retry} subject="README">
      {t('未能更新 README：', 'README was not updated: ')}{reason}{t('。', '.')}
      {variant && shownCopy(page!, variant, failed)}
    </Notice>}
    {variant ? <>
      {headings.length > 1 && <Outline key={variant.lang} headings={headings}
        jump={id => { if (body.current) jumpToReadme(body.current, id); }} />}
      {!html && next.pending ? <Loading>{shared('document', 'loading_doc')}</Loading>
        : <Markdown html={html} appId={page!.app_id} online={online} openImage={openImage} body={body} />}
    </> : loading ? <Loading>{shared('document', 'loading_doc')}</Loading>
      : page?.unsupported ? <p className="caption">{t('叶子暂不读取此托管源的 README，请在源码仓查看：', 'YeZi doesn\'t read READMEs from this host yet. See the source repository: ')}<ExternalLink url={source}>{page.host}</ExternalLink></p>
      : !reason && <p className="caption">{page?.unchecked
        ? t('README 尚未缓存，联网后可刷新。', 'No saved README yet. Connect to the internet to refresh.')
        : t('仓库没有 README', 'This repository has no README')}</p>}
  </section>;
}
