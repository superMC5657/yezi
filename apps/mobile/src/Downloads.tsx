import { useContext, useState } from 'react';
import { AlertTriangle, CheckCircle2, ChevronDown, Download, LoaderCircle } from 'lucide-react';
import { DownloadProgressBar } from '../../tauri/src/components/DownloadProgressBar';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import { formatBytes } from '../../tauri/src/utils/appHelper';
import { usableApk, type Detail } from './catalog';
import { Loading, Notice } from './components';
import { InstallAction, InstallSupportError } from './Installs';
import { Installs, unresolved } from './useInstalls';
import { active, downloadMessages, packageVersionCode, type Downloads, type DownloadTask } from './useDownloads';
import { t, shared } from './i18n';

const statusText: Record<DownloadTask['status'], () => string> = {
  downloading: () => t('正在下载', 'Downloading'),
  inspecting: () => t('正在核对 APK', 'Checking APK'),
  cancelled: () => shared('installed', 'download_status_cancelled'),
  interrupted: () => t('下载已中断', 'Download interrupted'),
  failed: () => shared('installed', 'download_status_failed'),
  blocked: () => t('核验未通过', 'Verification failed'),
  verified: () => t('已下载 · 包名与设备要求相符', 'Downloaded · Package name and device requirements match'),
  completed_unverified: () => t('已下载 · 未校验', 'Downloaded · Unverified'),
};

const digestText: Record<DownloadTask['digest'], () => string> = {
  pending: () => '',
  verified: () => t('文件 SHA-256 与官方一致', 'SHA-256 matches the official checksum'),
  completed_unverified: () => t('上游未提供官方 SHA-256，文件未校验。', 'The publisher provided no SHA-256 checksum. The file is unverified.'),
  mismatch: () => t('文件 SHA-256 与官方不符，文件已删除。', 'SHA-256 differs from the official checksum. The file was deleted.'),
  unavailable: () => t('暂时无法核实官方 SHA-256，请刷新详情后重试。', 'Can\'t verify the official SHA-256 checksum. Refresh the details and try again.'),
  conflict: () => t('官方 SHA-256 记录冲突，请刷新详情后重新选择。', 'Official SHA-256 records disagree. Refresh the details and select a file again.'),
};

const reasons: Record<string, () => string> = {
  invalid_apk: () => t('APK 损坏或无法读取包信息。', 'Damaged APK or unreadable package details.'),
  signature_unknown: () => t('无法读取 APK 签名信息。', 'Can\'t read the APK signature.'),
  package_unknown: () => t('缺少已确认的包名，无法核实身份。', 'Can\'t verify identity without a confirmed package name.'),
  package_mismatch: () => t('实际包名与已确认的包名不符。', 'The package name differs from the confirmed name.'),
  split_apk: () => t('这是拆分包，无法独立安装。', 'A split APK can\'t be installed on its own.'),
  unsupported_sdk: () => t('设备系统版本低于 APK 要求。', 'This APK requires a newer version of Android.'),
  unsupported_abi: () => t('APK 内的原生库不支持此设备架构。', 'This APK\'s native libraries don\'t support your device architecture.'),
  ...downloadMessages,
  storage_failed: () => t('无法写入应用私有目录。', 'Can\'t write to YeZi\'s private folder.'),
  network_failed: () => t('传输失败，请检查网络后重试。', 'Transfer failed. Check your connection and try again.'),
  device_unknown: () => t('无法读取设备信息，暂时无法确认兼容性。', 'Can\'t read device info to confirm compatibility.'),
};

