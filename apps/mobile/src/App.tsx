import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ArrowLeft, ChevronRight, Compass, Download, House, Info, Smartphone, UserRound } from 'lucide-react';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import { CountBadge } from '../../tauri/src/components/CountBadge';
import logo from '../../../assets/brand/app-icon-small.svg';
import type { CatalogRow } from './commands';
import { useStartup } from './useStartup';
import { useFavorites } from './useFavorites';
import { useDownloads } from './useDownloads';
import { DownloadPage } from './Downloads';
import { Installs, useInstalls, type InstallTarget } from './useInstalls';
import { InstallDialog, InstallNotices } from './Installs';
import { InstalledApps, ManagementDialog, type ManagementTarget } from './InstalledApps';
import { AppList, Dialog, IconRevision, Loading, Notice } from './components';
import { HomePage } from './HomePage';
import { DiscoverPage, type DiscoverState, type Filter } from './DiscoverPage';
import { DetailPage } from './DetailPage';

const tabs = [
  { id: 'home', name: '首页', Icon: House },
  { id: 'discover', name: '发现', Icon: Compass },
  { id: 'mine', name: '我的', Icon: UserRound },
] as const;

type Tab = typeof tabs[number]['id'];
interface Route {
  tab: Tab;
  discover?: DiscoverState;
  device?: boolean;
  downloads?: boolean;
  app?: CatalogRow;
  overlay?: 'help' | 'install' | 'manage' | Filter;
  install?: InstallTarget;
  management?: ManagementTarget;
}

function currentRoute(): Route {
  const saved = history.state;
  return tabs.some(tab => tab.id === saved?.tab) ? saved : { tab: 'home' };
}

function Device({ device, retryDevice }: ReturnType<typeof useStartup>) {
  return <>
    <PageHeader title="设备信息" />
    {device ? (
      <dl>
        <div><dt>Android 版本</dt><dd>{device.system_version}</dd></div>
        <div><dt>支持的 ABI</dt><dd>{device.abis.join('、') || '未知'}</dd></div>
      </dl>
    ) : device === null
      ? <Notice retry={retryDevice}>无法读取设备信息，仍可浏览本地目录</Notice>
      : <Loading>正在读取设备信息…</Loading>}
  </>;
}

