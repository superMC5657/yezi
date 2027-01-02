import { useContext, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { CircleAlert, LoaderCircle, Package, WifiOff, X } from 'lucide-react';
import { ModalShell } from '../../tauri/src/components/ModalShell';
import { getInitials } from '../../tauri/src/components/appInitials';
import { useActions } from './actions';
import { chooseIcon, deferIcon, onlineIcon, storedIcon, useChosenIcon } from './icons';
import { Revision } from './revision';
import type { CatalogRow } from './commands';
import { t, shared, description } from './i18n';

export type OpenApp = (app: CatalogRow) => void;

export function Loading({ children }: { children: ReactNode }) {
  return <p className="notice" role="status">
    <LoaderCircle className="icon-spin" aria-hidden="true" />{children}
  </p>;
}

export function Notice({ children, retry, offline, subject }: {
  children: ReactNode; retry?: () => void; offline?: boolean;
  /** Names what is retried where a page can show several of these. */
  subject?: string;
}) {
  const Icon = offline ? WifiOff : CircleAlert;
  return <div className="notice" role={offline ? 'status' : 'alert'}>
    <Icon aria-hidden="true" /><p>{children}</p>
    {retry && <button className="btn-fluent btn-fill" onClick={retry}
      aria-label={subject && `${shared('categories', 'retry')} ${subject}`}>{shared('categories', 'retry')}</button>}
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

export function AppIcon({ app, online, size = 'md' }: {
  app: CatalogRow; online: boolean; size?: 'sm' | 'md' | 'lg' | 'hero';
}) {
  const frame = useRef<HTMLSpanElement>(null);
  const revision = useContext(Revision);
  const source = revision + ':' + app.source + ':' + app.id;
  const chosen = useChosenIcon(revision + ':' + app.id);
  const [image, setImage] = useState<{ source: string; url: string; online: boolean }>();
  const icon = chosen !== undefined ? chosen && { source, url: chosen, online: false }
    : image?.source === source ? image : null;
  useEffect(() => {
    if (!frame.current || !window.IntersectionObserver) return;
    let current = true;
    const observer = new IntersectionObserver(entries => {
      if (!current || !entries.some(entry => entry.isIntersecting)) return;
      observer.disconnect();
      // The stored picture shows at once. A checked one replaces it, and a failed check does not.
      storedIcon(source, app.id).then(url => {
        if (current && url) setImage(shown => shown?.source === source ? shown : { source, url, online: false });
      });
      if (online) onlineIcon(source, app.id)?.then(url => {
        if (current && url) setImage({ source, url, online: true });
      });
    });
    observer.observe(frame.current);
    return () => { current = false; observer.disconnect(); };
  }, [app.id, source, online]);

  return (
    <span className={'app-icon-frame size-' + size} ref={frame} aria-hidden="true">
      {icon
        ? <img className="app-icon-image" src={icon.url} alt="" onError={() => {
            if (chosen) return chooseIcon(revision + ':' + app.id, null);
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

export function forgeName(app: { forge?: string }) {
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
  const actionOf = useActions(apps.map(app => app.id));
  return <ul aria-label={label} className={featured ? 'card-grid card-grid-compact featured-card-grid' : undefined}>{apps.map(app => {
    const tag = sourceTag(app);
    const extra = note?.(app);
    const action = actionOf(app.id);
    const text = recent && app.released_at
      ? [app.released_at, app.latest_version].filter(Boolean).join(' · ') : summary(app);
    // The label hides the content of the button, so the facts next to the name are read as its description.
    const facts = { id: `${scope}id-${app.id}`, note: `${scope}note-${app.id}`, tag: `${scope}tag-${app.id}`, action: `${scope}action-${app.id}` };
    // Names outside the catalog are not unique, so the owner is part of the row.
    const wild = app.cataloged === false;
    return (
      <li key={app.id}>
        <button className="app-card" onClick={() => open(app)} aria-label={t(`查看 ${app.name} 详情`, `View details for ${app.name}`)}
          aria-describedby={[wild && facts.id, extra && facts.note, tag && facts.tag, action && facts.action].filter(Boolean).join(' ') || undefined}>
          <AppIcon app={app} online={online} />
          <span className="app-meta">
            <span className="app-name">{app.name}</span>
            {wild && <span className="row-id" id={facts.id}>{app.id}</span>}
            {text && <span className="summary">{text}</span>}
            {extra && <span className="row-note" id={facts.note}>{extra}</span>}
          </span>
          {(tag || action) && <span className="row-tags">
            {tag && <span className="status-tag" id={facts.tag}>{tag}</span>}
            {action && <span className="status-tag" id={facts.action}>
              {action === 'apk' ? t('有适用 APK', 'APK available') : t('仅下载', 'Download only')}</span>}
          </span>}
        </button>
      </li>
    );
  })}</ul>;
}
