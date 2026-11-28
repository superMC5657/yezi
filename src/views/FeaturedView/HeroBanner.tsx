import React from 'react';
import { useTranslation } from 'react-i18next';
import { Eye, Play, Sparkles, ThumbsDown, Zap } from 'lucide-react';
import { AppIcon } from '../../components/AppIcon';
import { AppIconFrame } from '../../components/AppIconFrame';
import { resolveInstallAction, runInstallAction, type InstallStatus } from '../../components/InstallActionButton';
import { StarTag } from '../../components/StarTag';
import { VerifiedBadge, resolveVerifiedBadgeVariant } from '../../components/VerifiedBadge';
import { cardActivationKeyDown, cardDescription } from '../../components/cardDisplay';
import type { AppSummary, FeedbackScope } from '../../types';
import { categoryName } from './reasons';

/** 顶部大卡右侧"同类"小图标数量。 */
export const HERO_PEER_MAX = 3;

/** 分类按后端口径比较：去首尾空白、忽略大小写。 */
const categoryKey = (category: string) => category.trim().toLowerCase();

/** 与 `app` 同分类、星数最高的应用（不含自身），供顶部大卡右侧"同类"小图标使用。 */
export function pickHeroPeers(app: AppSummary, apps: Iterable<AppSummary>): AppSummary[] {
  const selfId = app.id.toLowerCase();
  const category = categoryKey(app.category);
  const peers: AppSummary[] = [];
  for (const a of apps) {
    if (categoryKey(a.category) === category && a.id.toLowerCase() !== selfId) peers.push(a);
  }
  return peers.sort((a, b) => b.stars - a.stars).slice(0, HERO_PEER_MAX);
}

interface HeroBannerProps {
  app: AppSummary;
  /** 卡片顶部的区块标题（今日为你 / 今日精选）。 */
  eyebrow: string;
  reasonText?: string;
  peers: AppSummary[];
  install: InstallStatus;
  onOpenDetail: (id: string) => void;
  onQuickInstall: (id: string) => void;
  onDismiss?: (app: AppSummary, scope: FeedbackScope) => void;
}

/** 精选页顶部宽卡：左侧文字与操作，右侧大图标 + 同类小图标；整卡可点击打开详情。 */
export const HeroBanner: React.FC<HeroBannerProps> = ({
  app,
  eyebrow,
  reasonText,
  peers,
  install,
  onOpenDetail,
  onQuickInstall,
  onDismiss,
}) => {
  const { t, i18n } = useTranslation();
  const desc = cardDescription(app, i18n.language, t('trends.no_desc'));
  const badge = resolveVerifiedBadgeVariant(app);
  const category = categoryName(t, app.category);
  const openDetailAction = t('installed.open_app_detail');
  const action = resolveInstallAction(app, install);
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
          <Sparkles size={12} aria-hidden="true" />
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
            <Sparkles size={12} aria-hidden="true" />
            <span>{reasonText}</span>
          </p>
        )}
        <div className="hero-actions">
          <button
            type="button"
            className={`btn-fluent ${action === 'get' ? 'btn-primary' : 'btn-secondary'}`}
            data-testid="featured-hero-action"
            data-action={action}
            disabled={action === 'unknown' || action === 'installing'}
            onClick={(e) => {
              e.stopPropagation();
              runInstallAction(action, app.id, onOpenDetail, onQuickInstall);
            }}
          >
            {action === 'unknown' || action === 'installing' ? (
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: '6px' }}>
                <span className="spinner-icon" style={{ width: '12px', height: '12px', borderWidth: '1.5px' }} />
                <span>{action === 'installing' ? t('app.installing') : t('app.loading')}</span>
              </span>
            ) : action === 'managed' ? (
              <>
                <Play size={14} aria-hidden="true" />
                <span>{t('featured.ready_open')}</span>
              </>
            ) : action === 'detail' ? (
              <>
                <Eye size={14} aria-hidden="true" />
                <span>{t('app.view_details')}</span>
              </>
            ) : (
              <>
                <Zap size={14} aria-hidden="true" />
                <span>{t('app.install')}</span>
              </>
            )}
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
              <ThumbsDown size={14} aria-hidden="true" />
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
            iconBg={app.icon_bg}
            style={{ width: '100%', height: '100%', borderRadius: 'inherit' }}
            loading="eager"
          />
        </div>
        {peers.length > 0 && (
          <div className="featured-hero-peers" data-testid="featured-hero-peers">
            <span className="featured-hero-peers-label">{t('detail.similar.reason_category', { category })}</span>
            {peers.map((p) => (
              <button
                key={p.id}
                type="button"
                className="featured-hero-peer"
                data-testid={`featured-hero-peer-${p.id}`}
                title={p.name}
                aria-label={t('app.icon_action_label', { name: p.name, action: openDetailAction })}
                onClick={(e) => {
                  e.stopPropagation();
                  onOpenDetail(p.id);
                }}
              >
                <AppIconFrame icon={p.icon} name={p.name} appId={p.id} iconBg={p.icon_bg} size="sm" loading="eager" />
              </button>
            ))}
          </div>
        )}
      </div>
    </div>
  );
};
