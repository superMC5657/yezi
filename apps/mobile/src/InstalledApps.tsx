import { useContext, useId, useLayoutEffect, useRef, useState } from 'react';
import { Ellipsis, Link2, LoaderCircle, Lock, MinusCircle, Play, RotateCcw, Trash2 } from 'lucide-react';
import { CountBadge } from '../../tauri/src/components/CountBadge';
import { notifyToast } from '../../tauri/src/useToasts';
import { CMD, tauriInvoke, type CatalogRow } from './commands';
import { AppIcon, Dialog, Loading, Notice, type OpenApp } from './components';
import { Installs, type ManagedApp, type PackageInfo } from './useInstalls';
import { managementMessage, packageVersion, usePreview } from './management';
import { t, shared } from './i18n';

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

function actionError(reason: unknown) {
  return managementMessage(reason) ?? t('操作未完成，请重新核对。', 'Action incomplete. Check again.');
}

const visibility = {
  restricted: () => t('查询受限，保留上次记录', 'Query restricted. Showing the last record.'),
  removed: () => t('已移除', 'Removed'),
  conflict: () => t('身份不符，保留上次记录', 'Identity mismatch. Showing the last record.'),
  confirmed: () => '',
};

const updateText = {
  found: () => t('发现新版本，待核对', 'New version found. Review required.'),
  failed: () => t('检查失败', 'Check failed'),
  rate_limited: () => t('检查受限', 'Rate limited'),
  no_candidate: () => t('未找到适配的 APK', 'No compatible APK found'),
  current: () => t('未发现新版本', 'No new version found'),
  frozen: () => shared('installed', 'locked'),
  skipped: () => t('已跳过此版本', 'Version skipped'),
  source_changed: () => t('发布仓已变更，待核对', 'Release repository changed. Review required.'),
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
      notifyToast(app.name + ' · ' + (managementMessage(reason) ?? t('无法打开应用。', 'Can\'t open the app.')), 'warning');
      reload();
    } finally {
      setOpening(false);
    }
  }
  return <li className="managed-row">
    <button className="app-card" aria-describedby={description} onClick={() => open(app)} aria-label={t(`查看安装记录 ${app.name} 详情`, `View installation details for ${app.name}`)}>
      <AppIcon app={app} online={false} />
      <span className="app-meta" id={description}>
        <span className="app-name">{visible && result?.status === 'frozen' &&
          <Lock size={14} role="img" aria-label={shared('installed', 'locked')} />}{app.name}</span>
        <span className="summary"><bdi>{packageVersion(row)}</bdi>
          {found && result.version ? <span className="release-version"> → <bdi>{result.version}</bdi></span>
            : <> · <bdi>{packageName}</bdi></>}
        </span>
        {!visible ? <span className="managed-status">{visibility[row.visibility]()}</span> : result &&
          <span className="managed-status">{updateText[result.status]()}
            {['failed', 'rate_limited', 'no_candidate', 'source_changed'].includes(result.status) && result.version &&
              <>{t('，上次为', ', previously')} <bdi>{result.version}</bdi></>}
          </span>}
      </span>
    </button>
    {found || changed ? <button className="btn-fluent btn-fill" aria-describedby={description} disabled={unavailable || blockUpdate} onClick={() => update(app)}>
      {changed ? t('核对', 'Review') : shared('installed', 'update_now')}
    </button>
      : visible && <button className="btn-fluent btn-ghost btn-icon-only" disabled={unavailable || opening}
        onClick={launch} aria-label={t('打开 ', 'Open ') + app.name}>
        {opening ? <LoaderCircle className="icon-spin" aria-hidden="true" /> : <Play aria-hidden="true" />}
      </button>}
    <button className="btn-fluent btn-ghost btn-icon-only" aria-haspopup="dialog" aria-label={t('管理 ', 'Manage ') + app.name}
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
      <h3>{shared('installed', 'title_label')}{snapshot && !readFailed && <CountBadge value={rows.length} />}</h3>
      {(checkable || checking) &&
        <button className="btn-fluent btn-ghost" aria-busy={checking}
          disabled={checking || readFailed || offline} onClick={check}>
          <RotateCcw className={checking ? 'icon-spin' : undefined} aria-hidden="true" />
          {checking ? t('检查中…', 'Checking…') : shared('installed', 'check_updates')}
        </button>}
      {!checkable && !checking && !readFailed && !!rows.length &&
        <button className="btn-fluent btn-ghost" onClick={reload}><RotateCcw aria-hidden="true" />{t('重新核对', 'Check again')}</button>}
    </div>
    {readFailed ? <Notice retry={reload}>{t('无法读取安装记录', 'Can\'t load installation records')}</Notice>
      : offline && checkable ? <Notice offline>{t('当前离线，显示上次检查结果', 'Offline. Showing the last check.')}</Notice>
        : failed && <Notice>{t('检查更新失败，已保留之前的记录。', 'Update check failed. Previous records are still available.')}</Notice>}
    {!readFailed && !failed && unconfirmed.length > 0 && <Notice>
      <span className="count-label"><span>{t('未确认', 'Unconfirmed')}</span><CountBadge value={unconfirmed.length} /></span>
      {limited && t('，请求受限，请稍后重试。', '. Rate limit reached. Try again later.')}
    </Notice>}
    {!rows.length && !readFailed && <p className="empty">{t('安装应用后，或在项目详情中关联已装应用，即可在这里检查更新。', 'Install an app or link an installed app on its project page to check for updates here.')}</p>}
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
    <Link2 aria-hidden="true" />{t('关联已装应用', 'Link installed app')}
  </button>;
}