function Evidence({ task }: { task: DownloadTask }) {
  const [open, setOpen] = useState(false);
  const { facts, sha256 } = task;
  if (!sha256 && !facts) return null;
  const version = facts && packageVersionCode(facts.version_code);
  return <>
    <button className="btn-fluent btn-ghost apk-disclosure" aria-expanded={open} onClick={() => setOpen(!open)}>
      {t('核验详情', 'Verification details')}<ChevronDown aria-hidden="true" />
    </button>
    {open && <dl>
      {sha256 && <div><dt>{t('实测 SHA-256', 'File SHA-256')}</dt><dd>{sha256}</dd></div>}
      <div><dt>{t('已确认包名', 'Expected package')}</dt><dd>{task.package_name}</dd></div>
      {facts && <>
        <div><dt>{t('实际包名', 'Actual package')}</dt><dd>{facts.package_name}</dd></div>
        <div><dt>{shared('installed', 'version_input_label')}</dt><dd>{[facts.version_name, version].filter(Boolean).join(' ') || t('未知', 'Unknown')}</dd></div>
        <div><dt>{t('最低 API', 'Minimum API')}</dt><dd>{facts.min_sdk} {t('· 本机', '· Device')} {facts.device_sdk}</dd></div>
        <div><dt>{t('拆分包', 'Split APK')}</dt><dd>{facts.split ? t('是', 'Yes') : t('否', 'No')}</dd></div>
        <div><dt>{t('原生库', 'Native libraries')}</dt><dd>{facts.native_abis.join(t('、', ', ')) || t('无原生库', 'None')}</dd></div>
        <div><dt>{t('设备架构', 'Device ABIs')}</dt><dd>{facts.device_abis.join(t('、', ', ')) || t('未知', 'Unknown')}</dd></div>
        <div><dt>{t('签名证书 SHA-256', 'Signing certificate SHA-256')}</dt><dd>{facts.signer_sha256.join(t('、', ', ')) || t('未知', 'Unknown')}</dd></div>
      </>}
    </dl>}
  </>;
}

function TaskRow({ task, downloads, retry, openDetail, stale }: {
  task: DownloadTask; downloads: Downloads; retry: boolean; stale?: boolean; openDetail?: () => void;
}) {
  const { app_id, status, received, total, digest, reason } = task;
  const installs = useContext(Installs)!;
  // Native rejection invalidates the older download evidence even if its reread fails.
  const changed = installs.snapshot?.installs.some(row =>
    row.attempt_id === task.attempt_id && row.status === 'file_changed');
  const busy = downloads.pending.has(app_id);
  const running = active(task);
  const failed = status === 'failed' || status === 'blocked';
  const refresh = digest === 'unavailable' || digest === 'conflict' || (openDetail && (reason === 'selection_changed' || stale));
  const retryable = !refresh && retry && (failed || status === 'cancelled' || status === 'interrupted');
  return <article className="apk-task">
    <div className="task-heading">
      <div>
        <bdi>{task.file_name}</bdi>
        <p><bdi>{app_id}</bdi> · <bdi>{task.version}</bdi></p>
        {task.release_repo !== app_id && <p>{t('发布仓', 'Release repository')} <bdi>{task.release_repo}</bdi></p>}
      </div>
      {running && <button className="btn-fluent btn-fill" disabled={busy}
        onClick={() => downloads.cancel(task)}>{shared('installed', 'cancel_download')}</button>}
      {refresh && openDetail && <button className="btn-fluent btn-fill" onClick={openDetail}>{shared('installed', 'open_app_detail')}</button>}
      {retryable && <button className="btn-fluent btn-fill" disabled={busy || downloads.readFailed}
        onClick={() => downloads.start(app_id, task.selection_key)}>{t('重试下载', 'Retry download')}</button>}
    </div>
    {(!changed || reason === 'file_changed') && <>
      <p className="task-status" role={failed ? 'alert' : 'status'}>
        {running ? <LoaderCircle className="icon-spin" aria-hidden="true" />
          : failed || status === 'completed_unverified' ? <AlertTriangle aria-hidden="true" />
            : status === 'verified' && <CheckCircle2 aria-hidden="true" />}
        {statusText[status]()}
      </p>
      {running && <>
        <p>{formatBytes(received)}{total ? ' / ' + formatBytes(total) : ''}</p>
        <DownloadProgressBar downloaded={received} total={total ?? 0} transferComplete={status === 'inspecting'}
          label={t('下载 ', 'Download ') + task.file_name} />
      </>}
      {digest !== 'pending' && reason !== 'file_changed' && <p>{digestText[digest]()}</p>}
      {status === 'completed_unverified' && <p>{t('包名与设备要求相符。', 'Package name and device requirements match.')}</p>}
      {reason && Object.prototype.hasOwnProperty.call(reasons, reason) && <p>{reasons[reason]()}</p>}
      <Evidence task={task} />
    </>}
    <InstallAction task={task} current={retry} downloads={downloads} openDetail={openDetail} />
  </article>;
}

