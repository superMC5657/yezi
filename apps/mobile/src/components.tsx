import { createContext, useContext, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { CircleAlert, LoaderCircle, Package, WifiOff, X } from 'lucide-react';
import { ModalShell } from '../../tauri/src/components/ModalShell';
import { getInitials } from '../../tauri/src/components/appInitials';
import { catalog } from './catalog';
import type { CatalogRow } from './commands';
import { t, shared, description } from './i18n';

export type OpenApp = (app: CatalogRow) => void;

export function Loading({ children }: { children: ReactNode }) {
  return <p className="notice" role="status">
    <LoaderCircle className="icon-spin" aria-hidden="true" />{children}
  </p>;
}

export function Notice({ children, retry, offline }: {
  children: ReactNode; retry?: () => void; offline?: boolean;
}) {
  const Icon = offline ? WifiOff : CircleAlert;
  return <div className="notice" role={offline ? 'status' : 'alert'}>
    <Icon aria-hidden="true" /><p>{children}</p>
    {retry && <button className="btn-fluent btn-fill" onClick={retry}>{shared('categories', 'retry')}</button>}
  </div>;
}

export function Dialog({ title, children, footer }: { title: string; children: ReactNode; footer?: ReactNode }) {
  const back = () => history.back();
  return <ModalShell size="sm" ariaLabel={title} onClose={back}>
    <header className="modal-header">
      <h2 className="modal-title">{title}</h2>
      <button className="btn-fluent btn-ghost btn-icon-only" aria-label={shared('titlebar', 'close')} onClick={back}>
        <X aria-hidden="true" />
      </button>
    </header>
    <div className="modal-body">{children}</div>
    {footer && <div className="modal-footer">{footer}</div>}
  </ModalShell>;
}

// Catalog invalidations can change an icon without changing the application ID.
export const IconRevision = createContext(0);

// The banner and a visible row may request the same icon in the same frame.
const pending = new Map<string, Promise<string | null>>();
const retryAfter = new Map<string, number>();
const ICON_BACKOFF_MS = 30_000;
const MAX_FAILURES = 256;

function deferIcon(id: string) {
  retryAfter.delete(id);
  retryAfter.set(id, Date.now() + ICON_BACKOFF_MS);
  if (retryAfter.size > MAX_FAILURES) retryAfter.delete(retryAfter.keys().next().value!);
}

function loadIcon(id: string, source: string, online: boolean) {
  const key = online + source;
  const existing = pending.get(key);
  if (existing) return existing;
  if (online && (retryAfter.get(source) ?? 0) > Date.now()) return;
  const request = catalog.icon(id, online).catch(() => null).then(url => {
    if (url?.startsWith('data:image/')) {
      if (online) retryAfter.delete(source);
      return url;
    }
    if (online) deferIcon(source);
    return null;
  }).finally(() => pending.delete(key));
  pending.set(key, request);
  return request;
}

export function AppIcon({ app, online, size = 'md' }: {
  app: CatalogRow; online: boolean; size?: 'sm' | 'md' | 'lg' | 'hero';
}) {
  const frame = useRef<HTMLSpanElement>(null);
  const source = useContext(IconRevision) + ':' + app.source + ':' + app.id;
  const [image, setImage] = useState<{ source: string; url: string; online: boolean }>();
  const icon = image?.source === source ? image : null;
  useEffect(() => {
    if (!frame.current || !window.IntersectionObserver) return;
    let current = true;
    const observer = new IntersectionObserver(entries => {
      if (!current || !entries.some(entry => entry.isIntersecting)) return;
      observer.disconnect();
      loadIcon(app.id, source, online)?.then(url => {
        if (current && url) setImage({ source, url, online });
      });
    });
    observer.observe(frame.current);
    return () => { current = false; observer.disconnect(); };
  }, [app.id, source, online]);

  return (
    <span className={'app-icon-frame size-' + size} ref={frame} aria-hidden="true">
      {icon
        ? <img className="app-icon-image" src={icon.url} alt="" onError={() => {
            if (icon.online) deferIcon(icon.source);
            setImage(undefined);
          }} />
        : <span className="app-icon-frame-inner">
          {getInitials(app.name) ?? <Package size="1.1em" strokeWidth={1.5} />}
        </span>}
    </span>
  );
}

function summary(app: CatalogRow) {
  if (app.cataloged !== false || app.description) return description(app);
  // Without its card nobody knows whether the repository has a description.
  return app.needs_card ? '' : shared('trends', 'no_desc');
}

const FORGES: Record<string, string> = {
  github: 'GitHub', gitlab: 'GitLab', codeberg: 'Codeberg', gitea: 'Gitea',
};

export function forgeName(app: CatalogRow) {
  return FORGES[app.forge ?? 'github'] ?? app.forge!;
}

function sourceTag(app: CatalogRow) {
  if (app.source === 'remote') return null;
  return app.source === 'local' ? shared('app', 'local_badge')
    : app.cataloged === false ? t('未收录', 'Not in catalog') : t('来源未知', 'Unknown source');
}

export function AppList({ apps, open, online, recent, featured, note, label }: {
  apps: CatalogRow[]; open: OpenApp; online: boolean; recent?: boolean; featured?: boolean;
  /** One more line under the summary, such as the star gain or why the app matched. */
  note?: (app: CatalogRow) => ReactNode; label?: string;
}) {
  const scope = useId();
  return <ul aria-label={label} className={featured ? 'card-grid card-grid-compact featured-card-grid' : undefined}>{apps.map(app => {
    const tag = sourceTag(app);
    const extra = note?.(app);
    const text = recent && app.released_at
      ? [app.released_at, app.latest_version].filter(Boolean).join(' · ') : summary(app);
    // The label hides the content of the button, so the facts next to the name are read as its description.
    const facts = { id: `${scope}id-${app.id}`, note: `${scope}note-${app.id}`, tag: `${scope}tag-${app.id}` };
    // Names outside the catalog are not unique, so the owner is part of the row.
    const wild = app.cataloged === false;
    return (
      <li key={app.id}>
        <button className="app-card" onClick={() => open(app)} aria-label={t(`查看 ${app.name} 详情`, `View details for ${app.name}`)}
          aria-describedby={[wild && facts.id, extra && facts.note, tag && facts.tag].filter(Boolean).join(' ') || undefined}>
          <AppIcon app={app} online={online} />
          <span className="app-meta">
            <span className="app-name">{app.name}</span>
            {wild && <span className="row-id" id={facts.id}>{app.id}</span>}
            {text && <span className="summary">{text}</span>}
            {extra && <span className="row-note" id={facts.note}>{extra}</span>}
          </span>
          {tag && <span className="status-tag" id={facts.tag}>{tag}</span>}
        </button>
      </li>
    );
  })}</ul>;
}
