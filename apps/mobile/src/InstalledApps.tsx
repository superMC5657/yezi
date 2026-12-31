import { useContext, useId, useLayoutEffect, useRef, useState } from 'react';
import { Ellipsis, Link2, LoaderCircle, Lock, MinusCircle, Play, RotateCcw, Trash2 } from 'lucide-react';
import { CountBadge } from '../../tauri/src/components/CountBadge';
import { notifyToast } from '../../tauri/src/useToasts';
import { CMD, tauriInvoke, type CatalogRow } from './commands';
import { AppIcon, Dialog, Loading, Notice, type OpenApp } from './components';
import { Installs, type ManagedApp, type PackageInfo } from './useInstalls';
import { managementMessage, packageVersion, usePreview } from './management';

export interface ManagementTarget {
  appId: string;
  name: string;
  id?: string;
}

type Manage = (target: ManagementTarget) => void;
type Action = 'link' | 'unlink' | 'open' | 'uninstall';

function actOnPackage(row: PackageInfo, action: Action) {
  return tauriInvoke<void>(CMD.manage, null, { request: { appId: row.app_id, id: row.id, action } });
}

function previewLink(appId: string) {
  return tauriInvoke<PackageInfo>(CMD.previewLink, 12_000, { appId });
}

const visibility = {
  restricted: '查询受限，保留上次记录',
  removed: '已移除',
  conflict: '身份不符，保留上次记录',
  confirmed: '',
};

const updateText = {
  found: '发现新版本，待核对',
  failed: '检查失败',
  rate_limited: '检查受限',
  no_candidate: '未找到适配的 APK',
  current: '未发现新版本',
  frozen: '已锁定',
  skipped: '已跳过此版本',
  source_changed: '发布仓已变更，待核对',
};

function AppRow({ app, row, open, update, manage, blockUpdate }: {
  app: CatalogRow; row: ManagedApp; open: OpenApp; update: OpenApp; manage: Manage; blockUpdate: boolean;
}) {
  const { reload, occupied, busy, readFailed } = useContext(Installs)!;
  const description = useId();
  const [opening, setOpening] = useState(false);
  const { update: result, package_name: packageName } = row;
  const visible = row.visibility === 'confirmed';
  const found = visible && result?.status === 'found';
  const changed = visible && result?.status === 'source_changed';
  const unavailable = readFailed || occupied.has(packageName) || busy.has(packageName);
  async function launch() {
    setOpening(true);
    try {
      await actOnPackage(row, 'open');
    } catch (reason) {
      notifyToast(app.name + ' · ' + (managementMessage(reason) ?? '无法打开应用。'), 'warning');
      reload();
    } finally {
      setOpening(false);
    }
  }
  return <li className="managed-row">
    <button className="app-card" aria-describedby={description} onClick={() => open(app)} aria-label={'查看安装记录 ' + app.name + ' 详情'}>
      <AppIcon app={app} online={false} />
      <span className="app-meta" id={description}>
        <span className="app-name">{visible && result?.status === 'frozen' &&
          <Lock size={14} role="img" aria-label="已锁定" />}{app.name}</span>
        <span className="summary"><bdi>{packageVersion(row)}</bdi>
          {found && result.version ? <span className="release-version"> → <bdi>{result.version}</bdi></span>
            : <> · <bdi>{packageName}</bdi></>}
        </span>
        {!visible ? <span className="managed-status">{visibility[row.visibility]}</span> : result &&
          <span className="managed-status">{updateText[result.status]}
            {['failed', 'rate_limited', 'no_candidate', 'source_changed'].includes(result.status) && result.version &&
              <>，上次为 <bdi>{result.version}</bdi></>}
          </span>}
      </span>
    </button>
    {found || changed ? <button className="btn-fluent btn-fill" aria-describedby={description} disabled={unavailable || blockUpdate} onClick={() => update(app)}>
      {changed ? '核对' : '更新'}
    </button>
      : visible && <button className="btn-fluent btn-ghost btn-icon-only" disabled={unavailable || opening}
        onClick={launch} aria-label={'打开 ' + app.name}>
        {opening ? <LoaderCircle className="icon-spin" aria-hidden="true" /> : <Play aria-hidden="true" />}
      </button>}
    <button className="btn-fluent btn-ghost btn-icon-only" aria-haspopup="dialog" aria-label={'管理 ' + app.name}
      onClick={() => manage({ appId: app.id, name: app.name, id: row.id })}><Ellipsis aria-hidden="true" /></button>
  </li>;
}

