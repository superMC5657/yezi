import { useContext, useId, useState } from 'react';
import { AlertTriangle, CheckCircle2, ChevronDown, LoaderCircle } from 'lucide-react';
import { CountBadge } from '../../tauri/src/components/CountBadge';
import { DownloadProgressBar } from '../../tauri/src/components/DownloadProgressBar';
import { formatBytes } from '../../tauri/src/utils/appHelper';
import { exclusion, movedNote } from './ApkPicker';
import type { Detail, ReleaseFile } from './catalog';
import { Notice } from './components';
import { ExternalLink } from './ExternalLink';
import { downloadMessages } from './useDownloads';
import type { Exports, ExportTask } from './useExports';
import { Platform } from './project';
import { platformLabel, shared, t } from './i18n';

const basis: Record<ReleaseFile['digest'], () => string> = {
  published: () => t('发布方提供 SHA-256', 'SHA-256 published'),
  manifest: () => t('同版附有校验清单', 'Listed in a checksum file'),
  absent: () => t('发布方未提供 SHA-256', 'No SHA-256 published'),
  conflict: () => t('SHA-256 记录互相冲突', 'SHA-256 records disagree'),
};

const statusText: Record<ExportTask['status'], () => string> = {
  downloading: () => t('正在下载', 'Downloading'),
  ready: () => t('已下载，尚未保存', 'Downloaded, not saved yet'),
  saving: () => t('正在保存', 'Saving'),
  saved: () => t('已保存到所选位置', 'Saved to the chosen location'),
  cancelled: () => shared('installed', 'download_status_cancelled'),
  failed: () => shared('installed', 'download_status_failed'),
  blocked: () => t('未导出', 'Not exported'),
};

const digestText: Partial<Record<ExportTask['digest'], () => string>> = {
  verified: () => t('SHA-256 与发布方一致', 'SHA-256 matches the publisher'),
  unverified: () => t('未校验，发布方没有提供 SHA-256', 'Unverified. The publisher provided no SHA-256'),
};

const messages: Record<string, () => string> = {
  network_failed: () => t('传输失败，请检查网络后重试。', 'Transfer failed. Check your connection and try again.'),
  no_space: downloadMessages.no_space,
  storage_failed: () => t('无法写入应用私有目录。', 'Can\'t write to YeZi\'s private folder.'),
  interrupted: () => t('下载已中断，请重试。', 'The download was interrupted. Try again.'),
  file_changed: () => t('构建文件已变化或本机文件丢失，请刷新详情后重新下载。', 'The release changed or the local file is missing. Refresh the details and download it again.'),
  digest_mismatch: () => t('文件 SHA-256 与发布方不符，文件已删除。', 'SHA-256 differs from the publisher\'s. The file was deleted.'),
  digest_conflict: () => t('SHA-256 记录互相冲突，请刷新详情后重试。', 'SHA-256 records disagree. Refresh the details and try again.'),
  digest_unavailable: () => t('暂时无法取得 SHA-256，请稍后重试。', 'The SHA-256 is unavailable for now. Try again later.'),
  save_interrupted: () => t('保存没有完成，请重新选择位置。', 'Saving did not finish. Choose a location again.'),
  save_incomplete: () => t('写出的内容不完整，请重新选择位置。', 'The saved copy is incomplete. Choose a location again.'),
  target_occupied: () => t('所选位置已有同名文件，没有改动它。请换一个名字或位置。', 'A file with that name is already there and was not changed. Choose another name or location.'),
  target_unwritable: () => t('所选位置无法写入，请选择其他位置。', 'Can\'t write there. Choose another location.'),
  target_no_space: () => t('所选位置空间不足，请选择其他位置。', 'Not enough space there. Choose another location.'),
  picker_unavailable: () => t('无法打开系统文件选择器。', 'Can\'t open the system file picker.'),
  already_started: () => t('此文件已有任务，请查看最新进度。', 'This file already has a task. Check its latest status.'),
  unsupported: () => t('当前版本不支持导出文件。', 'This version can\'t export files.'),
};

