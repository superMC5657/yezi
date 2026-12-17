import { cardTaskAction, useCardTaskPhase } from '../app/CardTaskStatus';
import React from 'react';
import { useTranslation } from 'react-i18next';
import '../i18n';
import { useCardInstallAction } from '../services/cardInstallActions';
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
  locallyAvailable?: boolean,
): InstallActionKind {
  if (isInstalled && isManaged === null) return 'unknown';
  if (!isInstalled && !(app.platforms && app.platforms.length > 0)) return 'detail';
  if (isInstalling) return 'installing';
  if (isManaged === true) return 'managed';
  return locallyAvailable === false ? 'detail' : 'get';
}

/** 打开详情与快速安装两个入口：卡片与主操作按钮整体传递。 */
export interface AppActionHandlers {
  onOpenDetail: (id: string) => void;
  onQuickInstall: (id: string) => void;
}

/** 应用主操作按钮的 class：secondary 紧凑档 + 最小宽度，已纳管时附加 `btn-installed` 弱化态。 */
export function installButtonClassName(managed: boolean): string {
  return `btn-fluent btn-secondary btn-compact btn-install${managed ? ' btn-installed' : ''}`;
}

/** 主操作不可点击的状态：纳管列表未加载或安装中。 */
export function isInstallActionDisabled(kind: InstallActionKind): boolean {
  return kind === 'unknown' || kind === 'installing';
}

/** 主操作的点击分流：`detail` / `managed` 打开详情，`get` 快速安装，其余不响应。 */
export function runInstallAction(kind: InstallActionKind, appId: string, actions: AppActionHandlers): void {
  if (kind === 'detail' || kind === 'managed') actions.onOpenDetail(appId);
  else if (kind === 'get') actions.onQuickInstall(appId);
}

interface InstallActionButtonProps {
  app: Pick<AppSummary, 'id' | 'name' | 'platforms'>;
  status: InstallStatus;
  actions: AppActionHandlers;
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

const INLINE_ROW = { display: 'inline-flex', alignItems: 'center', gap: '4px' } as const;

interface CompactActionView {
  /** 悬停提示与无障碍名称。 */
  label: string;
  content: React.ReactNode;
}

/** 卡片内的紧凑主操作按钮；点击不冒泡到外层可点击卡片。 */
export const InstallActionButton: React.FC<InstallActionButtonProps> = ({ app, status, actions }) => {
  const { t } = useTranslation();
  const phase = useCardTaskPhase(app.id);
  const phaseLabel = typeof phase === 'number' ? `${phase}%` : phase ? t(phase) : undefined;
  const normal = resolveInstallAction(app, status, useCardInstallAction(app.id));
  const kind = cardTaskAction(phase) ?? normal;
  const detailLabel = phaseLabel ?? t('app.view_details');
  const views: Record<InstallActionKind, CompactActionView> = {
    unknown: {
      label: t('app.loading'),
      content: (
        <span role="status" aria-label={t('app.loading')} style={{ ...INLINE_ROW, opacity: 0.65, cursor: 'default' }}>
          <span
            aria-hidden="true"
            className="skeleton-box"
            style={{ width: '46px', height: '10px', borderRadius: '3px', display: 'inline-block' }}
          />
        </span>
      ),
    },
    detail: {
      label: detailLabel,
      content: (
        <span style={INLINE_ROW}>
          <svg {...ICON_PROPS}>
            <path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z" />
            <circle cx="12" cy="12" r="3" />
          </svg>
          <span>{detailLabel}</span>
        </span>
      ),
    },
    installing: {
      label: phaseLabel ?? t('app.installing_app', { name: app.name }),
      content: (
        <span style={INLINE_ROW}>
          <span className="spinner-icon" style={{ width: '10px', height: '10px', borderWidth: '1.5px' }} />
          <span>{phaseLabel ?? t('app.installing')}</span>
        </span>
      ),
    },
    managed: {
      label: t('app.installed_details', { name: app.name }),
      content: (
        <>
          <svg {...ICON_PROPS}>
            <polyline points="20 6 9 17 4 12" />
          </svg>
          <span>{t('app.installed')}</span>
        </>
      ),
    },
    get: {
      label: t('app.get_app', { name: app.name }),
      content: (
        <>
          <svg {...ICON_PROPS}>
            <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
            <polyline points="7 10 12 15 17 10" />
            <line x1="12" y1="15" x2="12" y2="3" />
          </svg>
          <span>{t('app.get')}</span>
        </>
      ),
    },
  };
  const { label, content } = views[kind];

  return (
    <button
      className={installButtonClassName(kind === 'managed')}
      data-badge={kind === 'unknown' || kind === 'managed' ? kind : 'none'}
      disabled={isInstallActionDisabled(kind)}
      aria-busy={isInstallActionDisabled(kind) || undefined}
      onClick={(e) => {
        e.stopPropagation();
        runInstallAction(kind, app.id, actions);
      }}
      title={label}
      aria-label={label}
    >
      {content}
    </button>
  );
};
