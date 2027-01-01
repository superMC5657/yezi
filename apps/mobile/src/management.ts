import { useEffect, useState } from 'react';
import { packageVersionCode } from './useDownloads';
import type { PackageInfo } from './useInstalls';
import { t } from './i18n';

export function packageVersion(row: PackageInfo) {
  return [row.version_name, packageVersionCode(row.version_code)].filter(Boolean).join(' ');
}

export function managementMessage(error: unknown) {
  switch (error) {
    case 'not_visible': return t('系统限制了包查询，暂时无法核对应用。', 'Android restricted the package query. Can\'t verify this app yet.');
    case 'not_installed': return t('设备上没有找到此应用。', 'App not found on this device.');
    case 'unlinked': return t('请先在项目详情中关联设备上的应用。', 'Link the installed app on its project page first.');
    case 'conflict': return t('项目与应用的对应关系不明确，无法继续。', 'Can\'t determine which app belongs to this project.');
    case 'same_version': return t('版本码与已安装的应用相同，无需更新。', 'This version code matches the installed app. No update needed.');
    case 'downgrade': return t('版本码低于已安装的应用，无法降级。', 'This version code is lower than the installed app\'s. Downgrades aren\'t supported.');
    case 'signature': return t('无法确认签名兼容，已停止操作。', 'Can\'t confirm signature compatibility. Action stopped.');
    case 'source_changed': return t('发布仓已变更，请重新核对来源。', 'Release repository changed. Check the source again.');
    case 'selection_changed': return t('文件选择已失效，请刷新详情后重新选择。', 'File selection expired. Refresh the details and select a file again.');
    case 'stale': return t('应用信息已变更，请重新核对。', 'App details have changed. Check again.');
    case 'already_started': return t('应用已有任务，请先核对原任务的结果。', 'This app already has an active task. Check its result first.');
    case 'storage_failed': return t('无法保存应用信息，请检查可用空间。', 'Can\'t save app details. Check available storage.');
    case 'unavailable': return t('系统暂时无法处理此请求。', 'Android can\'t handle this request right now.');
  }
}

// A preview belongs to this prompt only. History contains no reusable consent.
export function usePreview<T extends { id: string }>(key: string | undefined, read: (key: string) => Promise<T>) {
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState<{ key: string; attempt: number; preview?: T; error?: () => string }>();
  useEffect(() => {
    if (!key) return;
    let current = true;
    read(key).then(preview => {
      if (!preview?.id) throw 'unavailable';
      if (current) setResult({ key, attempt, preview });
    }).catch(reason => {
      if (current) setResult({ key, attempt, error: () => managementMessage(reason) ?? t('无法核对应用信息。', 'Can\'t verify app details.') });
    });
    return () => { current = false; };
  }, [key, read, attempt]);
  const latest = key && result?.key === key && result.attempt === attempt ? result : undefined;
  return { preview: latest?.preview, error: latest?.error?.(), retry: () => setAttempt(n => n + 1) };
}
