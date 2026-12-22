import React from 'react';
import { CountBadge } from './CountBadge';

interface PageHeaderProps {
  title: string;
  /** 仅子页（如某个分类）传入，用于标识当前对象；一级页面只放文字标题。 */
  icon?: React.ReactNode;
  /** 标题角标；数据未就绪时传 `undefined` / `null`，不渲染。 */
  count?: number | null;
  subtitle?: string;
  /** 右侧动作区：按钮或页内搜索框。 */
  actions?: React.ReactNode;
}

/** 视图顶部的页面大标题：左侧标题、数量角标与副标题，右侧动作区。 */
export const PageHeader: React.FC<PageHeaderProps> = ({ title, icon, count, subtitle, actions }) => (
  <header className="page-header">
    <div className="page-header-main">
      <h2 className="page-title">
        {icon}
        <span>{title}</span>
        {typeof count === 'number' && <CountBadge value={count} />}
      </h2>
      {subtitle ? <p className="page-subtitle">{subtitle}</p> : null}
    </div>
    {actions ? <div className="page-header-actions">{actions}</div> : null}
  </header>
);
