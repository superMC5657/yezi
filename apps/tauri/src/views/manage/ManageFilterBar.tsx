import React from 'react';
import { CountBadge } from '../../components/CountBadge';
import { SearchBox, type SearchBoxProps } from '../../components/SearchBox';

export interface ManageFilterTab<T extends string = string> {
  id: T;
  label: string;
  count?: number;
}

interface ManageFilterBarProps<T extends string = string> {
  tabs?: ManageFilterTab<T>[];
  activeTab?: T;
  onTabChange?: (id: T) => void;
  tabsAriaLabel?: string;
  search?: Omit<SearchBoxProps, 'className'>;
  rightExtra?: React.ReactNode;
}

/** 管理工作台控制带：左侧为下划线状态筛选标签，右侧为可选扩展控件与筛选输入框。 */
export function ManageFilterBar<T extends string = string>({
  tabs,
  activeTab,
  onTabChange,
  tabsAriaLabel,
  search,
  rightExtra,
}: ManageFilterBarProps<T>): React.ReactElement {
  const hasTabs = Array.isArray(tabs) && tabs.length > 0 && typeof onTabChange === 'function';
  const hasRight = Boolean(rightExtra) || Boolean(search);

  return (
    <div className="manage-controls-bar">
      {hasTabs ? (
        <div className="manage-filter-tabs" role="tablist" aria-label={tabsAriaLabel}>
          {tabs.map((tab) => {
            const isActive = activeTab === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                role="tab"
                aria-selected={isActive}
                className={`manage-filter-tab ${isActive ? 'active' : ''}`.trim()}
                onClick={() => onTabChange(tab.id)}
              >
                <span>{tab.label}</span>
                {typeof tab.count === 'number' && <CountBadge value={tab.count} active={isActive} />}
              </button>
            );
          })}
        </div>
      ) : (
        <div />
      )}

      {hasRight && (
        <div className="manage-controls-right">
          {rightExtra}
          {search && <SearchBox {...search} />}
        </div>
      )}
    </div>
  );
}
