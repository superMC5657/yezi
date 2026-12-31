import { useEffect, useRef, useState, type ReactNode } from 'react';
import { CircleAlert, LoaderCircle, Package, WifiOff, X } from 'lucide-react';
import { ModalShell } from '../../tauri/src/components/ModalShell';
import { getInitials } from '../../tauri/src/components/appInitials';
import { catalog } from './catalog';
import type { CatalogRow } from './commands';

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
    {retry && <button className="btn-fluent btn-fill" onClick={retry}>重试</button>}
  </div>;
}

export function Dialog({ title, children }: { title: string; children: ReactNode }) {
  const back = () => history.back();
  return <ModalShell size="sm" ariaLabel={title} onClose={back}>
    <header className="modal-header">
      <h2 className="modal-title">{title}</h2>
      <button className="btn-fluent btn-ghost btn-icon-only" aria-label="关闭" onClick={back}>
        <X aria-hidden="true" />
      </button>
    </header>
    <div className="modal-body">{children}</div>
  </ModalShell>;
}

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

function loadIcon(id: string, online: boolean) {
  const key = online + id;
  const existing = pending.get(key);
  if (existing) return existing;
  if (online && (retryAfter.get(id) ?? 0) > Date.now()) return;
  const request = catalog.icon(id, online).catch(() => null).then(url => {
    if (url?.startsWith('data:image/')) {
      if (online) retryAfter.delete(id);
      return url;
    }
    if (online) deferIcon(id);
    return null;
  }).finally(() => pending.delete(key));
  pending.set(key, request);
  return request;
}

export function AppIcon({ app, online, size = 'md' }: {
  app: CatalogRow; online: boolean; size?: 'sm' | 'md' | 'lg' | 'hero';
}) {
  const frame = useRef<HTMLSpanElement>(null);
  const [image, setImage] = useState<{ id: string; url: string; online: boolean }>();
  const icon = image?.id === app.id ? image : null;
  useEffect(() => {
    if (!frame.current || !window.IntersectionObserver) return;
    let current = true;
    const observer = new IntersectionObserver(entries => {
      if (!current || !entries.some(entry => entry.isIntersecting)) return;
      observer.disconnect();
      loadIcon(app.id, online)?.then(url => {
        if (current && url) setImage({ id: app.id, url, online });
      });
    });
    observer.observe(frame.current);
    return () => { current = false; observer.disconnect(); };
  }, [app.id, online]);

  return (
    <span className={'app-icon-frame size-' + size} ref={frame} aria-hidden="true">
      {icon
        ? <img className="app-icon-image" src={icon.url} alt="" onError={() => {
            if (icon.online) deferIcon(icon.id);
            setImage(undefined);
          }} />
        : <span className="app-icon-frame-inner">
          {getInitials(app.name) ?? <Package size="1.1em" strokeWidth={1.5} />}
        </span>}
    </span>
  );
}

export function AppList({ apps, open, online, recent }: {
  apps: CatalogRow[]; open: OpenApp; online: boolean; recent?: boolean;
}) {
  return <ul>{apps.map(app => (
    <li key={app.id}>
      <button className="app-card" onClick={() => open(app)} aria-label={'查看 ' + app.name + ' 详情'}>
        <AppIcon app={app} online={online} />
        <span className="app-meta">
          <span className="app-name">{app.name}</span>
          <span className="summary">{recent && app.released_at
            ? [app.released_at, app.latest_version].filter(Boolean).join(' · ')
            : app.description || app.id}</span>
        </span>
        {app.source !== 'remote' && (
          <span className="status-tag">{app.source === 'local' ? '本地收录' : '来源未知'}</span>
        )}
      </button>
    </li>
  ))}</ul>;
}