export function App() {
  const startup = useStartup();
  const favorites = useFavorites(startup.snapshot);
  const downloads = useDownloads(!!startup.snapshot);
  const [route, setRoute] = useState(currentRoute);
  const { tab, device, app, overlay } = route;
  const installs = useInstalls(!!startup.snapshot, downloads, install => {
    if (!history.state?.overlay) push({ ...route, overlay: 'install', install });
  });
  const target = downloads.tasks?.find(task => task.attempt_id === route.install?.attemptId);
  const subpage = !!(device || app || route.downloads);
  const [discovered, setDiscovered] = useState(tab === 'discover');
  const readDiscover = useRef<() => DiscoverState>(null);
  const previous = useRef<HTMLElement>(null);
  const detail = useRef<HTMLElement>(null);
  const taskTrigger = useRef<HTMLElement>(null);
  // An explicit update opens a live release. A restored route reads local data only.
  const refreshApp = useRef<string>(undefined);
  useLayoutEffect(() => { refreshApp.current = undefined; }, [app?.id]);

  useEffect(() => {
    function restore() { setRoute(currentRoute()); }
    window.addEventListener('popstate', restore);
    return () => window.removeEventListener('popstate', restore);
  }, []);

  useLayoutEffect(() => {
    if (!app && route.downloads && taskTrigger.current?.isConnected) {
      taskTrigger.current.focus({ preventScroll: true });
      taskTrigger.current = null;
    } else if (subpage) detail.current?.focus({ preventScroll: true });
    else if (previous.current) {
      previous.current.focus({ preventScroll: true });
      previous.current = null;
    }
  }, [subpage, app?.id, route.downloads]);

  function push(next: Route) {
    if (tab === 'discover' && !subpage && readDiscover.current) {
      // A WebView reload may rebuild either the list or the page covering it.
      const discover = readDiscover.current();
      history.replaceState({ ...route, discover }, '');
      next = { ...next, discover };
    }
    if (!subpage && !next.overlay && (next.device || next.app || next.downloads) && document.activeElement instanceof HTMLElement) {
      previous.current = document.activeElement;
    }
    history.pushState(next, '');
    setRoute(next);
  }

  function navigate(next: Tab) {
    if (next === tab) return;
    if (next === 'discover') setDiscovered(true);
    // Secondary tabs share one history entry. Back from either returns home.
    if (next === 'home') history.back();
    else if (tab === 'home') push({ tab: next });
    else {
      history.replaceState({ tab: next }, '');
      setRoute({ tab: next });
    }
  }

  const open = (app: CatalogRow) => push({ tab, app });
  const manage = (management: ManagementTarget) => push({ ...route, overlay: 'manage', management });
  const topic = device ? '设备信息说明' : route.downloads && !app ? '下载说明' : '数据来源';
  function renderSubpage() {
    if (device) return <Device {...startup} />;
    if (startup.readFailed && !startup.snapshot) return <Notice retry={startup.retry}>无法打开本地目录</Notice>;
    if (!app) return null;
    return <DetailPage key={app.id} app={app} favorites={favorites} downloads={downloads}
      manage={manage} refreshOnOpen={refreshApp.current === app.id}
      automatic={tab !== 'mine'} offline={startup.offline}
      revision={startup.snapshot && startup.catalogRevision + ':' + startup.snapshot.generation} />;
  }
  function openTaskDetail(id: string) {
    if (document.activeElement instanceof HTMLElement) taskTrigger.current = document.activeElement;
    const row = startup.snapshot?.apps?.find(item => item.id === id);
    // The startup preview is paged. Load other projects by their source ID.
    const name = downloads.tasks?.find(task => task.app_id === id)?.app_name || id;
    push({ tab, downloads: true, app: row ?? { id, name, description: '', source: 'unknown' } });
  }
  return (
    <IconRevision value={startup.catalogRevision}><Installs value={installs}>
      <div className="app-window">
        <InstallNotices />
        <header className="brand-bar" inert={!!overlay}>
          {subpage ? (
            <button className="btn-fluent btn-ghost btn-icon-only" aria-label="返回" onClick={() => history.back()}>
              <ArrowLeft aria-hidden="true" />
            </button>
          ) : <h1><img src={logo} width="24" height="24" alt="" />YeZi</h1>}
          {!subpage && (
            <button className="btn-fluent btn-ghost btn-icon-only" aria-label="设备" onClick={() => push({ tab, device: true })}>
              <Smartphone aria-hidden="true" />
            </button>
          )}
          <button className="btn-fluent btn-ghost btn-icon-only" aria-haspopup="dialog" aria-label={topic}
            onClick={() => push({ ...route, overlay: 'help' })}>
            <Info aria-hidden="true" />
          </button>
        </header>
        <main aria-label="首页" inert={!!overlay} hidden={subpage || tab !== 'home'}>
          {tab === 'home' && <HomePage startup={startup} open={open} discover={() => navigate('discover')} />}
        </main>
        {discovered && (
          <DiscoverPage ref={readDiscover} initial={route.discover} startup={startup} open={open}
            hidden={subpage || tab !== 'discover'} overlay={overlay} showFilter={overlay => push({ tab, overlay })} />
        )}
        <main aria-label="我的" inert={!!overlay} hidden={subpage || tab !== 'mine'}>
          <PageHeader title="我的" />
          <button className="btn-fluent btn-ghost option download-link" onClick={() => push({ tab, downloads: true })}>
            <Download aria-hidden="true" />
            <span className="count-label">下载任务
              {downloads.tasks && !downloads.readFailed && <CountBadge value={downloads.tasks.length} hideZero />}
            </span>
            <ChevronRight aria-hidden="true" />
          </button>
          <InstalledApps apps={startup.snapshot?.apps} open={open} manage={manage} offline={startup.offline}
            update={app => { refreshApp.current = app.id; open(app); }} />
          <h3>本地收藏{favorites.apps && <CountBadge value={favorites.apps.length} />}</h3>
          {tab === 'mine' && startup.readFailed && !startup.snapshot && <Notice retry={startup.retry}>无法打开本地目录</Notice>}
          {favorites.readFailed && <Notice retry={favorites.retry}>无法读取收藏</Notice>}
          {favorites.apps ? (favorites.apps.length
            ? <AppList apps={favorites.apps} open={open} online={false} />
            : <p className="empty">还没有收藏，在应用详情中点击「收藏」即可添加。</p>)
            : !favorites.readFailed && !startup.readFailed && <Loading>正在读取收藏…</Loading>}
        </main>
        {route.downloads && (
          <main ref={!app ? detail : undefined} inert={!!overlay || !!app} hidden={!!app}
            tabIndex={-1} aria-label="下载任务" className="subpage">
            {startup.readFailed && !startup.snapshot
              ? <Notice retry={startup.retry}>无法打开本地目录</Notice>
              : <DownloadPage downloads={downloads} openDetail={openTaskDetail} />}
          </main>
        )}
        {(app || device) && (
          <main ref={detail} inert={!!overlay} tabIndex={-1}
            aria-label={app?.name || '设备信息'} className="subpage">
            {renderSubpage()}
          </main>
        )}
        {!subpage && (
          <nav aria-label="主导航" inert={!!overlay}>
            {tabs.map(({ id, Icon, name }) => (
              <button key={id} className="btn-fluent btn-ghost" aria-current={tab === id ? 'page' : undefined}
                onClick={() => navigate(id)}>
                <Icon aria-hidden="true" />{name}
              </button>
            ))}
          </nav>
        )}
        {overlay === 'manage' && route.management && <ManagementDialog target={route.management} />}
        {overlay === 'install' && route.install && (
          <InstallDialog target={route.install} downloads={downloads}
            name={app && app.id === target?.app_id ? app.name : startup.snapshot?.apps?.find(item => item.id === target?.app_id)?.name} />
        )}
        {overlay === 'help' && (
          <Dialog title={topic}>
            {device ? (
              <p>系统版本和支持的处理器架构（ABI）由 Android 提供。架构按系统偏好排序，读取失败不影响浏览。</p>
            ) : route.downloads && !app ? (
              <p>每个项目显示最近一次下载。文件保存在叶子的私有目录。核验会核对官方摘要、包名和设备要求。签名证书仅供核对，下载后不会自动安装。</p>
            ) : (
              <p>首页展示精选收录库中的 Android 应用。目录随包提供，联网同步后保存在本机。详情中的版本和说明来自有效发布仓，收藏按源码仓保存在本机。</p>
            )}
          </Dialog>
        )}
      </div>
    </Installs></IconRevision>
  );
}
