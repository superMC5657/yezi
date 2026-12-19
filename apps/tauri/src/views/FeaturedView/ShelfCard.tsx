import React from 'react';
import { useTranslation } from 'react-i18next';
import { AppIconFrame } from '../../components/AppIconFrame';
import { FeedbackMenu } from '../../components/FeedbackMenu';
import { InstallActionButton, type AppActionHandlers, type InstallStatus } from '../../components/InstallActionButton';
import { StarTag } from '../../components/StarTag';
import { VerifiedBadge, resolveVerifiedBadgeVariant } from '../../components/VerifiedBadge';
import { cardActivationKeyDown, cardDescription } from '../../components/cardDisplay';
import type { AppSummary, FeedbackScope } from '../../types';
import { categoryName } from './reasons';

/** 每个推荐货架展示的卡片数，与后端 `SHELF_SIZE` 一致（`shelfSize.parity.test.ts` 校验）。 */
export const SHELF_CARD_MAX = 4;

interface ShelfCardProps {
  app: AppSummary;
  /** 已格式化的推荐理由，缺席不渲染。 */
  reasonText?: string;
  install: InstallStatus;
  /** 首屏卡片传入 true（图标 eager）。 */
  eager?: boolean;
  actions: AppActionHandlers;
  /** 推荐负反馈入口，缺席不渲染右上角菜单。 */
  onDismiss?: (app: AppSummary, scope: FeedbackScope) => void;
}

/** 精选页推荐货架卡片：纵向排布，整卡可点击打开详情，主操作与反馈菜单不冒泡。 */
export const ShelfCard = React.memo(function ShelfCard({
  app,
  reasonText,
  install,
  eager = false,
  actions,
  onDismiss,
}: ShelfCardProps) {
  const { t, i18n } = useTranslation();
  const { onOpenDetail } = actions;
  const desc = cardDescription(app, i18n.language, t('trends.no_desc'));
  const category = categoryName(t, app.category);
  const badge = resolveVerifiedBadgeVariant(app);

  return (
    <div
      className="featured-shelf-card"
      data-testid={`shelf-card-${app.id}`}
      role="button"
      tabIndex={0}
      onClick={() => onOpenDetail(app.id)}
      onKeyDown={cardActivationKeyDown(() => onOpenDetail(app.id))}
    >
      <div className="featured-shelf-card-top">
        <AppIconFrame
          size="lg"
          icon={app.icon}
          name={app.name}
          appId={app.id}
          loading={eager ? 'eager' : 'lazy'}
        />
        <div className="featured-shelf-card-meta">
          <div className="app-title">
            <span className="app-name" title={app.name}>{app.name}</span>
            {badge && <VerifiedBadge size="sm" variant={badge} />}
          </div>
          <span className="featured-shelf-card-sub">
            {app.owner} · {category}
          </span>
        </div>
        {onDismiss && <FeedbackMenu app={app} categoryLabel={category} onDismiss={onDismiss} />}
      </div>
      <p className="featured-shelf-card-desc">{desc}</p>
      {reasonText && <p className="featured-shelf-card-reason">{reasonText}</p>}
      <div className="featured-shelf-card-foot">
        <StarTag stars={app.stars} />
        <InstallActionButton app={app} status={install} actions={actions} />
      </div>
    </div>
  );
}, (a, b) =>
  a.app === b.app && a.reasonText === b.reasonText && a.eager === b.eager && a.onDismiss === b.onDismiss &&
  a.install.isInstalled === b.install.isInstalled && a.install.isManaged === b.install.isManaged &&
  a.install.isInstalling === b.install.isInstalling && a.actions.onOpenDetail === b.actions.onOpenDetail &&
  a.actions.onQuickInstall === b.actions.onQuickInstall,
);