function ReadError({ downloads }: { downloads: Downloads }) {
  const installs = useContext(Installs)!;
  return <>
    <InstallSupportError />
    {downloads.readFailed && <Notice retry={downloads.reload}>{t('无法读取最新下载任务', 'Can\'t load the latest download tasks')}</Notice>}
    {installs.readFailed && <Notice retry={installs.reload}>{t('无法读取最新安装结果', 'Can\'t load the latest installation results')}</Notice>}
  </>;
}

export function DownloadPage({ downloads, openDetail }: {
  downloads: Downloads; openDetail: (id: string) => void;
}) {
  const { tasks, readFailed } = downloads;
  return <>
    <PageHeader title={t('下载任务', 'Downloads')} count={readFailed ? undefined : tasks?.length} />
    <ReadError downloads={downloads} />
    {!tasks && !readFailed && <Loading>{t('正在读取下载任务…', 'Loading downloads…')}</Loading>}
    {tasks?.length === 0 && !readFailed && <p className="empty">{t('还没有下载任务，可从应用详情选择 APK。', 'No downloads yet. Choose an APK on an app\'s details page.')}</p>}
    {tasks?.map(task => {
      const error = downloads.error(task.app_id, task, task.selection_key);
      return <div key={task.attempt_id}>
        <TaskRow task={task} downloads={downloads} retry stale={error?.refresh} openDetail={() => openDetail(task.app_id)} />
        {error && <Notice>{error.message()}</Notice>}
      </div>;
    })}
  </>;
}

export function DetailDownload({ downloads, id, detail, choice }: {
  downloads: Downloads; id: string; detail?: Detail; choice?: string;
}) {
  const apk = usableApk(detail);
  const key = choice ?? apk?.recommended;
  const deviceKnown = apk?.system_version && apk.abis.length > 0;
  const eligible = deviceKnown && apk?.package_name && apk.package_source && key && apk.candidates.some(file => file.key === key);
  const task = downloads.tasks?.find(task => task.app_id === id);
  const installs = useContext(Installs)!;
  const installing = task && (installs.busy.has(task.package_name)
    || installs.snapshot?.installs.some(i => i.attempt_id === task.attempt_id && unresolved(i)));
  const current = !!task && eligible && key === task.selection_key;
  const running = task && active(task);
  const busy = downloads.pending.has(id);
  const error = downloads.error(id, task, key);
  if (!eligible && !task) return null;
  return <>
    <ReadError downloads={downloads} />
    {error && <Notice>{error.message()}</Notice>}
    {eligible && !running && !current && !installing && <button className="btn-fluent btn-primary apk-start"
      disabled={!downloads.tasks || downloads.readFailed || busy} aria-busy={busy}
      onClick={() => downloads.start(id, key)}>
      {busy ? <LoaderCircle className="icon-spin" aria-hidden="true" /> : <Download aria-hidden="true" />}
      {t('下载并核验', 'Download and verify')}
    </button>}
    {task && <>
      <h3>{running ? t('下载进度', 'Download progress') : current ? t('下载结果', 'Download result') : t('上次下载', 'Last download')}</h3>
      <TaskRow key={task.attempt_id} task={task} downloads={downloads} retry={!!current} />
    </>}
  </>;
}
