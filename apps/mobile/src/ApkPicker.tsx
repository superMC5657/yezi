import { useEffect, useState } from 'react';
import { ChevronDown } from 'lucide-react';
import { CountBadge } from '../../tauri/src/components/CountBadge';
import type { ApkOptions, Detail } from './catalog';

const exclusions: Record<string, string> = {
  not_apk: '非 APK 文件',
  bundle: '非独立 APK 格式',
  split: '拆分包，需要其他文件',
  checksum: '校验或签名文件',
  debug: '调试或测试包',
  companion: '辅助程序',
  ambiguous_abi: '架构标记不明确',
  unsupported_abi: '设备未报告支持此架构',
  device_unknown: '无法核对设备架构',
  invalid_asset: '文件信息无效',
};

function ExcludedFiles({ files }: { files: ApkOptions['excluded'] }) {
  const [expanded, setExpanded] = useState(false);
  return <>
    <button className="btn-fluent btn-ghost apk-disclosure" aria-expanded={expanded}
      onClick={() => setExpanded(!expanded)}>
      不可选文件<CountBadge value={files.length} /><ChevronDown aria-hidden="true" />
    </button>
    {expanded && <ul className="apk-files">{files.map(({ name, abi, reason }, index) => (
      <li key={index}>
        <bdi>{name}</bdi>
        <span>{abi && abi + ' · '}{exclusions[reason] ?? '无法确认文件信息'}</span>
      </li>
    ))}</ul>}
  </>;
}

function evidence(abi: string | null) {
  if (!abi) return '未标明架构 · 待检查';
  if (abi === 'universal') return 'universal · 通用包';
  return abi + ' · 匹配设备架构';
}

export function ApkPicker({ detail, loading, failed }: {
  detail?: Detail; loading: boolean; failed: boolean;
}) {
  const [choice, setChoice] = useState<string>();
  const apk = detail?.apk;
  const usable = !failed && detail?.status === 'available' && !detail.is_stale && apk && !apk.incomplete;
  // Only Core's current keys can restore a choice. Filenames can be reused across releases.
  const current = usable && apk.candidates.some(file => file.key === choice);
  useEffect(() => {
    if (!loading && !current) setChoice(undefined);
  }, [loading, current]);

  if (loading || !apk) return null;
  if (!usable) return <p className="release-note">无法核实此版本的文件，请刷新详情后重新选择。</p>;
  const selected = current ? choice : apk.recommended;
  const { candidates, excluded } = apk;
  return <section className="apk-picker" aria-labelledby="apk-title">
    <h3 id="apk-title">APK 选择<CountBadge value={candidates.length} /></h3>
    <p className="caption">{apk.abis.length
      ? '设备架构（按优先顺序）' + apk.abis.join('、')
      : '无法读取设备架构，暂不匹配专用包。'}</p>
    {!candidates.length ? (
      <p className="release-note">{detail.has_apk === false ? '此版本未找到 APK' : '此版本没有可选的独立 APK'}
        {!!excluded.length && '。' + Array.from(new Set(excluded.map(file => exclusions[file.reason]))).join('、')}</p>
    ) : <>
      {!apk.recommended && candidates.length > 1 &&
        <p className="caption">同一版本有多个文件，请按文件名和渠道选择。</p>}
      <ul className="apk-options">
        {candidates.map(({ key, name, abi }) => (
          <li key={key}>
            <button className="btn-fluent btn-ghost option" aria-pressed={selected === key}
              onClick={() => setChoice(key)}>
              <span>
                <bdi>{name}</bdi>
                <span>{evidence(abi)}{key === apk.recommended && ' · 推荐'}</span>
              </span>
              <span className="apk-action">{selected === key ? '已选' : '选用'}</span>
            </button>
          </li>
        ))}
      </ul>
      <p className="apk-package">{apk.package_name && apk.package_source
        ? <>{apk.package_source === 'official' ? '官方目录包名' : '本地核对包名'} · <bdi>{apk.package_name}</bdi></>
        : '缺少已确认的包名，仅可浏览，无法安装。'}</p>
    </>}
    {!!excluded.length && <ExcludedFiles files={excluded} />}
  </section>;
}
