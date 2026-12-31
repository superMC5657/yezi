import { useContext, useState } from 'react';
import { AlertTriangle, CheckCircle2, ChevronDown, Download, LoaderCircle } from 'lucide-react';
import { DownloadProgressBar } from '../../tauri/src/components/DownloadProgressBar';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import { formatBytes } from '../../tauri/src/utils/appHelper';
import { usableApk, type Detail } from './catalog';
import { Loading, Notice } from './components';
import { InstallAction } from './Installs';
import { Installs, unresolved } from './useInstalls';
import { active, downloadMessages, packageVersionCode, type Downloads, type DownloadTask } from './useDownloads';

const statusText: Record<DownloadTask['status'], string> = {
  downloading: '正在下载',
  inspecting: '正在核对 APK',
  cancelled: '已取消下载',
  interrupted: '下载已中断',
  failed: '下载失败',
  blocked: '核验未通过',
  verified: '已下载 · 包名与设备要求相符',
  completed_unverified: '已下载 · 未校验',
};

const digestText: Record<DownloadTask['digest'], string> = {
  pending: '',
  verified: '文件 SHA-256 与官方一致',
  completed_unverified: '上游未提供官方 SHA-256，文件未校验。',
  mismatch: '文件 SHA-256 与官方不符，文件已删除。',
  unavailable: '暂时无法核实官方 SHA-256，请刷新详情后重试。',
  conflict: '官方 SHA-256 记录冲突，请刷新详情后重新选择。',
};

const reasons: Record<string, string> = {
  invalid_apk: 'APK 损坏或无法读取包信息。',
  signature_unknown: '无法读取 APK 签名信息。',
  package_unknown: '缺少已确认的包名，无法核实身份。',
  package_mismatch: '实际包名与已确认的包名不符。',
  split_apk: '这是拆分包，无法独立安装。',
  unsupported_sdk: '设备系统版本低于 APK 要求。',
  unsupported_abi: 'APK 内的原生库不支持此设备架构。',
  ...downloadMessages,
  storage_failed: '无法写入应用私有目录。',
  network_failed: '传输失败，请检查网络后重试。',
  device_unknown: '无法读取设备信息，暂时无法确认兼容性。',
};

function Evidence({ task }: { task: DownloadTask }) {
  const [open, setOpen] = useState(false);
  const { facts, sha256 } = task;
  if (!sha256 && !facts) return null;
  const version = facts && packageVersionCode(facts.version_code);
  return <>
    <button className="btn-fluent btn-ghost apk-disclosure" aria-expanded={open} onClick={() => setOpen(!open)}>
      核验详情<ChevronDown aria-hidden="true" />
    </button>
    {open && <dl>
      {sha256 && <div><dt>实测 SHA-256</dt><dd>{sha256}</dd></div>}
      <div><dt>已确认包名</dt><dd>{task.package_name}</dd></div>
      {facts && <>
        <div><dt>实际包名</dt><dd>{facts.package_name}</dd></div>
        <div><dt>版本号</dt><dd>{[facts.version_name, version].filter(Boolean).join(' ') || '未知'}</dd></div>
        <div><dt>最低 API</dt><dd>{facts.min_sdk} · 本机 {facts.device_sdk}</dd></div>
        <div><dt>拆分包</dt><dd>{facts.split ? '是' : '否'}</dd></div>
        <div><dt>原生库</dt><dd>{facts.native_abis.join('、') || '无原生库'}</dd></div>
        <div><dt>设备架构</dt><dd>{facts.device_abis.join('、') || '未知'}</dd></div>
        <div><dt>签名证书 SHA-256</dt><dd>{facts.signer_sha256.join('、') || '未知'}</dd></div>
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
        {task.release_repo !== app_id && <p>发布仓 <bdi>{task.release_repo}</bdi></p>}
      </div>
      {running && <button className="btn-fluent btn-fill" disabled={busy}
        onClick={() => downloads.cancel(task)}>取消下载</button>}
      {refresh && openDetail && <button className="btn-fluent btn-fill" onClick={openDetail}>查看详情</button>}
      {retryable && <button className="btn-fluent btn-fill" disabled={busy || downloads.readFailed}
        onClick={() => downloads.start(app_id, task.selection_key)}>重试下载</button>}
    </div>
    {(!changed || reason === 'file_changed') && <>
      <p className="task-status" role={failed ? 'alert' : 'status'}>
        {running ? <LoaderCircle className="icon-spin" aria-hidden="true" />
          : failed || status === 'completed_unverified' ? <AlertTriangle aria-hidden="true" />
            : status === 'verified' && <CheckCircle2 aria-hidden="true" />}
        {statusText[status]}
      </p>
      {running && <>
        <p>{formatBytes(received)}{total ? ' / ' + formatBytes(total) : ''}</p>
        <DownloadProgressBar downloaded={received} total={total ?? 0} transferComplete={status === 'inspecting'}
          label={'下载 ' + task.file_name} />
      </>}
      {digestText[digest] && reason !== 'file_changed' && <p>{digestText[digest]}</p>}
      {status === 'completed_unverified' && <p>包名与设备要求相符。</p>}
      {reason && typeof reasons[reason] === 'string' && <p>{reasons[reason]}</p>}
      <Evidence task={task} />
    </>}
    <InstallAction task={task} current={retry} downloads={downloads} openDetail={openDetail} />
  </article>;
}

function ReadError({ downloads }: { downloads: Downloads }) {
  const installs = useContext(Installs)!;
  return <>
    {downloads.readFailed && <Notice retry={downloads.reload}>无法读取最新下载任务</Notice>}
    {installs.readFailed && <Notice retry={installs.reload}>无法读取最新安装结果</Notice>}
  </>;
}

export function DownloadPage({ downloads, openDetail }: {
  downloads: Downloads; openDetail: (id: string) => void;
}) {
  const { tasks, readFailed } = downloads;
  return <>
    <PageHeader title="下载任务" count={readFailed ? undefined : tasks?.length} />
    <ReadError downloads={downloads} />
    {!tasks && !readFailed && <Loading>正在读取下载任务…</Loading>}
    {tasks?.length === 0 && !readFailed && <p className="empty">还没有下载任务，可从应用详情选择 APK。</p>}
    {tasks?.map(task => {
      const error = downloads.error(task.app_id, task, task.selection_key);
      return <div key={task.attempt_id}>
        <TaskRow task={task} downloads={downloads} retry stale={error?.refresh} openDetail={() => openDetail(task.app_id)} />
        {error && <Notice>{error.message}</Notice>}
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
    {error && <Notice>{error.message}</Notice>}
    {eligible && !running && !current && !installing && <button className="btn-fluent btn-primary apk-start"
      disabled={!downloads.tasks || downloads.readFailed || busy} aria-busy={busy}
      onClick={() => downloads.start(id, key)}>
      {busy ? <LoaderCircle className="icon-spin" aria-hidden="true" /> : <Download aria-hidden="true" />}
      下载并核验
    </button>}
    {task && <>
      <h3>{running ? '下载进度' : current ? '下载结果' : '上次下载'}</h3>
      <TaskRow key={task.attempt_id} task={task} downloads={downloads} retry={!!current} />
    </>}
  </>;
}
