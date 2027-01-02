import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { ArrowLeft, ChevronRight, Compass, Download, House, Info, Search, Settings, Smartphone, UserRound, X } from 'lucide-react';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import { CountBadge } from '../../tauri/src/components/CountBadge';
import logo from '../../../assets/brand/app-icon-small.svg';
import { bare, isPublic } from './catalog';
import type { CatalogRow } from './commands';
import { useStartup } from './useStartup';
import { useFavorites } from './useFavorites';
import { useDownloads } from './useDownloads';
import { useExports } from './useExports';
import { useRecent } from './useRecent';
import { Platform } from './project';
import { DownloadPage } from './Downloads';
import { Installs, useInstalls, type InstallTarget } from './useInstalls';
import { InstallDialog, InstallNotices, InstallSupportError } from './Installs';
import { InstalledApps, ManagementDialog, type ManagementTarget } from './InstalledApps';
import { AppList, Dialog, Loading, Notice } from './components';
import { Revision } from './revision';
import { HomePage } from './HomePage';
import { DiscoverPage, type DiscoverState, type Filter } from './DiscoverPage';
import { DetailPage } from './DetailPage';
import { shared, t } from './i18n';
import { SettingsPage } from './SettingsPage';
import { useAppearance, type AppearanceKey } from './appearance';
import { Account, useAccountEpoch, useAccountSession, type Purpose } from './useAccount';
import { AccountDialog, AccountEntry } from './Account';

const tabs = [
  { id: 'home', name: () => t('首页', 'Home'), Icon: House },
  { id: 'discover', name: () => t('发现', 'Discover'), Icon: Compass },
  { id: 'mine', name: () => t('我的', 'Me'), Icon: UserRound },
] as const;

type Tab = typeof tabs[number]['id'];
interface Route {
  tab: Tab;
  discover?: DiscoverState;
  suspendedSearch?: DiscoverState;
  search?: boolean;
  device?: boolean;
  settings?: boolean;
  choice?: AppearanceKey;
  downloads?: boolean;
  app?: CatalogRow;
  /** Account generation that read `app`. */
  reader?: number;
  /** Where the detail page was left for another project. */
  scroll?: number;
  /** README language chosen on this page. */
  readme?: string;
  overlay?: 'help' | 'install' | 'manage' | 'account' | 'image' | Filter;
  purpose?: Purpose;
  install?: InstallTarget;
  management?: ManagementTarget;
}

function currentRoute(): Route {
  const saved = history.state;
  return tabs.some(tab => tab.id === saved?.tab) ? saved : { tab: 'home' };
}

function Device({ device, retryDevice }: ReturnType<typeof useStartup>) {
  return <>
    <PageHeader title={t('设备信息', 'Device info')} />
    {device ? (
      <dl>
        <div><dt>{t('Android 版本', 'Android version')}</dt><dd>{device.system_version}</dd></div>
        <div><dt>{t('支持的 ABI', 'Supported ABIs')}</dt><dd>{device.abis.join(t('、', ', ')) || t('未知', 'Unknown')}</dd></div>
      </dl>
    ) : device === null
      ? <Notice retry={retryDevice}>{t('无法读取设备信息，仍可浏览本地目录', 'Can\'t read device info. You can still browse the local catalog.')}</Notice>
      : <Loading>{t('正在读取设备信息…', 'Loading device info…')}</Loading>}
  </>;
}

