import { useEffect, useState } from 'react';
import { CircleAlert, House, Info, LoaderCircle, Package, RefreshCw, Smartphone, WifiOff, X } from 'lucide-react';
import { ModalShell } from '../../tauri/src/components/ModalShell';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import logo from '../../../assets/brand/app-icon-small.svg';
import type { CatalogRow } from './commands';
import { useStartup } from './useStartup';

type Startup = ReturnType<typeof useStartup>;

function AppRow({ app }: { app: CatalogRow }) {
  const clean = app.name.replace(/[^\w\s\u4e00-\u9fa5]/g, '').trim();
  const words = clean.split(/\s+/);
  const parts = words.length > 1 ? words : clean.match(/[A-Z][a-z0-9]*/g);
  const initials = parts && parts.length > 1 ? parts[0][0] + parts[1][0] : clean.slice(0, 2);
  return (
    <li className="app-card">
      <span className="app-icon-frame" aria-hidden="true">
        {initials.toUpperCase() || <Package size={18} strokeWidth={1.5} />}
      </span>
      <div className="app-meta">
        <span className="app-name">{app.name}</span>
        <span className="summary">{app.description || app.id}</span>
      </div>
      {app.source !== 'remote' && <span>{app.source === 'local' ? '本地收录' : '来源未知'}</span>}
    </li>
  );
}

function Catalog({ snapshot, readFailed, refresh, retry }: Startup) {
  const apps = snapshot?.apps;
  const busy = refresh === 'pending';
  const warning = readFailed
    ? (apps ? '未能重新读取本地目录' : '无法打开本地目录，请检查存储空间后重试')
    : refresh === 'offline' ? '当前离线，显示本地目录'
    : refresh === 'failed' ? '刷新失败，显示本地目录' : null;
  return (
    <>
      <PageHeader title="Android 应用" count={apps?.length} actions={apps && !warning && (
        <button className="btn-fluent btn-icon-only btn-ghost" aria-label="刷新目录"
          aria-busy={busy} disabled={busy} onClick={retry}>
          <RefreshCw className={busy ? 'icon-spin' : undefined} aria-hidden="true" />
        </button>
      )} />
      {warning ? (
        <div className="notice" role="alert">
          {refresh === 'offline' ? <WifiOff aria-hidden="true" /> : <CircleAlert aria-hidden="true" />}
          <p>{warning}</p>
          <button className={apps ? 'btn-fluent btn-fill' : 'btn-fluent btn-primary'} onClick={retry}>重试</button>
        </div>
      ) : !apps ? (
        <div className="notice" role="status">
          <LoaderCircle className="icon-spin" aria-hidden="true" />正在读取本地目录…
        </div>
      ) : (
        <p className="caption" role="status">
          精选收录库 · {busy ? '正在刷新' : refresh === 'synced' ? '已同步' : '本地目录'}
        </p>
      )}
      {apps && (apps.length
        ? <ul>{apps.map(app => <AppRow key={app.id} app={app} />)}</ul>
        : <p>本地目录中暂无 Android 应用</p>)}
    </>
  );
}

function Device({ device, retryDevice }: Startup) {
  return (
    <>
      <PageHeader title="设备信息" />
      {device ? (
        <dl>
          <div><dt>Android 版本</dt><dd>{device.system_version}</dd></div>
          <div><dt>支持的 ABI</dt><dd>{device.abis.join('、') || '未知'}</dd></div>
        </dl>
      ) : device === null ? (
        <div className="notice" role="alert">
          <p>无法读取设备信息，仍可浏览本地目录</p>
          <button className="btn-fluent btn-fill" onClick={retryDevice}>重试</button>
        </div>
      ) : <p role="status">正在读取设备信息…</p>}
    </>
  );
}

function currentRoute() {
  return { device: history.state?.device === true, help: history.state?.help === true };
}

export function App() {
  const startup = useStartup();
  const [route, setRoute] = useState(currentRoute);
  useEffect(() => {
    const restore = () => setRoute(currentRoute());
    window.addEventListener('popstate', restore);
    return () => window.removeEventListener('popstate', restore);
  }, []);

  function push(next: typeof route) {
    history.pushState(next, '');
    setRoute(next);
  }

  const { device, help } = route;
  const topic = device ? '设备信息说明' : '数据来源';
  return (
    <div className="app-window">
      <div className="brand-bar">
        <h1><img src={logo} width="24" height="24" alt="" />YeZi</h1>
        <button className="btn-fluent btn-ghost" aria-haspopup="dialog" onClick={() => push({ device, help: true })}>
          <Info aria-hidden="true" />{topic}
        </button>
      </div>
      <main hidden={device}><Catalog {...startup} /></main>
      <main hidden={!device}><Device {...startup} /></main>
      <nav aria-label="主导航">
        <button className="btn-fluent btn-ghost" aria-current={!device ? 'page' : undefined}
          onClick={() => device && history.back()}>
          <House aria-hidden="true" />首页
        </button>
        <button className="btn-fluent btn-ghost" aria-current={device ? 'page' : undefined}
          onClick={() => !device && push({ device: true, help: false })}>
          <Smartphone aria-hidden="true" />设备
        </button>
      </nav>
      {help && (
        <ModalShell size="sm" ariaLabel={topic} onClose={() => history.back()}>
          <header className="modal-header">
            <h2 className="modal-title">{topic}</h2>
            <button className="btn-fluent btn-ghost btn-icon-only" aria-label="关闭" onClick={() => history.back()}>
              <X aria-hidden="true" />
            </button>
          </header>
          <div className="modal-body">
            {device ? (
              <p>系统版本和支持的处理器架构（ABI）由 Android 提供。架构按系统偏好排序，读取失败不影响浏览。</p>
            ) : (
              <p>首页展示精选收录库中的部分 Android 应用。首次打开时使用随包提供的目录，联网同步后保存在本机，离线也能查看。</p>
            )}
          </div>
        </ModalShell>
      )}
    </div>
  );
}
