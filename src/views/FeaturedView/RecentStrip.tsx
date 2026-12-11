import React from 'react';
import { useTranslation } from 'react-i18next';
import { Eye, Trash2 } from 'lucide-react';
import { AppIconFrame } from '../../components/AppIconFrame';
import type { AppSummary } from '../../types';

interface RecentStripProps {
  apps: AppSummary[];
  onOpenDetail: (id: string) => void;
  onClear?: () => void;
}

/** 「继续查看」横向图标条：单行可横向滚动，每项为图标 + 单行名称，点击打开详情。 */
export const RecentStrip: React.FC<RecentStripProps> = ({ apps, onOpenDetail, onClear }) => {
  const { t } = useTranslation();
  const title = t('featured.recent');
  const openDetailAction = t('installed.open_app_detail');
  return (
    <section className="featured-recent-section" data-testid="featured-recent">
      <div className="section-header">
        <h3 className="section-title">
          <Eye size={16} strokeWidth={1.5} aria-hidden="true" />
          <span>{title}</span>
        </h3>
        {onClear && (
          <button
            type="button"
            className="btn-fluent btn-secondary btn-sm"
            data-testid="featured-clear-recent"
            onClick={onClear}
            aria-label={t('featured.clear_recent')}
            title={t('featured.clear_recent')}
          >
            <Trash2 size={12} strokeWidth={1.5} aria-hidden="true" />
            <span>{t('featured.clear_recent')}</span>
          </button>
        )}
      </div>
      {/* 容器可聚焦，便于键盘横向滚动；滚动条隐藏，逐项 Tab 聚焦时把该项滚入可见区。 */}
      <ul className="featured-recent-strip" tabIndex={0} aria-label={title} data-testid="featured-recent-strip">
        {apps.map((app) => (
          <li key={app.id} className="featured-recent-item">
            <button
              type="button"
              className="featured-recent-button"
              data-testid={`featured-recent-item-${app.id}`}
              title={app.name}
              aria-label={t('app.icon_action_label', { name: app.name, action: openDetailAction })}
              onClick={() => onOpenDetail(app.id)}
              onFocus={(e) => e.currentTarget.scrollIntoView?.({ block: 'nearest', inline: 'nearest' })}
            >
              <AppIconFrame icon={app.icon} name={app.name} appId={app.id} size="md" />
              <span className="featured-recent-name">{app.name}</span>
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
};
