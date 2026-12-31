import { useEffect, useState } from 'react';
import { ChevronRight, RefreshCw } from 'lucide-react';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import { visitSeed } from '../../tauri/src/services/visitSeed';
import { catalog, type Home } from './catalog';
import { AppIcon, AppList, Loading, Notice, type OpenApp } from './components';
import type { CatalogRow } from './commands';
import type { useStartup } from './useStartup';

type Startup = ReturnType<typeof useStartup>;

export function CatalogStatus({ startup, home }: { startup: Startup; home?: boolean }) {
  const { snapshot, readFailed, refresh, offline, retry } = startup;
  if (readFailed) return <Notice retry={retry}>{snapshot?.apps
    ? '未能重新读取本地目录' : '无法打开本地目录，请检查存储空间后重试'}</Notice>;
  if (!snapshot?.apps) return <Loading>正在读取本地目录…</Loading>;
  if (offline) return <Notice offline retry={retry}>当前离线，显示本地目录</Notice>;
  if (refresh === 'failed') return <Notice retry={retry}>刷新失败，显示本地目录</Notice>;
  return home ? <p className="caption" role="status">
    Android 应用 · {refresh === 'pending' ? '正在刷新' : refresh === 'synced' ? '已同步' : '本地目录'}
  </p> : null;
}

function Featured({ apps, open, online }: { apps: CatalogRow[]; open: OpenApp; online: boolean }) {
  const [hero, ...others] = apps;
  const satellites = [[79, 27], [20, 27], [83, 74], [21, 77]];
  return <>
    <button className="hero-banner" onClick={() => open(hero)} aria-label={'查看 ' + hero.name + ' 详情'}>
      <span className="hero-visual" aria-hidden="true">
        {[152, 232, 316].map((diameter, i) => (
          <span key={diameter} className="hero-ring"
            style={{ width: diameter, height: diameter, opacity: 1 - i * 0.3 }} />
        ))}
        <span className="hero-icon-card"><AppIcon app={hero} online={online} size="hero" /></span>
        {others.slice(0, satellites.length).map((app, i) => (
          <span key={app.id} className="hero-satellite"
            style={{ left: satellites[i][0] + '%', top: satellites[i][1] + '%' }}>
            <AppIcon app={app} online={online} size={i % 2 ? 'sm' : 'md'} />
          </span>
        ))}
      </span>
      <span className="hero-content">
        <span className="hero-title">
          <AppIcon app={hero} online={online} size="lg" />
          <span>{hero.name}</span>
        </span>
        <span className="hero-desc">{hero.description || hero.id}</span>
        <span className="hero-link">查看详情<ChevronRight size={16} aria-hidden="true" /></span>
      </span>
    </button>
    {!!others.length && <ul className="card-grid card-grid-compact featured-card-grid">
      {others.map(app => (
        <li key={app.id}>
          <button className="featured-shelf-card" onClick={() => open(app)} aria-label={'查看 ' + app.name + ' 详情'}>
            <AppIcon app={app} online={online} />
            <span className="app-meta">
              <span className="app-name">{app.name}</span>
              <span className="summary">{app.description || app.id}</span>
            </span>
          </button>
        </li>
      ))}
    </ul>}
  </>;
}

export function HomePage({ startup, open, discover }: {
  startup: Startup; open: OpenApp; discover: () => void;
}) {
  const { snapshot, readFailed, refresh, offline, retry } = startup;
  const [seed] = useState(() => visitSeed());
  const [page, setPage] = useState<Home>();
  const [failure, setFailure] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const preview = snapshot?.apps;

  useEffect(() => {
    if (!preview) return;
    let current = true;
    catalog.home(seed).then(result => {
      if (current) { setPage(result); setFailure(false); }
    }, () => { if (current) setFailure(true); });
    return () => { current = false; };
  }, [preview, attempt, seed]);

  const apps = page?.featured ?? preview;
  const featured = page && !page.fallback && !!apps?.length;
  const busy = refresh === 'pending';
  return <>
    <PageHeader title={featured ? '精选' : 'Android 应用'} actions={preview && !readFailed && !offline && refresh !== 'failed' && (
      <button className="btn-fluent btn-icon-only btn-ghost" aria-label="刷新目录"
        aria-busy={busy} disabled={busy} onClick={retry}>
        <RefreshCw className={busy ? 'icon-spin' : undefined} aria-hidden="true" />
      </button>
    )} />
    <CatalogStatus startup={startup} home />
    {failure && <Notice retry={() => setAttempt(value => value + 1)}>精选加载失败，保留本地内容</Notice>}
    {apps && (featured
      ? <Featured apps={apps} open={open} online={!offline} />
      : apps.length
        ? <AppList apps={apps} open={open} online={!offline} />
        : <p>本地目录中暂无 Android 应用</p>)}
    {page && <>
      <h3>最近更新</h3>
      {page.recent.length
        ? <AppList apps={page.recent} open={open} online={!offline} recent />
        : <p className="caption">近七天暂无应用发布新版本</p>}
      <button className="btn-fluent btn-fill more" onClick={discover}>浏览全部应用<ChevronRight aria-hidden="true" /></button>
    </>}
  </>;
}