export function ManagementDialog({ target }: { target: ManagementTarget }) {
  const { snapshot, readFailed, reload, occupied, busy, canUninstall } = useContext(Installs)!;
  const { appId, name, id } = target;
  const row = snapshot?.installed.find(item => item.id === id && item.app_id === appId);
  const { preview, error, retry } = usePreview(!id && snapshot?.enabled ? appId : undefined, previewLink);
  const [failure, setFailure] = useState<{ reason: unknown }>();
  const [decision, setDecision] = useState<'unlink' | 'uninstall'>();
  const [sending, setSending] = useState(false);
  const pending = useRef(false);
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  const title = !id ? t('关联已装应用', 'Link installed app') : decision === 'unlink' ? t('取消关联', 'Unlink') : decision === 'uninstall' ? shared('installed', 'uninstall_tooltip') : t('管理应用', 'Manage app');
  const info = id ? row : preview;
  if (decision === 'uninstall' && !canUninstall) return <Dialog title={title}>
    <Notice>{t('当前无法卸载应用。', 'Uninstall is unavailable.')}</Notice>
  </Dialog>;
  if (readFailed || !snapshot?.enabled || !info || info.app_id !== appId) {
    return <Dialog title={title}>
      {readFailed ? <Notice retry={reload}>{t('无法读取安装记录', 'Can\'t load installation records')}</Notice>
        : error ? <Notice retry={retry}>{error}</Notice>
          : snapshot && (!snapshot.enabled || id || preview) ? <Notice>{t('应用信息已变更，请重新核对。', 'App details have changed. Check again.')}</Notice>
            : <Loading>{t('正在核对设备上的应用…', 'Checking apps on this device…')}</Loading>}
    </Dialog>;
  }
  const disabled = sending || occupied.has(info.package_name) || busy.has(info.package_name);
  const submit = async (action: Action) => {
    if (pending.current) return;
    pending.current = true;
    setSending(true);
    setFailure(undefined);
    try {
      await actOnPackage(info, action);
      if (mounted.current) history.back();
      if (action === 'link' || action === 'unlink') notifyToast(name + (action === 'link' ? t(' 已关联', ' linked') : t(' 已取消关联', ' unlinked')), 'success');
    } catch (reason) {
      if (mounted.current) {
        setFailure({ reason });
        if (action === 'link') retry();
      } else notifyToast(name + ' · ' + actionError(reason), 'warning');
      pending.current = false;
      setSending(false);
    } finally {
      reload();
    }
  };
  const confirmed = row?.visibility === 'confirmed';
  return <Dialog title={title} footer={(!id || decision) && <>
    <button className="btn-fluent btn-secondary" onClick={() => history.back()}>{shared('common', 'cancel')}</button>
    <button className={'btn-fluent ' + (!decision ? 'btn-primary' : decision === 'unlink' ? 'btn-warning btn-tinted' : 'btn-danger')}
      disabled={disabled || (decision === 'uninstall' && !confirmed)} onClick={() => submit(decision ?? 'link')}>
      {!id ? t('确认关联', 'Confirm link') : decision === 'unlink' ? t('确认取消关联', 'Confirm unlink') : t('前往系统卸载', 'Uninstall in Android')}
    </button>
  </>}>
    {!id && <p className="modal-lead">{t('请确认设备上的应用来自这个项目。关联仅保存在本机。', 'Confirm that the installed app comes from this project. The link stays on this device.')}</p>}
    {decision === 'unlink' && <p className="modal-lead">{t('只移除本机的管理记录，应用和收藏会保留。', 'This removes only the local management record. Your app and favorites will stay.')}</p>}
    {decision === 'uninstall' && <p className="modal-lead">{t('请在系统中确认卸载。取消后仍会保留安装记录。', 'Confirm the uninstall in Android. If you cancel, YeZi keeps the installation record.')}</p>}
    {row && !confirmed && <Notice>{visibility[row.visibility]()}</Notice>}
    {failure && <Notice>{actionError(failure.reason)}</Notice>}
    <dl className="modal-kv install-target">
      <dt>{shared('install_confirm', 'app_label')}</dt><dd><bdi>{name}</bdi></dd>
      <dt>{t('源码仓', 'Source repository')}</dt><dd><bdi>{info.app_id}</bdi></dd>
      <dt>{t('发布仓', 'Release repository')}</dt><dd><bdi>{info.release_repo}</bdi></dd>
      <dt>{t('包名', 'Package name')}</dt><dd><bdi>{info.package_name}</bdi></dd>
      <dt>{t('版本', 'Version')}</dt><dd><bdi>{packageVersion(info)}</bdi></dd>
      {row && <><dt>{shared('install_confirm', 'source_label')}</dt><dd>{row.origin === 'manual' ? t('手动关联', 'Linked manually') : t('叶子安装', 'Installed by YeZi')}</dd></>}
      <dt>{t('签名', 'Signature')}<br />SHA-256</dt><dd className="text-mono">{info.signer_sha256.join(t('、', ', '))}</dd>
    </dl>
    {row && !decision && <>
      {confirmed && <>
        <button className="btn-fluent btn-ghost option" disabled={disabled} onClick={() => submit('open')}>
          <Play aria-hidden="true" />{t('打开应用', 'Open app')}
        </button>
        {canUninstall && <button className="btn-fluent btn-ghost option" disabled={disabled} onClick={() => setDecision('uninstall')}>
          <Trash2 aria-hidden="true" />{shared('installed', 'uninstall_tooltip')}
        </button>}
      </>}
      <button className="btn-fluent btn-ghost option" disabled={disabled} onClick={() => setDecision('unlink')}>
        <MinusCircle aria-hidden="true" />{t('取消关联', 'Unlink')}
      </button>
    </>}
  </Dialog>;
}
