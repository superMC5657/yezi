import React from 'react';
import { useTranslation } from 'react-i18next';
import '../i18n';
import type { AppSummary } from '../types';

/** 一个应用的安装相关状态，卡片与主操作按钮之间整体传递。 */
export interface InstallStatus {
  isInstalled: boolean;
  /** 已纳管状态：`null` 表示列表尚未加载。 */
  isManaged: boolean | null;
  isInstalling?: boolean;
}

/**
 * 应用主操作：
 * - `unknown`：已安装但纳管列表未加载，中性占位，不可交互；
 * - `detail`：未安装且平台为空（加载中或已确认 Other），不承诺安装，降级为"查看详情"；
 * - `installing`：安装中，不可交互；
 * - `managed`：已纳管，点击打开详情；
 * - `get`：获取（含已安装但未纳管），点击快速安装。
 */
export type InstallActionKind = 'unknown' | 'detail' | 'installing' | 'managed' | 'get';

/** 应用主操作的唯一判定，行卡片、货架卡片与精选顶部大卡共用。 */
export function resolveInstallAction(
  app: Pick<AppSummary, 'platforms'>,
  { isInstalled, isManaged, isInstalling = false }: InstallStatus,
): InstallActionKind {
  if (isInstalled && isManaged === null) return 'unknown';
  if (!isInstalled && !(app.platforms && app.platforms.length > 0)) return 'detail';
  if (isInstalling) return 'installing';
  if (isManaged === true) return 'managed';
  return 'get';
}

/** 主操作的点击分流：`detail` / `managed` 打开详情，`get` 快速安装，其余不响应。 */
export function runInstallAction(
  kind: InstallActionKind,
  appId: string,
  onOpenDetail: (id: string) => void,
  onQuickInstall: (id: string) => void,
): void {
  if (kind === 'detail' || kind === 'managed') onOpenDetail(appId);
  else if (kind === 'get') onQuickInstall(appId);
}

interface InstallActionButtonProps {
  app: Pick<AppSummary, 'id' | 'name' | 'platforms'>;
  status: InstallStatus;
  onOpenDetail: (id: string) => void;
  onQuickInstall: (id: string) => void;
}

const ICON_PROPS = {
  width: 12,
  height: 12,
  viewBox: '0 0 24 24',
  fill: 'none',
  stroke: 'currentColor',
  strokeWidth: 1.5,
  strokeLinecap: 'round',
  strokeLinejoin: 'round',
} as const;

/** 卡片内的紧凑主操作按钮；点击不冒泡到外层可点击卡片。 */
export const InstallActionButton: React.FC<InstallActionButtonProps> = ({ app, status, onOpenDetail, onQuickInstall }) => {
  const { t } = useTranslation();
  const kind = resolveInstallAction(app, status);
  const detailLabel = t('app.view_details');
  const label = {
    unknown: t('app.loading'),
    detail: detailLabel,
    installing: t('app.installing_app', { name: app.name }),
    managed: t('app.installed_details', { name: app.name }),
    get: t('app.get_app', { name: app.name }),
  }[kind];

  return (
    <button
      className={`btn-install ${kind === 'managed' ? 'btn-installed' : ''}`}
      data-badge={kind === 'unknown' ? 'unknown' : kind === 'managed' ? 'managed' : 'none'}
      disabled={kind === 'unknown' || kind === 'installing'}
      onClick={(e) => {
        e.stopPropagation();
        runInstallAction(kind, app.id, onOpenDetail, onQuickInstall);
      }}
      title={label}
      aria-label={label}
      style={kind === 'installing' ? { opacity: 0.8, cursor: 'not-allowed' } : undefined}
    >
      {kind === 'unknown' ? (
        <span role="status" aria-label={t('app.loading')} style={{ display: 'inline-flex', alignItems: 'center', gap: '4px', opacity: 0.65, cursor: 'default' }}>
          <span
            aria-hidden="true"
            className="skeleton-box"
            style={{ width: '46px', height: '10px', borderRadius: '3px', display: 'inline-block' }}
          />
        </span>
      ) : kind === 'detail' ? (
        <span style={{ display: 'inline-flex', alignItems: 'center', gap: '4px' }}>
          <svg {...ICON_PROPS}>
            <path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z" />
            <circle cx="12" cy="12" r="3" />
          </svg>
          <span>{detailLabel}</span>
        </span>
      ) : kind === 'installing' ? (
        <span style={{ display: 'inline-flex', alignItems: 'center', gap: '4px' }}>
          <span className="spinner-icon" style={{ width: '10px', height: '10px', borderWidth: '1.5px' }} />
          <span>{t('app.installing')}</span>
        </span>
      ) : kind === 'managed' ? (
        <>
          <svg {...ICON_PROPS}>
            <polyline points="20 6 9 17 4 12" />
          </svg>
          <span>{t('app.installed')}</span>
        </>
      ) : (
        <>
          <svg {...ICON_PROPS}>
            <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
            <polyline points="7 10 12 15 17 10" />
            <line x1="12" y1="15" x2="12" y2="3" />
          </svg>
          <span>{t('app.get')}</span>
        </>
      )}
    </button>
  );
};
