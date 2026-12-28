import React from 'react';
import { Search, X } from 'lucide-react';

export interface SearchBoxProps {
  query: string;
  onChange: (query: string) => void;
  /** 占位文案，同时作为输入框的可读标签。 */
  placeholder: string;
  clearLabel: string;
  className?: string;
}

/** 页内即时筛选输入框：有内容时在右侧显示清除按钮。 */
export const SearchBox: React.FC<SearchBoxProps> = ({
  query,
  onChange,
  placeholder,
  clearLabel,
  className = '',
}) => (
  <label className={`search-box ${className}`.trim()}>
    <Search size={13} strokeWidth={1.5} aria-hidden="true" />
    <input
      type="text"
      value={query}
      onChange={(e) => onChange(e.target.value)}
      placeholder={placeholder}
      aria-label={placeholder}
    />
    {query !== '' && (
      <button
        type="button"
        className="search-box-clear"
        onClick={() => onChange('')}
        title={clearLabel}
        aria-label={clearLabel}
      >
        <X size={12} strokeWidth={1.5} aria-hidden="true" />
      </button>
    )}
  </label>
);