export function App() {
  const startup = useStartup();
  const capabilities = startup.snapshot?.capabilities;
  const canDownload = capabilities?.apk_download === true;
  const appearance = useAppearance(startup.snapshot?.appearance, !!capabilities?.system_theme);
  const downloads = useDownloads(canDownload);
  const exports = useExports(capabilities?.export_files === true);
  const [route, setRoute] = useState(currentRoute);
  const { tab, device, overlay } = route;
  const [visitedSettings, setVisitedSettings] = useState(!!route.settings);
  const modal = !!(overlay || route.choice);
  const account = useAccountSession(startup, overlay === 'account', purpose => {
    if (!history.state?.overlay && !history.state?.choice) push({ ...route, overlay: 'account', purpose });
  });
  const generation = account.snapshot?.generation;
  const epoch = useAccountEpoch(generation);
  const favorites = useFavorites(startup.snapshot, epoch);
  const recent = useRecent(startup.snapshot, epoch);
  // Files that only this account could prove to exist leave with it.
  const reloadExports = exports.reload;
  useEffect(() => { if (epoch) reloadExports(); }, [epoch, reloadExports]);
  // A detail page outlives sign-out in the history. Another account only gets the coordinates.
  const app = useMemo(() => route.app && route.reader !== undefined && generation !== undefined
    && route.reader !== generation ? bare(route.app) : route.app, [route.app, route.reader, generation]);
  useLayoutEffect(() => {
    if (!app || generation === undefined || route.reader === generation) return;
    const next = { ...route, app, reader: generation };
    history.replaceState(next, '');
    setRoute(next);
  }, [app, generation, route]);
  const installs = useInstalls(capabilities, downloads, startup.reload, install => {
    if (!history.state?.overlay && !history.state?.choice) push({ ...route, overlay: 'install', install });
  });
  const unavailable = !startup.snapshot && !startup.readFailed
    ? <Loading>{t('正在读取设备能力…', 'Checking availability…')}</Loading>
    : !capabilities || capabilities.install === 'failed'
      ? <Notice retry={startup.reload}>{t('无法读取设备能力，请重试。', 'Could not check availability. Try again.')}</Notice>
      : <Notice>{t('当前版本不支持此操作。', 'This action is unavailable in this version.')}</Notice>;
  const blocked = (overlay === 'install' && !(canDownload && installs.canQuery && installs.canInstall && route.install))
    || (overlay === 'manage' && !(installs.canQuery && route.management));
  const target = downloads.tasks?.find(task => task.attempt_id === route.install?.attemptId);
  const subpage = !!(device || app || route.downloads || route.settings);
  const [discovered, setDiscovered] = useState(tab === 'discover' || !!route.discover);
  const readDiscover = useRef<() => DiscoverState>(null);
  const searchButton = useRef<HTMLButtonElement>(null);
  const mineAfterSearch = useRef<DiscoverState | undefined>(undefined);
  const previous = useRef<HTMLElement>(null);
  const detail = useRef<HTMLElement>(null);
  const taskTrigger = useRef<HTMLElement>(null);
  // An explicit update opens a live release. A restored route reads local data only.
  const refreshApp = useRef<string>(undefined);
  useLayoutEffect(() => { refreshApp.current = undefined; }, [app?.id]);

  useEffect(() => {
    function restore() {
      let next = currentRoute();
      if (mineAfterSearch.current) {
        if (next.tab === 'discover' && !next.search) {
          next = { tab: 'mine', discover: next.discover, suspendedSearch: mineAfterSearch.current };
          history.replaceState(next, '');
        }
        mineAfterSearch.current = undefined;
      }
      if (next.tab === 'discover') setDiscovered(true);
      setRoute(next);
    }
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
    next = { search: route.search, discover: route.discover, suspendedSearch: route.suspendedSearch, ...next };
    if (tab === 'discover' && !subpage && capabilities && readDiscover.current) {
      // A WebView reload may rebuild either the list or the page covering it.
      const discover = readDiscover.current();
      history.replaceState({ ...route, discover }, '');
      next = { ...next, discover };
    }
    if (!subpage && !next.overlay && (next.device || next.app || next.downloads || next.settings) && document.activeElement instanceof HTMLElement) {
      previous.current = document.activeElement;
    }
    history.pushState(next, '');
    setRoute(next);
  }

  function navigate(next: Tab) {
    if (next === tab || mineAfterSearch.current) return;
    if (next === 'discover') setDiscovered(true);
    // Search has its own history entry so Back can restore the list it covered.
    if (next === 'home') history.go(route.search ? -2 : -1);
    else if (next === 'mine' && route.search) {
      // Collapse search first so both secondary tabs share one Back step.
      mineAfterSearch.current = readDiscover.current?.() ?? route.discover;
      history.back();
    } else if (next === 'discover' && route.suspendedSearch) {
      history.replaceState({ tab: next, discover: route.discover }, '');
      const search = { tab: next, search: true, discover: route.suspendedSearch };
      history.pushState(search, '');
      setRoute(search);
    } else if (tab === 'home') push({ tab: next });
    else {
      const target = {
        tab: next, search: route.search,
        discover: tab === 'discover' && capabilities ? readDiscover.current?.() : route.discover,
      };
      history.replaceState(target, '');
      setRoute(target);
    }
  }

  function open(next: CatalogRow) {
    if (app) history.replaceState({ ...route, scroll: detail.current?.scrollTop }, '');
    recent.record(next.id);
    push({ tab, downloads: route.downloads, app: next, reader: generation });
  }
  function setReadmeLanguage(readme: string) {
    const next = { ...route, readme };
    history.replaceState(next, '');
    setRoute(next);
  }
  const manage = (management: ManagementTarget) => push({ ...route, overlay: 'manage', management });
  const topic = device && capabilities?.device ? t('设备信息说明', 'About device info') : route.downloads && canDownload && !app ? t('下载说明', 'About downloads') : t('数据来源', 'Data sources');
  function renderSubpage() {
    if (device) return capabilities?.device ? <Device {...startup} /> : unavailable;
    if (startup.readFailed && !startup.snapshot) return <Notice retry={startup.retry}>{t('无法打开本地目录', 'Can\'t open the local catalog')}</Notice>;
    if (!app) return null;
    return <DetailPage key={app.id + (isPublic(app) ? '' : ':' + epoch)} app={app} favorites={favorites} downloads={canDownload ? downloads : undefined} exports={exports}
      open={open} scroll={route.scroll} readmeLanguage={route.readme} setReadmeLanguage={setReadmeLanguage}
      previewing={overlay === 'image'} preview={() => push({ ...route, overlay: 'image' })}
      manage={manage} refreshOnOpen={refreshApp.current === app.id}
      automatic={tab !== 'mine'} offline={startup.offline}
      revision={startup.snapshot && [startup.catalogRevision, startup.snapshot.generation, epoch].join(':')} />;
  }
  function openTaskDetail(id: string) {
    if (document.activeElement instanceof HTMLElement) taskTrigger.current = document.activeElement;
    const row = startup.snapshot?.apps?.find(item => item.id === id);
    // The startup preview is paged. Load other projects by their source ID.
    const name = downloads.tasks?.find(task => task.app_id === id)?.app_name || id;
    recent.record(id);
    push({ tab, downloads: true, app: row ?? { id, name, description: '', source: 'unknown' }, reader: generation });
  }
  return (
    <Revision value={startup.catalogRevision + '.' + epoch}><Platform value={capabilities}><Installs value={installs}><Account value={account}>
      <div className="app-window">
        <InstallNotices accountOpen={overlay === 'account'} key={appearance.display?.language.value} />
        <header className="brand-bar" inert={modal}>
          {subpage ? (
            <button className="btn-fluent btn-ghost btn-icon-only" aria-label={t('返回', 'Back')} onClick={() => history.back()}>
              <ArrowLeft aria-hidden="true" />
            </button>
          ) : <h1><img src={logo} width="24" height="24" alt="" />YeZi</h1>}
          {!subpage && tab === 'discover' && capabilities && (
            <button ref={searchButton} className="btn-fluent btn-ghost btn-icon-only" aria-expanded={!!route.search}
              aria-label={route.search ? t('退出搜索', 'Close search') : t('搜索应用', 'Search apps')}
              onClick={route.search ? () => history.back() : () => push({ tab, search: true })}>
              {route.search ? <X aria-hidden="true" /> : <Search aria-hidden="true" />}
            </button>
          )}
          {!subpage && capabilities?.device && (
            <button className="btn-fluent btn-ghost btn-icon-only" aria-label={t('设备', 'Device')} onClick={() => push({ tab, device: true })}>
              <Smartphone aria-hidden="true" />
            </button>
          )}
          {!route.settings && <button className="btn-fluent btn-ghost btn-icon-only" aria-haspopup="dialog" aria-label={topic}
            onClick={() => push({ ...route, overlay: 'help' })}>
            <Info aria-hidden="true" />
          </button>}
        </header>
        <main aria-label={t('首页', 'Home')} inert={!!overlay} hidden={subpage || tab !== 'home'}>
          {tab === 'home' && <HomePage startup={startup} recent={recent} open={open} discover={() => navigate('discover')} />}
        </main>
        {discovered && (
          <DiscoverPage ref={readDiscover} initial={route.suspendedSearch ?? route.discover} platform={capabilities?.platform} account={epoch}
            searching={!!(route.search || route.suspendedSearch)} searchButton={searchButton} startup={startup} open={open}
            hidden={subpage || tab !== 'discover'} overlay={overlay} showFilter={overlay => push({ tab, overlay })} />
        )}
        <main aria-label={t('我的', 'Me')} inert={!!overlay} hidden={subpage || tab !== 'mine'}>
          <PageHeader title={t('我的', 'Me')} />
          <AccountEntry />
          {canDownload && <button className="btn-fluent btn-ghost option download-link" onClick={() => push({ tab, downloads: true })}>
            <Download aria-hidden="true" />
            <span className="count-label">{t('下载任务', 'Downloads')}
              {downloads.tasks && !downloads.readFailed && <CountBadge value={downloads.tasks.length} hideZero />}
            </span>
            <ChevronRight aria-hidden="true" />
          </button>}
          <button className="btn-fluent btn-ghost option download-link" onClick={() => {
            setVisitedSettings(true);
            push({ tab, settings: true });
          }}>
            <Settings aria-hidden="true" />{shared('items', 'settings')}
            <ChevronRight aria-hidden="true" />
          </button>
          {!subpage && <InstallSupportError />}
          {installs.canQuery && <InstalledApps apps={startup.snapshot?.apps} open={open} manage={manage} offline={startup.offline}
            update={app => { refreshApp.current = app.id; open(app); }} />}
          <h3>{t('本地收藏', 'Local favorites')}{favorites.apps && <CountBadge value={favorites.apps.length} />}</h3>
          {tab === 'mine' && startup.readFailed && !startup.snapshot && <Notice retry={startup.retry}>{t('无法打开本地目录', 'Can\'t open the local catalog')}</Notice>}
          {favorites.readFailed && <Notice retry={favorites.retry}>{t('无法读取收藏', 'Can\'t load favorites')}</Notice>}
          {favorites.apps ? (favorites.apps.length
            ? <AppList apps={favorites.apps} open={open} online={false} />
            : <p className="empty">{t('还没有收藏，在应用详情中点击「收藏」即可添加。', 'No favorites yet. Tap Favorite on an app\'s details page to add it here.')}</p>)
            : !favorites.readFailed && !startup.readFailed && <Loading>{t('正在读取收藏…', 'Loading favorites…')}</Loading>}
        </main>
        {(visitedSettings || route.settings) && (
          <main ref={route.settings ? detail : undefined} inert={modal} hidden={!route.settings}
            tabIndex={-1} aria-label={shared('items', 'settings')} className="subpage settings-view mobile-settings">
            {startup.snapshot ? <SettingsPage startup={startup} appearance={appearance} choice={route.choice}
              choose={choice => push({ ...route, choice })} />
              : startup.readFailed
                ? <Notice retry={startup.retry}>{t('无法读取设置', 'Could not load settings')}</Notice>
                : <Loading>{t('正在读取设置…', 'Loading settings…')}</Loading>}
          </main>
        )}
        {route.downloads && (
          <main ref={!app ? detail : undefined} inert={!!overlay || !!app} hidden={!!app}
            tabIndex={-1} aria-label={t('下载任务', 'Downloads')} className="subpage">
            {startup.readFailed && !startup.snapshot
              ? <Notice retry={startup.retry}>{t('无法打开本地目录', 'Can\'t open the local catalog')}</Notice>
              : !canDownload ? unavailable : <DownloadPage downloads={downloads} openDetail={openTaskDetail} />}
          </main>
        )}
        {(app || device) && (
          <main key={app?.id ?? 'device'} ref={detail} inert={!!overlay} tabIndex={-1}
            aria-label={app?.name || t('设备信息', 'Device info')} className="subpage">
            {renderSubpage()}
          </main>
        )}
        {!subpage && (
          <nav aria-label={t('主导航', 'Main navigation')} inert={!!overlay}>
            {tabs.map(({ id, Icon, name }) => (
              <button key={id} className="btn-fluent btn-ghost" aria-current={tab === id ? 'page' : undefined}
                onClick={() => navigate(id)}>
                <Icon aria-hidden="true" />{name()}
              </button>
            ))}
          </nav>
        )}
        {overlay === 'account' && <AccountDialog purpose={route.purpose ?? 'account'} />}
        {blocked && <Dialog title={startup.snapshot ? t('操作不可用', 'Action unavailable') : t('检查中', 'Checking')}>{unavailable}</Dialog>}
        {!blocked && overlay === 'manage' && route.management && <ManagementDialog target={route.management} />}
        {!blocked && overlay === 'install' && route.install && (
          <InstallDialog target={route.install} downloads={downloads}
            name={app && app.id === target?.app_id ? app.name : startup.snapshot?.apps?.find(item => item.id === target?.app_id)?.name} />
        )}
        {overlay === 'help' && (
          <Dialog title={topic}>
            {device && capabilities?.device ? (
              <p>{t('系统版本和支持的处理器架构（ABI）由 Android 提供。架构按系统偏好排序，读取失败不影响浏览。', 'Android reports the system version and supported processor architectures (ABIs) in order of preference. You can still browse if this information is unavailable.')}</p>
            ) : route.downloads && canDownload && !app ? (
              <p>{t('每个项目显示最近一次下载。文件保存在叶子的私有目录。核验会核对官方摘要、包名和设备要求。签名证书仅供核对，下载后不会自动安装。', 'Each project shows its latest download. YeZi stores files in its private folder and checks the official checksum, package name and device requirements. You can inspect the signing certificate. Installation always requires confirmation.')}</p>
            ) : (
              <p>{t('首页按当前设备平台展示收录的应用。目录随包提供，联网同步后保存在本机。详情中的版本和说明来自有效发布仓，收藏按源码仓保存在本机。', 'Home shows apps for your platform from the curated catalog. YeZi includes an offline copy and saves updates on this device. The release repository provides versions and release notes. Favorites are saved locally by source repository.')}</p>
            )}
          </Dialog>
        )}
      </div>
    </Account></Installs></Platform></Revision>
  );
}