export function InstalledApps({ apps, open, update, manage, offline }: {
  apps?: CatalogRow[] | null; open: OpenApp; update: OpenApp; manage: Manage; offline: boolean;
}) {
  const { snapshot, readFailed, reload } = useContext(Installs)!;
  const [checking, setChecking] = useState(false);
  const [failed, setFailed] = useState(false);
  const pending = useRef(false);
  if (!snapshot?.enabled && !readFailed) return null;
  async function check() {
    if (pending.current) return;
    pending.current = true;
    setChecking(true);
    setFailed(false);
    try {
      await tauriInvoke<void>(CMD.checkUpdates, null);
    } catch {
      setFailed(true);
    } finally {
      reload();
      pending.current = false;
      setChecking(false);
    }
  }
  const rows = snapshot?.installed ?? [];
  const unconfirmed = rows.filter(row => row.visibility === 'confirmed' &&
    (row.update?.status === 'failed' || row.update?.status === 'rate_limited'));
  const limited = unconfirmed.some(row => row.update?.status === 'rate_limited');
  const checkable = rows.some(row => row.visibility === 'confirmed');
  return <>
    <div className="managed-heading">
      <h3>我的应用{snapshot && !readFailed && <CountBadge value={rows.length} />}</h3>
      {(checkable || checking) &&
        <button className="btn-fluent btn-ghost" aria-busy={checking}
          disabled={checking || readFailed || offline} onClick={check}>
          <RotateCcw className={checking ? 'icon-spin' : undefined} aria-hidden="true" />
          {checking ? '检查中…' : '检查更新'}
        </button>}
      {!checkable && !checking && !readFailed && !!rows.length &&
        <button className="btn-fluent btn-ghost" onClick={reload}><RotateCcw aria-hidden="true" />重新核对</button>}
    </div>
    {readFailed ? <Notice retry={reload}>无法读取安装记录</Notice>
      : offline && checkable ? <Notice offline>当前离线，显示上次检查结果</Notice>
        : failed && <Notice>检查更新失败，已保留之前的记录。</Notice>}
    {!readFailed && !failed && unconfirmed.length > 0 && <Notice>
      <span className="count-label"><span>未确认</span><CountBadge value={unconfirmed.length} /></span>
      {limited && '，请求受限，请稍后重试。'}
    </Notice>}
    {!rows.length && !readFailed && <p className="empty">安装应用后，或在项目详情中关联已装应用，即可在这里检查更新。</p>}
    <ul>{rows.map(row => {
      const app = apps?.find(item => item.id === row.app_id)
        ?? { id: row.app_id, name: row.app_name || row.app_id, source: 'unknown', description: '' };
      return <AppRow key={row.id} app={app} row={row} open={open} update={update} manage={manage}
        blockUpdate={checking || offline} />;
    })}</ul>
  </>;
}

export function LinkButton({ app, manage }: { app: CatalogRow; manage: Manage }) {
  const { snapshot, readFailed } = useContext(Installs)!;
  if (!snapshot?.enabled || snapshot.installed.some(item => item.app_id === app.id)) return null;
  return <button className="btn-fluent btn-ghost" aria-haspopup="dialog" disabled={readFailed}
    onClick={() => manage({ appId: app.id, name: app.name })}>
    <Link2 aria-hidden="true" />关联已装应用
  </button>;
}

