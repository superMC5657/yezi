import { useContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { X, AlertTriangle, CheckCircle2, LoaderCircle, PackageCheck, RefreshCw, Square, SquareCheck } from 'lucide-react';
import { notifyToast, useToasts } from '../../tauri/src/useToasts';
import { NoticeIcon } from '../../tauri/src/components/NoticeIcon';
import { CMD, tauriInvoke } from './commands';
import { Dialog, Loading, Notice } from './components';
import { downloadMessages, packageVersionCode, type Downloads, type DownloadTask } from './useDownloads';
import { Installs, unresolved, type Install, type InstallPreview, type InstallTarget } from './useInstalls';
import { managementMessage, packageVersion, usePreview } from './management';
import { signedInNotice } from './useAccount';
import { t, shared } from './i18n';

const statusText: Record<Install['status'], () => string> = {
  preparing: () => t('正在复核文件并准备安装…', 'Checking files and preparing to install…'),
  submitted: () => t('已提交，等待系统返回安装结果。', 'Submitted. Waiting for the installation result from Android.'),
  pending: () => t('等待你在系统安装页确认或取消。', 'Confirm or cancel the installation in Android.'),
  unknown: () => t('安装结果待确认，暂时无法核对系统记录。', 'Installation unconfirmed. Can\'t check system records yet.'),
  installed: () => t('安装成功，包名与版本已核对。', 'Installed. Package name and version confirmed.'),
  cancelled: () => t('已取消安装。', 'Installation cancelled.'),
  denied: () => t('系统拒绝安装。请检查来源授权或设备政策。', 'Android denied the installation. Check permissions for this source or device policies.'),
  conflict: () => t('安装包与设备上的应用冲突，请核对包名和签名。', 'A conflict with an installed app was found. Check the package name and signature.'),
  no_space: downloadMessages.no_space,
  failed: () => t('安装失败，请检查安装包后重试。', 'Installation failed. Check the APK and try again.'),
  file_changed: downloadMessages.file_changed,
};

function eligible(task: DownloadTask) {
  return (task.status === 'verified' || task.status === 'completed_unverified')
    && task.digest === task.status && !!task.facts && !!task.sha256;
}

export function InstallAction({ task, current, downloads, openDetail }: {
  task: DownloadTask; current: boolean; downloads: Downloads; openDetail?: () => void;
}) {
  const installs = useContext(Installs)!;
  const { snapshot, readFailed, reload } = installs;
  if (!snapshot?.enabled) return null;
  const row = snapshot.installs.find(i => i.attempt_id === task.attempt_id);
  const pending = row && unresolved(row);
  const installed = row?.status === 'installed';
  const changed = row?.status === 'file_changed';
  const occupied = installs.occupied.has(task.package_name);
  const busy = installs.busy.has(task.package_name) || downloads.pending.has(task.app_id) || occupied;
  const disabled = busy || downloads.readFailed || readFailed;
  const Icon = installed && !row.can_redownload ? CheckCircle2 : pending && row.status !== 'unknown' ? LoaderCircle : AlertTriangle;
  const redownload = installed && row.can_redownload;
  const show = installs.canInstall && eligible(task) && current && !pending && (!installed || redownload);
  return <>
    {row && !(changed && task.reason === 'file_changed') && (
      <p className="task-status install-status" role="status">
        <Icon aria-hidden="true" className={Icon === LoaderCircle ? 'icon-spin' : undefined} />
        {redownload ? t('如需再次安装，请重新下载并核验。', 'To install again, download and verify the file again.') : statusText[row.status]()}
      </p>
    )}
    {pending && <button className="btn-fluent btn-fill apk-start" onClick={reload}>
      <RefreshCw aria-hidden="true" />{t('重新查询', 'Check again')}
    </button>}
    {show && occupied && <p role="status">{t('此包已有安装任务，请先核对原任务的结果。', 'An installation is already in progress for this package. Check its result first.')}</p>}
    {show && (changed || redownload) && <button className="btn-fluent btn-fill apk-start" disabled={disabled}
      onClick={() => downloads.start(task.app_id, task.selection_key)}>{t('重新下载', 'Download again')}</button>}
    {show && !changed && !redownload && <button className="btn-fluent btn-primary apk-start" disabled={disabled}
      aria-haspopup="dialog" onClick={() => installs.confirm({
        attemptId: task.attempt_id, previousInstallId: row?.install_id ?? null,
      })}>
      <PackageCheck aria-hidden="true" />{row ? t('重试安装', 'Retry installation') : shared('app', 'install')}
    </button>}
    {show && openDetail && <button className="btn-fluent btn-ghost apk-start" onClick={openDetail}>{shared('installed', 'open_app_detail')}</button>}
  </>;
}

export function InstallSupportError() {
  const { retrySupport } = useContext(Installs)!;
  return retrySupport && <Notice retry={retrySupport}>
    {t('无法确认安装支持，请重试。', 'Could not check installation support. Try again.')}
  </Notice>;
}

export function InstallNotices({ accountOpen = false }: { accountOpen?: boolean }) {
  const { toasts, handleDismissToast, holdToasts } = useToasts();
  const previous = useRef(accountOpen);
  useLayoutEffect(() => {
    if (accountOpen && !previous.current) {
      for (const toast of toasts) {
        if (toast.type === 'success' && toast.text === signedInNotice()) {
          holdToasts(false);
          handleDismissToast(toast.id);
        }
      }
    }
    previous.current = accountOpen;
  }, [accountOpen, toasts, holdToasts, handleDismissToast]);
  return <div className="toast-container" aria-live="polite">
    {toasts.map(({ id, text, type = 'info' }) => (
      <div className="toast-slot" key={id}>
        <div className="toast-slot-content">
          <div className="toast" data-tone={type} onPointerEnter={() => holdToasts(true)}
            onPointerLeave={() => holdToasts(false)}>
            <span className="toast-icon"><NoticeIcon tone={type} size={16} /></span>
            <span className="toast-text">{text}</span>
            <button className="toast-close-btn" aria-label={shared('common', 'close_notice')} onClick={() => {
              holdToasts(false);
              handleDismissToast(id);
            }}><X aria-hidden="true" size={18} /></button>
          </div>
        </div>
      </div>
    ))}
  </div>;
}

function feedback(error: unknown) {
  switch (error) {
    case 'granted': return t('已获得来源授权，请再次确认安装。', 'Source permission granted. Confirm the installation again.');
    case 'permission_unavailable': return t('无法读取来源授权，未提交安装。', 'Can\'t check source permission. No installation was requested.');
    case 'settings_unavailable': return t('无法打开系统设置，未提交安装。', 'Can\'t open system settings. No installation was requested.');
    case 'permission_required': return t('未获得来源授权，未提交安装。', 'Permission denied for this source. No installation was requested.');
    case 'already_started': return t('这个包已有安装任务，请查看下载任务。', 'This package already has an installation task. See Downloads.');
    case 'file_changed': return statusText.file_changed();
    case 'selection_changed': return downloadMessages.selection_changed();
    case 'unverified': return t('需要单独确认未校验的风险。', 'Confirm the risk of installing an unverified file separately.');
    case 'device_unknown': return t('无法读取设备信息，请稍后重试。', 'Can\'t read device info. Try again later.');
    case 'storage_failed': return t('无法保存安装任务，请检查可用空间。', 'Can\'t save the installation task. Check available storage.');
    case 'no_space': return downloadMessages.no_space();
    case 'unavailable': return t('此设备暂时无法请求安装。', 'Installation is unavailable on this device.');
    default: return managementMessage(error) ?? t('无法确认安装结果，请查看下载任务。', 'Can\'t confirm the installation result. See Downloads.');
  }
}

export function InstallDialog({ target, name, downloads }: {
  target: InstallTarget; name?: string; downloads: Downloads;
}) {
  const { snapshot, readFailed, submit, reload, busy, occupied, current } = useContext(Installs)!;
  const { attemptId, previousInstallId } = target;
  const task = downloads.tasks?.find(item => item.attempt_id === attemptId);
  const row = snapshot?.installs.find(item => item.attempt_id === attemptId);
  const [accepted, setAccepted] = useState(false);
  const [sourceAccepted, setSourceAccepted] = useState(false);
  const [message, setMessage] = useState<{ code: unknown }>();
  const [permission, setPermission] = useState<'ask' | 'waiting' | 'checking'>();
  const pending = useRef(false);
  const settingsRequest = useRef(0);
  const closing = useRef(false);
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  const paused = useRef(false);
  const reloadTasks = downloads.reload;

  // A new attempt supersedes this prompt even if its command receipt is delayed.
  const stale = (downloads.tasks && (!task || !eligible(task)))
    || (row && (unresolved(row) || row.status === 'installed' || row.status === 'file_changed'))
    || (snapshot && (!snapshot.enabled || (row?.install_id ?? null) !== previousInstallId));
  const { preview, error, retry } = usePreview<InstallPreview>(
    !stale && snapshot?.enabled && task ? attemptId : undefined, previewInstall,
  );
  useEffect(() => {
    if (stale && !closing.current) {
      closing.current = true;
      history.back();
    }
  }, [stale]);

  async function checkPermission() {
    if (paused.current || document.hidden || pending.current) return;
    // WebView may suspend IPC delivery until after focus is restored.
    const request = ++settingsRequest.current;
    pending.current = true;
    setPermission('checking');
    reloadTasks();
    reload();
    try {
      const allowed = await tauriInvoke<boolean>(CMD.installPermission, 4_000);
      if (request === settingsRequest.current) {
        setMessage({ code: allowed ? 'granted' : 'permission_required' });
      }
    } catch {
      if (request === settingsRequest.current) setMessage({ code: 'permission_unavailable' });
    } finally {
      if (request === settingsRequest.current) {
        // A fresh preview ends the settings round trip in the session.
        retry();
        setPermission(undefined);
        pending.current = false;
      }
    }
  }

  const awaitingReturn = permission === 'waiting' || permission === 'checking';
  useEffect(() => {
    if (!awaitingReturn) return;
    function attach() {
      paused.current = false;
      window.addEventListener('focus', checkPermission);
      document.addEventListener('visibilitychange', checkPermission);
    }
    function pause() {
      paused.current = true;
      settingsRequest.current++;
      pending.current = false;
      window.removeEventListener('focus', checkPermission);
      document.removeEventListener('visibilitychange', checkPermission);
    }
    function resume() {
      attach();
      void checkPermission();
    }
    attach();
    window.addEventListener('pagehide', pause);
    window.addEventListener('pageshow', resume);
    return () => {
      pause();
      window.removeEventListener('pagehide', pause);
      window.removeEventListener('pageshow', resume);
    };
  }, [awaitingReturn]);

  async function settings() {
    const request = ++settingsRequest.current;
    setPermission('waiting');
    try {
      await tauriInvoke<void>(CMD.installSettings, 4_000);
    } catch {
      if (request !== settingsRequest.current || document.hidden || paused.current) return;
      retry();
      setMessage({ code: 'settings_unavailable' });
      setPermission(undefined);
    }
  }

  if (stale) return null;
  if (downloads.readFailed || readFailed || !task?.facts || !snapshot) {
    return <Dialog title={t('确认安装', 'Confirm install')}>
      {downloads.readFailed || readFailed
        ? <Notice retry={() => { reload(); reloadTasks(); }}>{t('无法核对最新任务', 'Can\'t verify the latest tasks')}</Notice>
        : <Loading>{t('正在读取安装任务…', 'Loading installation tasks…')}</Loading>}
    </Dialog>;
  }
  if (!preview) return <Dialog title={t('确认安装', 'Confirm install')}>
    {error ? <Notice retry={retry}>{error}</Notice> : <Loading>{t('正在核对设备上的应用…', 'Checking apps on this device…')}</Loading>}
  </Dialog>;

  const { facts, package_name: packageName } = task;
  const { previous, id, source_changed: changed } = preview;
  const associated = snapshot.installed.find(item => item.package_name === packageName && item.visibility !== 'removed');
  if (associated?.id !== previous?.id) return <Dialog title={t('确认安装', 'Confirm install')}>
    <Notice retry={() => {
      setAccepted(false);
      setSourceAccepted(false);
      reload();
      retry();
    }}>{t('设备上的应用已变更，请重新核对。', 'The app on this device has changed. Check again.')}</Notice>
  </Dialog>;
  const title = previous ? t('确认更新', 'Confirm update') : t('确认安装', 'Confirm install');
  const appName = name || task.app_name || task.app_id;
  const unverified = task.status === 'completed_unverified';
  const sending = busy.has(packageName);
  const disabled = sending || (unverified && !accepted) || (changed && !sourceAccepted) || occupied.has(packageName);
  async function confirm() {
    if (disabled || pending.current) return;
    pending.current = true;
    setMessage(undefined);
    setAccepted(false);
    setSourceAccepted(false);
    try {
      await submit(target, packageName, unverified && accepted, id, changed && sourceAccepted);
    } catch (error) {
      reloadTasks();
      if (!current(target) || closing.current) return;
      if (!mounted.current) {
        if (error !== 'file_changed') notifyToast(appName + ' · ' + feedback(error), 'warning');
      } else if (error === 'permission_required') setPermission('ask');
      else {
        // Submission consumes the preview even on a rejected or interrupted attempt.
        retry();
        setMessage({ code: error });
      }
    } finally {
      pending.current = false;
    }
  }

  const Mark = accepted ? SquareCheck : Square;
  const SourceMark = sourceAccepted ? SquareCheck : Square;
  return <Dialog title={permission ? t('安装来源授权', 'Install permission') : title} footer={<>
    <button className="btn-fluent btn-secondary" onClick={() => history.back()}>{sending ? shared('titlebar', 'close') : shared('common', 'cancel')}</button>
    {permission === 'ask' ? <button className="btn-fluent btn-primary" onClick={settings}>{t('打开设置', 'Open settings')}</button>
      : permission ? <button className="btn-fluent btn-fill" disabled={permission === 'checking'}
        onClick={checkPermission}>{t('检查授权', 'Check permission')}</button>
        : <button className="btn-fluent btn-primary" disabled={disabled} onClick={confirm}>
          {sending ? t('正在复核…', 'Checking…') : title}
        </button>}
  </>}>
    {permission ? <p className="modal-lead">
      {snapshot.global_install_permission
        ? t('Android 7 的「未知来源」开关影响所有应用。如需安装，请在安全设置中开启，安装后建议关闭。', 'On Android 7, Unknown sources applies to all apps. Turn it on in security settings to install, then turn it off again.')
        : t('叶子需要「允许来自此来源的应用」授权，才能把 APK 交给系统安装。', 'Turn on “Allow from this source” for YeZi so Android can install the APK.')}
      {t('你可以取消。返回后仍需手动确认安装。', ' You can cancel. You\'ll still need to confirm the installation when you return.')}
    </p> : <>
      {message && <p className="modal-lead" role="status">{feedback(message.code)}</p>}
      <dl className="modal-kv install-target">
        <dt>{shared('install_confirm', 'app_label')}</dt><dd><bdi>{appName}</bdi></dd>
        {appName !== task.app_id && task.app_id !== task.release_repo && <>
          <dt>{t('源码仓', 'Source repository')}</dt><dd><bdi>{task.app_id}</bdi></dd>
        </>}
        <dt>{t('包名', 'Package name')}</dt><dd><bdi>{packageName}</bdi></dd>
        {previous && <><dt>{t('已安装', 'Installed')}</dt><dd><bdi>{packageVersion(previous)}</bdi></dd></>}
        <dt>{previous ? t('目标版本', 'Target version') : t('版本', 'Version')}</dt><dd>{facts.version_name && <bdi>{facts.version_name} </bdi>}
          {packageVersionCode(facts.version_code)}</dd>
        {previous && changed && <><dt>{t('原发布仓', 'Previous release repository')}</dt><dd><bdi>{previous.release_repo}</bdi></dd></>}
        <dt>{t('发布仓', 'Release repository')}</dt><dd><bdi>{task.release_repo}</bdi> · <bdi>{task.version}</bdi></dd>
        <dt>{t('文件', 'File')}</dt><dd className="text-mono"><bdi>{task.file_name}</bdi></dd>
        <dt>{t('校验', 'Checksum')}</dt><dd>{unverified ? shared('installed', 'download_unverified_badge') : t('SHA-256 与官方一致', 'SHA-256 matches the official checksum')}</dd>
      </dl>
      {changed && <button className="btn-fluent btn-ghost option install-risk" role="checkbox" disabled={sending}
        aria-checked={sourceAccepted} onClick={() => setSourceAccepted(!sourceAccepted)}>
        <SourceMark aria-hidden="true" />{t('发布仓已变更，我信任新的发布仓', 'The release repository has changed. I trust the new repository.')}
      </button>}
      {unverified && <>
        <p className="modal-lead">{t('发布方未提供 SHA-256，无法确认文件是否被修改。仅在信任此来源时继续。', 'The publisher provided no SHA-256 checksum, so YeZi can\'t tell whether the file has changed. Continue only if you trust this source.')}</p>
        <button className="btn-fluent btn-ghost option install-risk" role="checkbox" disabled={sending}
          aria-checked={accepted} onClick={() => setAccepted(!accepted)}>
          <Mark aria-hidden="true" />{t('我了解未校验的风险', 'I accept the risk of an unverified file')}
        </button>
      </>}
    </>}
  </Dialog>;
}

function previewInstall(attemptId: string) {
  return tauriInvoke<InstallPreview>(CMD.previewInstall, 12_000, { attemptId });
}