const message = (code: unknown) => typeof code === 'string' && Object.prototype.hasOwnProperty.call(messages, code)
  ? messages[code]() : t('无法确认操作结果，请查看最新状态。', 'Can\'t confirm the result. Check the latest status.');

function Task({ task, exports, retry, older }: {
  task: ExportTask; exports: Exports; retry?: () => void;
  /** The release has changed since. The core refuses to save such a file, so it can only be discarded. */
  older?: boolean;
}) {
  const { status, received, total } = task;
  const busy = exports.pending.has(task.file_key);
  const stopping = exports.pending.has('cancel:' + task.attempt_id);
  const stopped = status === 'failed' || status === 'blocked';
  const Icon = status === 'downloading' || status === 'saving' ? LoaderCircle : stopped ? AlertTriangle
    : status === 'saved' ? CheckCircle2 : undefined;
  const digest = !stopped && digestText[task.digest]?.();
  return <div className="file-task">
    <p className="task-status" role={stopped ? 'alert' : 'status'}>
      {Icon && <Icon className={Icon === LoaderCircle ? 'icon-spin' : undefined} aria-hidden="true" />}{statusText[status]()}
    </p>
    {status === 'downloading' && <>
      <p>{formatBytes(received)}{total ? ' / ' + formatBytes(total) : ''}</p>
      <DownloadProgressBar downloaded={received} total={total ?? 0} transferComplete={false}
        label={t('下载 ', 'Download ') + task.file_name} />
    </>}
    {digest && <p>{digest}</p>}
    {task.sha256 && status !== 'downloading' && <p className="file-hash"><bdi>{task.sha256}</bdi></p>}
    {task.reason && <p>{message(task.reason)}</p>}
    {older && status === 'ready' && <p>{t('发布已变化，这个文件不能再保存。请重新下载当前版本。', 'The release has changed, so this file can no longer be saved. Download the current one again.')}</p>}
    <div className="file-actions">
      {status === 'ready' && !older && <button className="btn-fluent btn-primary" disabled={busy || exports.readFailed}
        onClick={() => exports.save(task)}>{t('保存到…', 'Save to…')}</button>}
      {(status === 'downloading' || status === 'saving') && <button className="btn-fluent btn-fill" disabled={stopping}
        onClick={() => exports.cancel(task)}>{status === 'saving' ? t('取消保存', 'Cancel saving') : shared('installed', 'cancel_download')}</button>}
      {status === 'ready' && <button className="btn-fluent btn-ghost" disabled={busy || stopping}
        onClick={() => exports.cancel(task)}>{t('丢弃', 'Discard')}</button>}
      {retry && !['downloading', 'saving', 'ready'].includes(status) && <button className="btn-fluent btn-fill"
        disabled={busy || exports.readFailed} onClick={retry}>
        {status === 'saved' ? t('重新下载文件', 'Download file again') : t('重试', 'Retry')}</button>}
    </div>
  </div>;
}

/** Why a file suits this device or not. Only files the APK check has looked at get a note. */
function installNote(detail: Detail, name: string, canInstall: boolean) {
  const apk = detail.apk;
  const candidate = apk?.candidates.find(file => file.name === name);
  if (candidate && !canInstall) return candidate.key === apk!.recommended
    ? t('推荐用于此设备，此版本叶子不能安装应用', 'Recommended for this device. This edition of YeZi can\'t install apps')
    : t('可在「APK 选择」中选用', 'Available under APK selection');
  if (candidate) return candidate.key === apk!.recommended
    ? t('可安装，推荐用于此设备', 'Installable, recommended for this device') : t('可安装，在「APK 选择」中选用', 'Installable, choose it under APK selection');
  const excluded = apk?.excluded.find(file => file.name === name);
  return excluded && t('不能在此安装：', 'Not installable here: ') + exclusion(excluded.reason);
}

