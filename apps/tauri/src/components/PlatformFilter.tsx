import React, { useCallback, useId, useRef, useState } from 'react';
import { Check, ChevronsUpDown, MonitorSmartphone } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import '../i18n';
import { PLATFORM_IDS, PLATFORM_META, type PlatformId } from '../lib/platformFilter';
import { CountBadge } from './CountBadge';
import { FlyoutMenu } from './FlyoutMenu';
import { PlatformIcon } from './icons/PlatformIcons';

/** 折叠侧栏里触发按钮很窄，面板用自己的宽度。 */
const COLLAPSED_PANEL_WIDTH = 204;

interface PlatformFilterProps {
  /** 空集合为有效状态：不选任何平台。 */
  selected: ReadonlySet<PlatformId>;
  onToggle: (id: PlatformId) => void;
  onReset: () => void;
  /** 当前视图数据集的平台分布；缺席时不显示数量。 */
  counts?: Record<PlatformId, number>;
  isCollapsed: boolean;
}

/** 平台筛选：平时收成一行，点开才列出各平台。筛选生效时这一行写出选中的平台并加底色。 */
export function PlatformFilter({ selected, onToggle, onReset, counts, isCollapsed }: PlatformFilterProps): React.ReactElement {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const panelId = useId();
  const close = useCallback(() => setOpen(false), []);

  // OS 名是专有名词无需翻译；虚拟 other 经 i18n 取“其他 / Other”。
  const labelOf = (id: PlatformId): string => (id === 'other' ? t('nav.platforms_other') : PLATFORM_META[id].label);
  const chosen = PLATFORM_IDS.filter((id) => selected.has(id));
  const isAll = chosen.length === PLATFORM_IDS.length;
  const summary = isAll
    ? t('nav.platforms_show_all')
    : chosen.length === 0
      ? t('nav.platforms_none')
      : chosen.map(labelOf).join(', ');
  const name = `${t('nav.groups.platforms')}: ${summary}`;

  return (
    <div
      className="platform-filter"
      onKeyDown={(event) => {
        if (event.key !== 'Escape' || !open) return;
        event.stopPropagation();
        triggerRef.current?.focus();
        close();
      }}
      onBlur={(event) => {
        if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) close();
      }}
    >
      <button
        ref={triggerRef}
        type="button"
        className={`nav-item platform-trigger ${isAll ? '' : 'is-filtered'}`}
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        aria-label={name}
        title={isCollapsed || !isAll ? name : undefined}
        onClick={() => setOpen((prev) => !prev)}
      >
        <span className="nav-icon">
          {chosen.length === 1 ? (
            <PlatformIcon platform={chosen[0]} />
          ) : (
            <MonitorSmartphone strokeWidth={1.5} aria-hidden="true" />
          )}
        </span>
        <span className="nav-label">{summary}</span>
        <ChevronsUpDown className="platform-trigger-chevron" strokeWidth={1.5} aria-hidden="true" />
      </button>
      <FlyoutMenu isOpen={open} onClose={close} align="left" width={isCollapsed ? COLLAPSED_PANEL_WIDTH : '100%'}>
        <div id={panelId} className="platform-panel" role="group" aria-label={t('nav.groups.platforms')}>
          <button type="button" className="flyout-item" aria-pressed={isAll} onClick={onReset}>
            <span className="flyout-item-icon">
              <MonitorSmartphone strokeWidth={1.5} aria-hidden="true" />
            </span>
            <span className="flyout-item-content">{t('nav.platforms_show_all')}</span>
            <PanelCheck visible={isAll} />
          </button>
          <div className="flyout-divider" />
          {PLATFORM_IDS.map((id) => {
            const checked = selected.has(id);
            const count = counts?.[id];
            const label = labelOf(id);
            return (
              <button
                key={id}
                type="button"
                role="checkbox"
                aria-checked={checked}
                aria-label={typeof count === 'number' ? `${label} ${count}` : label}
                data-platform-id={id}
                className="flyout-item"
                title={typeof count === 'number' ? t('nav.platforms_counts_hint') : undefined}
                onClick={() => onToggle(id)}
              >
                <span className="flyout-item-icon">
                  <PlatformIcon platform={id} />
                </span>
                <span className="flyout-item-content">{label}</span>
                {typeof count === 'number' && <CountBadge value={count} />}
                <PanelCheck visible={checked} />
              </button>
            );
          })}
        </div>
      </FlyoutMenu>
    </div>
  );
}

/** 勾选标记。未选中时保留位置，数量角标才能对齐成一列。 */
function PanelCheck({ visible }: { visible: boolean }): React.ReactElement {
  return (
    <span className="platform-panel-check" aria-hidden="true">
      {visible && <Check size={13} strokeWidth={1.5} />}
    </span>
  );
}
