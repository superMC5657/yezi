import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ArrowLeft, Compass, House, Info, Smartphone, UserRound } from 'lucide-react';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import { CountBadge } from '../../tauri/src/components/CountBadge';
import logo from '../../../assets/brand/app-icon-small.svg';
import type { CatalogRow } from './commands';
import { useStartup } from './useStartup';
import { useFavorites } from './useFavorites';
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
  app?: CatalogRow;
  overlay?: 'help' | Filter;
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
  const [route, setRoute] = useState(currentRoute);
  const { tab, device, app, overlay } = route;
  const subpage = !!(device || app);
  const [discovered, setDiscovered] = useState(tab === 'discover');
  const readDiscover = useRef<() => DiscoverState>(null);
  const previous = useRef<HTMLElement>(null);
  const detail = useRef<HTMLElement>(null);

  useEffect(() => {
    function restore() { setRoute(currentRoute()); }
    window.addEventListener('popstate', restore);
    return () => window.removeEventListener('popstate', restore);
  }, []);

  useLayoutEffect(() => {
    if (subpage) detail.current?.focus({ preventScroll: true });
    else if (previous.current) {
      previous.current.focus({ preventScroll: true });
      previous.current = null;
    }
  }, [subpage]);

  function push(next: Route) {
    if (tab === 'discover' && !subpage && readDiscover.current) {
      // A WebView reload may rebuild either the list or the page covering it.
      const discover = readDiscover.current();
      history.replaceState({ ...route, discover }, '');
      next = { ...next, discover };
    }
    if (!next.overlay && (next.device || next.app) && document.activeElement instanceof HTMLElement) {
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
  const topic = device ? '设备信息说明' : '数据来源';
  return (
    <IconRevision value={startup.catalogRevision}>
      <div className="app-window">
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
          <h3>本地收藏{favorites.apps && <CountBadge value={favorites.apps.length} />}</h3>
          {tab === 'mine' && startup.readFailed && !startup.snapshot && <Notice retry={startup.retry}>无法打开本地目录</Notice>}
          {favorites.readFailed && <Notice retry={favorites.retry}>无法读取收藏</Notice>}
          {favorites.apps ? (favorites.apps.length
            ? <AppList apps={favorites.apps} open={open} online={false} />
            : <p className="empty">还没有收藏，在应用详情中点击「收藏」即可添加。</p>)
            : !favorites.readFailed && !startup.readFailed && <Loading>正在读取收藏…</Loading>}
        </main>
        {subpage ? (
          <main ref={detail} inert={!!overlay} tabIndex={-1} aria-label={app?.name || '设备信息'} className="subpage">
            {app ? startup.readFailed && !startup.snapshot
              ? <Notice retry={startup.retry}>无法打开本地目录</Notice>
              : <DetailPage key={app.id} app={app} favorites={favorites} automatic={tab !== 'mine'}
                  revision={startup.snapshot && startup.catalogRevision + ':' + startup.snapshot.generation}
                  offline={startup.offline} />
              : <Device {...startup} />}
          </main>
        ) : (
          <nav aria-label="主导航" inert={!!overlay}>
            {tabs.map(({ id, Icon, name }) => (
              <button key={id} className="btn-fluent btn-ghost" aria-current={tab === id ? 'page' : undefined}
                onClick={() => navigate(id)}>
                <Icon aria-hidden="true" />{name}
              </button>
            ))}
          </nav>
        )}
        {overlay === 'help' && (
          <Dialog title={topic}>
            {device ? (
              <p>系统版本和支持的处理器架构（ABI）由 Android 提供。架构按系统偏好排序，读取失败不影响浏览。</p>
            ) : (
              <p>首页展示精选收录库中的 Android 应用。目录随包提供，联网同步后保存在本机。详情中的版本和说明来自有效发布仓，收藏按源码仓保存在本机。</p>
            )}
          </Dialog>
        )}
      </div>
    </IconRevision>
  );
}