/** Every file of the current release. Exporting one never installs it. */
export function ReleaseFiles({ id, detail, exports, usable }: {
  id: string; detail: Detail; exports: Exports;
  /** The list still describes the current release. */
  usable: boolean;
}) {
  const [open, setOpen] = useState(false);
  const scope = useId();
  const platform = useContext(Platform);
  const canExport = !!platform?.export_files;
  const canInstall = platform?.install === 'global' || platform?.install === 'source';
  const list = detail.files;
  const tasks = exports.tasks?.filter(task => task.app_id === id) ?? [];
  const files = list?.files ?? [];
  // A finished or replaced attempt belongs to the file. Files of an older release keep their own row.
  const older = tasks.filter(task => files.every(file => file.key !== task.file_key) && task.status !== 'cancelled');
  if (!files.length && !older.length) return null;
  const fresh = usable && !list?.incomplete;
  const groups = new Map<string | null, ReleaseFile[]>();
  for (const file of files) groups.set(file.platform, [...groups.get(file.platform) ?? [], file]);

  function row(file: ReleaseFile) {
    const { key, name } = file;
    const task = tasks.find(item => item.file_key === key);
    const error = key && exports.errors.get(key);
    // Work in progress stays visible while the list is folded.
    if (!open && !error && (!task || task.status === 'saved' || task.status === 'cancelled')) return null;
    const start = key && fresh && canExport && file.digest !== 'conflict' ? () => exports.start(id, key, task) : undefined;
    const note = installNote(detail, name, canInstall);
    const facts = [file.size === null ? t('大小未知', 'Size unknown') : formatBytes(file.size),
      file.arch ?? t('未标明架构', 'Architecture not stated'), basis[file.digest]()];
    return <li key={name}>
      <bdi>{name}</bdi>
      <p>{facts.join(' · ')}</p>
      {note && <p>{note}</p>}
      {task ? <Task task={task} exports={exports} retry={start} />
        : canExport && <div className="file-actions"><button className="btn-fluent btn-fill" disabled={!start || !exports.tasks || exports.readFailed || exports.pending.has(key!)}
          aria-label={t(`仅下载 ${name}`, `Download only ${name}`)} onClick={start}>{t('仅下载', 'Download only')}</button></div>}
      {!!error && <p role="alert">{message(error)}</p>}
    </li>;
  }

  const rows = Array.from(groups, ([platform, members]) => ({ platform, rows: members.map(row).filter(Boolean) }))
    .filter(group => group.rows.length);
  return <section className="release-files" aria-label={t('构建文件', 'Release files')}>
    <h3><button className="btn-fluent btn-ghost apk-disclosure" aria-expanded={open} aria-controls={scope} onClick={() => setOpen(!open)}>
      {t('构建文件', 'Release files')}<CountBadge value={files.length} /><ChevronDown aria-hidden="true" />
    </button></h3>
    {exports.readFailed && <Notice retry={exports.reload} subject={t('导出任务', 'export tasks')}>{t('无法读取导出任务', 'Can\'t load export tasks')}</Notice>}
    <div id={scope}>
      {open && !!files.length && <>
        <p className="caption">{t('来自 ', 'From ')}<ExternalLink url={list?.page}>{detail.release_repo} · {detail.version}</ExternalLink></p>
        <p className="caption">{!canExport ? t('此平台仅供查看，不支持导出文件。', 'This platform shows the list but can\'t export files.')
          : list?.private ? t('私有仓库的文件需要登录凭据，请前往发布页下载。', 'Files of a private repository need your credentials. Download them from the release page.')
          : list?.moved_to ? movedNote(list.moved_to)
          : fresh ? t('仅下载会把文件保存到你选择的位置，不会安装。', 'Download only saves a file where you choose. It is never installed.')
            : t('文件信息不完整或已过期，刷新详情后才能下载。', 'File details are incomplete or expired. Refresh the details before downloading.')}</p>
      </>}
      {rows.map(({ platform, rows }) => <div key={platform ?? ''}>
        {open && <h4>{platform ? platformLabel(platform) : t('未标明平台', 'Platform not stated')}</h4>}
        <ul className="release-file-list">{rows}</ul>
      </div>)}
      {!!older.length && <ul className="release-file-list">{older.map(task => <li key={task.attempt_id}>
        <bdi>{task.file_name}</bdi>
        <p>{t('来自其他版本 ', 'From another release ')}<bdi>{task.release_repo}</bdi> · <bdi>{task.version}</bdi></p>
        <Task task={task} exports={exports} older />
      </li>)}</ul>}
    </div>
  </section>;
}