export function ManagementDialog({ target }: { target: ManagementTarget }) {
  const { snapshot, readFailed, reload, occupied, busy } = useContext(Installs)!;
  const { appId, name, id } = target;
  const row = snapshot?.installed.find(item => item.id === id && item.app_id === appId);
  const { preview, error, retry } = usePreview(!id && snapshot?.enabled ? appId : undefined, previewLink);
  const [message, setMessage] = useState('');
  const [decision, setDecision] = useState<'unlink' | 'uninstall'>();
  const [sending, setSending] = useState(false);
  const pending = useRef(false);
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  const title = !id ? '关联已装应用' : decision === 'unlink' ? '取消关联' : decision === 'uninstall' ? '卸载应用' : '管理应用';
  const info = id ? row : preview;
  if (readFailed || !snapshot?.enabled || !info || info.app_id !== appId) {
    return <Dialog title={title}>
      {readFailed ? <Notice retry={reload}>无法读取安装记录</Notice>
        : error ? <Notice retry={retry}>{error}</Notice>
          : snapshot && (!snapshot.enabled || id || preview) ? <Notice>应用信息已变更，请重新核对。</Notice>
            : <Loading>正在核对设备上的应用…</Loading>}
    </Dialog>;
  }
  const disabled = sending || occupied.has(info.package_name) || busy.has(info.package_name);
  const submit = async (action: Action) => {
    if (pending.current) return;
    pending.current = true;
    setSending(true);
    setMessage('');
    try {
      await actOnPackage(info, action);
      if (mounted.current) history.back();
      if (action === 'link' || action === 'unlink') notifyToast(name + (action === 'link' ? ' 已关联' : ' 已取消关联'), 'success');
    } catch (reason) {
      const text = managementMessage(reason) ?? '操作未完成，请重新核对。';
      if (mounted.current) {
        setMessage(text);
        if (action === 'link') retry();
      } else notifyToast(name + ' · ' + text, 'warning');
      pending.current = false;
      setSending(false);
    } finally {
      reload();
    }
  };
  const confirmed = row?.visibility === 'confirmed';
  return <Dialog title={title} footer={(!id || decision) && <>
    <button className="btn-fluent btn-secondary" onClick={() => history.back()}>取消</button>
    <button className={'btn-fluent ' + (!decision ? 'btn-primary' : decision === 'unlink' ? 'btn-warning btn-tinted' : 'btn-danger')}
      disabled={disabled || (decision === 'uninstall' && !confirmed)} onClick={() => submit(decision ?? 'link')}>
      {!id ? '确认关联' : decision === 'unlink' ? '确认取消关联' : '前往系统卸载'}
    </button>
  </>}>
    {!id && <p className="modal-lead">请确认设备上的应用来自这个项目。关联仅保存在本机。</p>}
    {decision === 'unlink' && <p className="modal-lead">只移除本机的管理记录，应用和收藏会保留。</p>}
    {decision === 'uninstall' && <p className="modal-lead">请在系统中确认卸载。取消后仍会保留安装记录。</p>}
    {row && !confirmed && <Notice>{visibility[row.visibility]}</Notice>}
    {message && <Notice>{message}</Notice>}
    <dl className="modal-kv install-target">
      <dt>应用</dt><dd><bdi>{name}</bdi></dd>
      <dt>源码仓</dt><dd><bdi>{info.app_id}</bdi></dd>
      <dt>发布仓</dt><dd><bdi>{info.release_repo}</bdi></dd>
      <dt>包名</dt><dd><bdi>{info.package_name}</bdi></dd>
      <dt>版本</dt><dd><bdi>{packageVersion(info)}</bdi></dd>
      {row && <><dt>来源</dt><dd>{row.origin === 'manual' ? '手动关联' : '叶子安装'}</dd></>}
      <dt>签名<br />SHA-256</dt><dd className="text-mono">{info.signer_sha256.join('、')}</dd>
    </dl>
    {row && !decision && <>
      {confirmed && <>
        <button className="btn-fluent btn-ghost option" disabled={disabled} onClick={() => submit('open')}>
          <Play aria-hidden="true" />打开应用
        </button>
        <button className="btn-fluent btn-ghost option" disabled={disabled} onClick={() => setDecision('uninstall')}>
          <Trash2 aria-hidden="true" />卸载应用
        </button>
      </>}
      <button className="btn-fluent btn-ghost option" disabled={disabled} onClick={() => setDecision('unlink')}>
        <MinusCircle aria-hidden="true" />取消关联
      </button>
    </>}
  </Dialog>;
}
