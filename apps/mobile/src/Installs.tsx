import { useContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { X, AlertTriangle, CheckCircle2, LoaderCircle, PackageCheck, RefreshCw, Square, SquareCheck } from 'lucide-react';
import { notifyToast, useToasts } from '../../tauri/src/useToasts';
import { NoticeIcon } from '../../tauri/src/components/NoticeIcon';
import { CMD, tauriInvoke } from './commands';
import { Dialog, Loading, Notice } from './components';
import { downloadMessages, packageVersionCode, type Downloads, type DownloadTask } from './useDownloads';
import { Installs, unresolved, type Install, type InstallPreview, type InstallTarget } from './useInstalls';
import { managementMessage, packageVersion, usePreview } from './management';

const statusText: Record<Install['status'], string> = {
  preparing: '正在复核文件并准备安装…',
  submitted: '已提交，等待系统返回安装结果。',
  pending: '等待你在系统安装页确认或取消。',
  unknown: '安装结果待确认，暂时无法核对系统记录。',
  installed: '安装成功，包名与版本已核对。',
  cancelled: '已取消安装。',
  denied: '系统拒绝安装。请检查来源授权或设备政策。',
  conflict: '安装包与设备上的应用冲突，请核对包名和签名。',
  no_space: downloadMessages.no_space,
  failed: '安装失败，请检查安装包后重试。',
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
  const show = eligible(task) && current && !pending && (!installed || redownload);
  return <>
    {row && !(changed && task.reason === 'file_changed') && (
      <p className="task-status" role="status">
        <Icon aria-hidden="true" className={Icon === LoaderCircle ? 'icon-spin' : undefined} />
        {redownload ? '如需再次安装，请重新下载并核验。' : statusText[row.status]}
      </p>
    )}
    {pending && <button className="btn-fluent btn-fill apk-start" onClick={reload}>
      <RefreshCw aria-hidden="true" />重新查询
    </button>}
    {show && occupied && <p role="status">此包已有安装任务，请先核对原任务的结果。</p>}
    {show && (changed || redownload) && <button className="btn-fluent btn-fill apk-start" disabled={disabled}
      onClick={() => downloads.start(task.app_id, task.selection_key)}>重新下载</button>}
    {show && !changed && !redownload && <button className="btn-fluent btn-primary apk-start" disabled={disabled}
      aria-haspopup="dialog" onClick={() => installs.confirm({
        attemptId: task.attempt_id, previousInstallId: row?.install_id ?? null,
      })}>
      <PackageCheck aria-hidden="true" />{row ? '重试安装' : '安装'}
    </button>}
    {show && openDetail && <button className="btn-fluent btn-ghost apk-start" onClick={openDetail}>查看详情</button>}
  </>;
}

export function InstallNotices() {
  const { toasts, handleDismissToast, holdToasts } = useToasts();
  return <div className="toast-container" aria-live="polite">
    {toasts.map(({ id, text, type = 'info' }) => (
      <div className="toast-slot" key={id}>
        <div className="toast-slot-content">
          <div className="toast" data-tone={type} onPointerEnter={() => holdToasts(true)}
            onPointerLeave={() => holdToasts(false)}>
            <span className="toast-icon"><NoticeIcon tone={type} size={16} /></span>
            <span className="toast-text">{text}</span>
            <button className="toast-close-btn" aria-label="关闭通知" onClick={() => {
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
    case 'permission_required': return '未获得来源授权，未提交安装。';
    case 'already_started': return '这个包已有安装任务，请查看下载任务。';
    case 'file_changed': return statusText.file_changed;
    case 'selection_changed': return downloadMessages.selection_changed;
    case 'unverified': return '需要单独确认未校验的风险。';
    case 'device_unknown': return '无法读取设备信息，请稍后重试。';
    case 'storage_failed': return '无法保存安装任务，请检查可用空间。';
    case 'no_space': return downloadMessages.no_space;
    case 'unavailable': return '此设备暂时无法请求安装。';
    default: return managementMessage(error) ?? '无法确认安装结果，请查看下载任务。';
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
  const [message, setMessage] = useState('');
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
    retry();
    reloadTasks();
    reload();
    try {
      const allowed = await tauriInvoke<boolean>(CMD.installPermission, 4_000);
      if (request === settingsRequest.current) {
        setMessage(allowed ? '已获得来源授权，请再次确认安装。' : '未获得来源授权，未提交安装。');
      }
    } catch {
      if (request === settingsRequest.current) setMessage('无法读取来源授权，未提交安装。');
    } finally {
      if (request === settingsRequest.current) {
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
      setMessage('无法打开系统设置，未提交安装。');
      setPermission(undefined);
    }
  }

  if (stale) return null;
  if (downloads.readFailed || readFailed || !task?.facts || !snapshot) {
    return <Dialog title="确认安装">
      {downloads.readFailed || readFailed
        ? <Notice retry={() => { reload(); reloadTasks(); }}>无法核对最新任务</Notice>
        : <Loading>正在读取安装任务…</Loading>}
    </Dialog>;
  }
  if (!preview) return <Dialog title="确认安装">
    {error ? <Notice retry={retry}>{error}</Notice> : <Loading>正在核对设备上的应用…</Loading>}
  </Dialog>;

  const { facts, package_name: packageName } = task;
  const { previous, id, source_changed: changed } = preview;
  const associated = snapshot.installed.find(item => item.package_name === packageName && item.visibility !== 'removed');
  if (associated?.id !== previous?.id) return <Dialog title="确认安装">
    <Notice retry={() => {
      setAccepted(false);
      setSourceAccepted(false);
      reload();
      retry();
    }}>设备上的应用已变更，请重新核对。</Notice>
  </Dialog>;
  const title = previous ? '确认更新' : '确认安装';
  const appName = name || task.app_name || task.app_id;
  const unverified = task.status === 'completed_unverified';
  const sending = busy.has(packageName);
  const disabled = sending || (unverified && !accepted) || (changed && !sourceAccepted) || occupied.has(packageName);
  async function confirm() {
    if (disabled || pending.current) return;
    pending.current = true;
    setMessage('');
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
      else setMessage(feedback(error));
    } finally {
      pending.current = false;
    }
  }

  const Mark = accepted ? SquareCheck : Square;
  const SourceMark = sourceAccepted ? SquareCheck : Square;
  return <Dialog title={permission ? '安装来源授权' : title} footer={<>
    <button className="btn-fluent btn-secondary" onClick={() => history.back()}>{sending ? '关闭' : '取消'}</button>
    {permission === 'ask' ? <button className="btn-fluent btn-primary" onClick={settings}>打开设置</button>
      : permission ? <button className="btn-fluent btn-fill" disabled={permission === 'checking'}
        onClick={checkPermission}>检查授权</button>
        : <button className="btn-fluent btn-primary" disabled={disabled} onClick={confirm}>
          {sending ? '正在复核…' : title}
        </button>}
  </>}>
    {permission ? <p className="modal-lead">
      {snapshot.global_install_permission
        ? 'Android 7 的「未知来源」开关影响所有应用。如需安装，请在安全设置中开启，安装后建议关闭。'
        : '叶子需要「允许来自此来源的应用」授权，才能把 APK 交给系统安装。'}
      你可以取消。返回后仍需手动确认安装。
    </p> : <>
      {message && <p className="modal-lead" role="status">{message}</p>}
      <dl className="modal-kv install-target">
        <dt>应用</dt><dd><bdi>{appName}</bdi></dd>
        {appName !== task.app_id && task.app_id !== task.release_repo && <>
          <dt>源码仓</dt><dd><bdi>{task.app_id}</bdi></dd>
        </>}
        <dt>包名</dt><dd><bdi>{packageName}</bdi></dd>
        {previous && <><dt>已安装</dt><dd><bdi>{packageVersion(previous)}</bdi></dd></>}
        <dt>{previous ? '目标版本' : '版本'}</dt><dd>{facts.version_name && <bdi>{facts.version_name} </bdi>}
          {packageVersionCode(facts.version_code)}</dd>
        {previous && changed && <><dt>原发布仓</dt><dd><bdi>{previous.release_repo}</bdi></dd></>}
        <dt>发布仓</dt><dd><bdi>{task.release_repo}</bdi> · <bdi>{task.version}</bdi></dd>
        <dt>文件</dt><dd className="text-mono"><bdi>{task.file_name}</bdi></dd>
        <dt>校验</dt><dd>{unverified ? '未校验' : 'SHA-256 与官方一致'}</dd>
      </dl>
      {changed && <button className="btn-fluent btn-ghost option install-risk" role="checkbox" disabled={sending}
        aria-checked={sourceAccepted} onClick={() => setSourceAccepted(!sourceAccepted)}>
        <SourceMark aria-hidden="true" />发布仓已变更，我信任新的发布仓
      </button>}
      {unverified && <>
        <p className="modal-lead">发布方未提供 SHA-256，无法确认文件是否被修改。仅在信任此来源时继续。</p>
        <button className="btn-fluent btn-ghost option install-risk" role="checkbox" disabled={sending}
          aria-checked={accepted} onClick={() => setAccepted(!accepted)}>
          <Mark aria-hidden="true" />我了解未校验的风险
        </button>
      </>}
    </>}
  </Dialog>;
}

function previewInstall(attemptId: string) {
  return tauriInvoke<InstallPreview>(CMD.previewInstall, 12_000, { attemptId });
}
