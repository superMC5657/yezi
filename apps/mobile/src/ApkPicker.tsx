import { useState } from 'react';
import { ChevronDown } from 'lucide-react';
import { CountBadge } from '../../tauri/src/components/CountBadge';
import { usableApk, type ApkExclusion, type ApkOptions, type Detail } from './catalog';
import { t, shared } from './i18n';

const exclusions: Record<ApkExclusion, () => string> = {
  not_apk: () => t('非 APK 文件', 'Not an APK'),
  bundle: () => t('非独立 APK 格式', 'Not a standalone APK'),
  split: () => t('拆分包，需要其他文件', 'Split package, requires other files'),
  checksum: () => t('校验或签名文件', 'Checksum or signature file'),
  debug: () => t('调试或测试包', 'Debug or test build'),
  companion: () => t('辅助程序', 'Companion app'),
  ambiguous_abi: () => t('架构标记不明确', 'Ambiguous architecture'),
  unsupported_abi: () => t('设备未报告支持此架构', 'Device does not report support for this architecture'),
  device_unknown: () => t('无法核对设备架构', 'Can\'t confirm device architecture'),
  invalid_asset: () => t('文件信息无效', 'Invalid file details'),
};

export function movedNote(repo: string) {
  return t(`发布仓已迁至 ${repo}，与收录信息不一致，暂不能在应用内下载。可前往发布页下载。`,
    `The release repository has moved to ${repo} and no longer matches the catalog, so its files can't be downloaded here. Use the release page instead.`);
}

export function exclusion(reason: ApkExclusion) {
  return Object.prototype.hasOwnProperty.call(exclusions, reason) ? exclusions[reason]() : t('无法确认文件信息', 'Can\'t confirm file details');
}

function ExcludedFiles({ files }: { files: ApkOptions['excluded'] }) {
  const [expanded, setExpanded] = useState(false);
  return <>
    <button className="btn-fluent btn-ghost apk-disclosure" aria-expanded={expanded}
      onClick={() => setExpanded(!expanded)}>
      {t('不可选文件', 'Excluded files')}<CountBadge value={files.length} /><ChevronDown aria-hidden="true" />
    </button>
    {expanded && <ul className="apk-files">{files.map(({ name, abi, reason }, index) => (
      <li key={index}>
        <bdi>{name}</bdi>
        <span>{abi && abi + ' · '}{exclusion(reason)}</span>
      </li>
    ))}</ul>}
  </>;
}

function evidence(abi: string | null) {
  if (!abi) return t('未标明架构 · 待检查', 'Architecture unspecified · Check required');
  if (abi === 'universal') return t('universal · 通用包', 'universal · All architectures');
  return abi + t(' · 匹配设备架构', ' · Matches device architecture');
}

export function ApkPicker({ detail, loading, failed, choice, select }: {
  detail?: Detail; loading: boolean; failed: boolean; choice?: string; select: (key: string) => void;
}) {
  if (loading || !detail?.apk) return null;
  const apk = usableApk(detail);
  const moved = detail.files?.moved_to;
  if (!failed && !apk && moved) return <p className="release-note">{movedNote(moved)}</p>;
  if (failed || !apk) return <p className="release-note">{t('无法核实此版本的文件，请刷新详情后重新选择。', 'Can\'t verify the files for this release. Refresh the details and select a file again.')}</p>;
  const selected = choice ?? apk.recommended;
  const { candidates, excluded } = apk;
  return <section className="apk-picker" aria-labelledby="apk-title">
    <h3 id="apk-title">{t('APK 选择', 'APK selection')}<CountBadge value={candidates.length} /></h3>
    <p className="caption">{apk.abis.length
      ? t('设备架构（按优先顺序）', 'Device ABIs in order of preference · ') + apk.abis.join(t('、', ', '))
      : t('无法读取设备架构，暂不匹配专用包。请刷新详情后再下载。', 'Can\'t read device ABIs to match a specific build. Refresh the details before downloading.')}</p>
    {!candidates.length ? (
      <p className="release-note">{detail.has_apk === false ? t('此版本未找到 APK', 'No APK found for this release') : t('此版本没有可选的独立 APK', 'No standalone APK available for this release')}
        {!!excluded.length && t('。', '. ') + Array.from(new Set(excluded.map(file => exclusion(file.reason)))).join(t('、', ', '))}</p>
    ) : <>
      {!apk.recommended && candidates.length > 1 &&
        <p className="caption">{t('同一版本有多个文件，请按文件名和渠道选择。', 'This release has several files. Choose by file name and distribution channel.')}</p>}
      <ul className="apk-options">
        {candidates.map(({ key, name, abi }) => (
          <li key={key}>
            <button className="btn-fluent btn-ghost option" aria-pressed={selected === key}
              onClick={() => select(key)}>
              <span>
                <bdi>{name}</bdi>
                <span>{evidence(abi)}{key === apk.recommended && t(' · 推荐', ' · Recommended')}</span>
              </span>
              <span className="apk-action">{selected === key ? shared('detail', 'asset_selected') : shared('detail', 'asset_select')}</span>
            </button>
          </li>
        ))}
      </ul>
      <p className="apk-package">{apk.package_name && apk.package_source
        ? <>{apk.package_source === 'official' ? t('官方目录包名', 'Official package name') : t('本地核对包名', 'Locally confirmed package name')} · <bdi>{apk.package_name}</bdi></>
        : t('缺少已确认的包名，仅可浏览，无法安装。', 'No confirmed package name. You can browse this release but can\'t install it.')}</p>
    </>}
    {/* The full file list states the same reasons. */}
    {!!excluded.length && !detail.files && <ExcludedFiles files={excluded} />}
  </section>;
}
