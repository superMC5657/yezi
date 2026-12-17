import { cardTaskAction, useCardTaskPhase } from '../../app/CardTaskStatus';
import React from 'react';
import { useCardInstallAction } from '../../services/cardInstallActions';
import { useTranslation } from 'react-i18next';
import { Award, Eye, History, Play, ThumbsDown, Zap } from 'lucide-react';
import { AppIcon } from '../../components/AppIcon';
import {
  isInstallActionDisabled,
  resolveInstallAction,
  runInstallAction,
  type AppActionHandlers,
  type InstallActionKind,
  type InstallStatus,
} from '../../components/InstallActionButton';
import { StarTag } from '../../components/StarTag';
import { VerifiedBadge, resolveVerifiedBadgeVariant } from '../../components/VerifiedBadge';
import { cardActivationKeyDown, cardDescription } from '../../components/cardDisplay';
import type { AppSummary, FeedbackScope } from '../../types';
import { categoryName } from './reasons';

interface HeroBannerProps {
  app: AppSummary;
  /** 卡片顶部的区块标题（今日为你 / 今日精选）。 */
  eyebrow: string;
  reasonText?: string;
  install: InstallStatus;
  actions: AppActionHandlers;
  onDismiss?: (app: AppSummary, scope: FeedbackScope) => void;
}

/** 精选页顶部宽卡：左侧文字与操作，右侧大图标；整卡可点击打开详情。 */
export const HeroBanner: React.FC<HeroBannerProps> = ({
  app,
  eyebrow,
  reasonText,
  install,
  actions,
  onDismiss,
}) => {
  const { t, i18n } = useTranslation();
  const desc = cardDescription(app, i18n.language, t('trends.no_desc'));
  const badge = resolveVerifiedBadgeVariant(app);
  const category = categoryName(t, app.category);
  const openDetailAction = t('installed.open_app_detail');
  const phase = useCardTaskPhase(app.id);
  const phaseLabel = typeof phase === 'number' ? `${phase}%` : phase ? t(phase) : undefined;
  const normal = resolveInstallAction(app, install, useCardInstallAction(app.id));
  const action = cardTaskAction(phase) ?? normal;
  const { onOpenDetail } = actions;
  const spinner = (label: string) => (
    <span style={{ display: 'inline-flex', alignItems: 'center', gap: '6px' }}>
      <span className="spinner-icon" style={{ width: '12px', height: '12px', borderWidth: '1.5px' }} />
      <span>{label}</span>
    </span>
  );
  const actionContent: Record<InstallActionKind, React.ReactNode> = {
    unknown: spinner(t('app.loading')),
    installing: spinner(phaseLabel ?? t('app.installing')),
    managed: (
      <>
        <Play size={14} strokeWidth={1.5} aria-hidden="true" />
        <span>{t('featured.ready_open')}</span>
      </>
    ),
    detail: (
      <>
        <Eye size={14} strokeWidth={1.5} aria-hidden="true" />
        <span>{phaseLabel ?? t('app.view_details')}</span>
      </>
    ),
    get: (
      <>
        <Zap size={14} strokeWidth={1.5} aria-hidden="true" />
        <span>{t('app.install')}</span>
      </>
    ),
  };
  return (
    <div
      className="hero-banner featured-hero"
      data-testid="featured-hero"
      onClick={() => onOpenDetail(app.id)}
      onKeyDown={cardActivationKeyDown(() => onOpenDetail(app.id))}
      role="button"
      tabIndex={0}
      aria-label={t('app.icon_action_label', { name: app.name, action: openDetailAction })}
    >
      <div className="hero-content">
        <p className="featured-hero-eyebrow">
          <Award size={12} strokeWidth={1.5} aria-hidden="true" />
          <span>{eyebrow}</span>
        </p>
        <h2 className="hero-title">
          <span>{app.name}</span>
          <span className="featured-hero-category"> · {category}</span>
          {badge && <VerifiedBadge size="sm" variant={badge} />}
        </h2>
        <p className="hero-desc">{desc}</p>
        {reasonText && (
          <p className="featured-hero-reason" data-testid="featured-hero-reason">
            <History size={12} strokeWidth={1.5} aria-hidden="true" />
            <span>{reasonText}</span>
          </p>
        )}
        <div className="hero-actions">
          <button
            type="button"
            className={`btn-fluent ${action === 'get' ? 'btn-primary' : 'btn-secondary'}`}
            data-testid="featured-hero-action"
            data-action={action}
            disabled={isInstallActionDisabled(action)}
            onClick={(e) => {
              e.stopPropagation();
              runInstallAction(action, app.id, actions);
            }}
          >
            {actionContent[action]}
          </button>
          {onDismiss && (
            <button
              type="button"
              className="btn-fluent btn-ghost"
              data-testid={`dismiss-app-${app.id}`}
              onClick={(e) => {
                e.stopPropagation();
                onDismiss(app, 'app');
              }}
            >
              <ThumbsDown size={14} strokeWidth={1.5} aria-hidden="true" />
              <span>{t('featured.feedback.not_interested')}</span>
            </button>
          )}
          <StarTag stars={app.stars} testId="featured-hero-stars" />
        </div>
      </div>
      <div className="hero-visual">
        <div className="hero-icon-card">
          <AppIcon
            icon={app.icon}
            name={app.name}
            appId={app.id}
            style={{ width: '100%', height: '100%', borderRadius: 'inherit' }}
            loading="eager"
          />
        </div>
      </div>
    </div>
  );
};
