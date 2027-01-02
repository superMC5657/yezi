import { useEffect, useState } from 'react';
import { ChevronRight, RefreshCw } from 'lucide-react';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import { visitSeed } from '../../tauri/src/services/visitSeed';
import { catalog, type Home } from './catalog';
import { AppIcon, AppList, Loading, Notice, type OpenApp } from './components';
import type { CatalogRow } from './commands';
import type { useStartup } from './useStartup';
import type { Recent } from './useRecent';
import { t, shared, description, platformLabel } from './i18n';

type Startup = ReturnType<typeof useStartup>;

export function CatalogStatus({ startup, home }: { startup: Startup; home?: boolean }) {
  const { snapshot, readFailed, refresh, offline, retry } = startup;
  if (readFailed) return <Notice retry={retry}>{snapshot?.apps
    ? t('未能重新读取本地目录', 'Can\'t reload the local catalog') : t('无法打开本地目录，请检查存储空间后重试', 'Can\'t open the local catalog. Check available storage and try again.')}</Notice>;
  if (!snapshot?.apps) return <Loading>{t('正在读取本地目录…', 'Loading the local catalog…')}</Loading>;
  if (offline) return <Notice offline retry={retry}>{t('当前离线，显示本地目录', 'Offline. Showing the local catalog.')}</Notice>;
  if (refresh === 'failed') return <Notice retry={retry}>{t('刷新失败，显示本地目录', 'Refresh failed. Showing the local catalog.')}</Notice>;
  return home ? <p className="sr-only" role="status">
    {refresh === 'pending' ? t('正在刷新', 'Refreshing') : refresh === 'synced' ? t('已同步', 'Synced') : t('本地目录', 'Local catalog')}
  </p> : null;
}

function Featured({ apps, open, online }: { apps: CatalogRow[]; open: OpenApp; online: boolean }) {
  const [hero, ...others] = apps;
  const satellites = [[79, 27], [20, 27], [83, 74], [21, 77]];
  return <>
    <button className="hero-banner" onClick={() => open(hero)} aria-label={t(`查看 ${hero.name} 详情`, `View details for ${hero.name}`)}>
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
        <span className="hero-desc">{description(hero)}</span>
        <span className="hero-link">{shared('installed', 'open_app_detail')}<ChevronRight size={16} aria-hidden="true" /></span>
      </span>
    </button>
    {!!others.length && <AppList apps={others} open={open} online={online} featured />}
  </>;
}

export function HomePage({ startup, recent, open, discover }: {
  startup: Startup; recent: Recent; open: OpenApp; discover: () => void;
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
  const platform = snapshot?.capabilities?.platform;
  const label = platform && platformLabel(platform);
  return <>
    <PageHeader title={featured ? shared('items', 'home') : !label ? t('首页', 'Home') : t(`${label} 应用`, `${label} apps`)} actions={preview && !readFailed && !offline && refresh !== 'failed' && (
      <button className="btn-fluent btn-icon-only btn-ghost" aria-label={t('刷新目录', 'Refresh catalog')}
        aria-busy={busy} disabled={busy} onClick={retry}>
        <RefreshCw className={busy ? 'icon-spin' : undefined} aria-hidden="true" />
      </button>
    )} />
    <CatalogStatus startup={startup} home />
    {failure && <Notice retry={() => setAttempt(value => value + 1)}>{t('精选加载失败，保留本地内容', 'Can\'t load featured apps. Showing local content.')}</Notice>}
    {apps && (featured
      ? <Featured apps={apps} open={open} online={!offline} />
      : apps.length
        ? <AppList apps={apps} open={open} online={!offline} />
        : <p>{label ? t(`本地目录中暂无 ${label} 应用`, `No ${label} apps in the local catalog`) : t('本地目录暂无应用', 'No apps in the local catalog')}</p>)}
    {recent.failed === 'read' && <Notice retry={recent.reload} subject={shared('featured', 'recent')}>
      {t('未能读取最近浏览', 'Couldn\'t load recent views')}</Notice>}
    {!!recent.apps.length && <section aria-label={shared('featured', 'recent')}>
      <div className="section-heading">
        <h3>{shared('featured', 'recent')}</h3>
        <button className="btn-fluent btn-ghost" onClick={recent.clear}>{shared('featured', 'clear_recent')}</button>
      </div>
      {recent.failed === 'clear' && <Notice>{t('未能清空浏览记录，请重试', 'Couldn\'t clear the recent views. Try again.')}</Notice>}
      <AppList apps={recent.apps} open={open} online={!offline} />
    </section>}
    {page && <>
      <h3>{shared('latest', 'filter_released')}</h3>
      {page.recent.length
        ? <AppList apps={page.recent} open={open} online={!offline} recent />
        : <p className="caption">{t('近七天暂无应用发布新版本', 'No releases in the past seven days')}</p>}
      <button className="btn-fluent btn-fill more" onClick={discover}>{t('浏览全部应用', 'Browse all apps')}<ChevronRight aria-hidden="true" /></button>
    </>}
  </>;
}
