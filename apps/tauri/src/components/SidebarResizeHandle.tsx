import React, { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  DEFAULT_SIDEBAR_WIDTH,
  SIDEBAR_MAX_WIDTH,
  SIDEBAR_MIN_WIDTH,
  clampSidebarWidth,
  saveSidebarWidth,
} from '../services/sidebarWidth';
import { currentAppZoom } from '../utils/density';

/** 方向键每次调整的宽度。 */
const KEY_STEP = 10;

interface SidebarResizeHandleProps {
  width: number;
  onChange: (width: number) => void;
}

/** 侧栏右边缘的拖动手柄：拖动调宽，双击恢复默认宽度，左右方向键微调。松手后才保存。 */
export function SidebarResizeHandle({ width, onChange }: SidebarResizeHandleProps): React.ReactElement {
  const { t } = useTranslation();
  const drag = useRef<{ x: number; from: number; to?: number; zoom: number } | null>(null);
  const [dragging, setDragging] = useState(false);

  const finish = () => {
    const ended = drag.current;
    if (!ended) return;
    drag.current = null;
    setDragging(false);
    if (ended.to !== undefined) saveSidebarWidth(ended.to);
  };
  const commit = (next: number) => {
    const clamped = clampSidebarWidth(next);
    if (clamped === width) return;
    onChange(clamped);
    if (drag.current) drag.current.to = clamped;
    else saveSidebarWidth(clamped);
  };

  return (
    <div
      className={`sidebar-resize-handle ${dragging ? 'dragging' : ''}`}
      role="separator"
      aria-orientation="vertical"
      aria-label={t('sidebar.resize_label')}
      aria-valuenow={width}
      aria-valuemin={SIDEBAR_MIN_WIDTH}
      aria-valuemax={SIDEBAR_MAX_WIDTH}
      tabIndex={0}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.currentTarget.setPointerCapture?.(event.pointerId);
        drag.current = { x: event.clientX, from: width, zoom: currentAppZoom() };
        setDragging(true);
      }}
      onPointerMove={(event) => {
        const active = drag.current;
        if (!active) return;
        // 指针坐标是缩放后的像素，宽度是缩放前的
        const next = clampSidebarWidth(active.from + (event.clientX - active.x) / active.zoom);
        if (next === (active.to ?? active.from)) return;
        active.to = next;
        onChange(next);
      }}
      onPointerUp={finish}
      onPointerCancel={finish}
      onLostPointerCapture={finish}
      onDoubleClick={() => commit(DEFAULT_SIDEBAR_WIDTH)}
      onKeyDown={(event) => {
        const direction = event.key === 'ArrowLeft' ? -1 : event.key === 'ArrowRight' ? 1 : 0;
        if (!direction) return;
        event.preventDefault();
        commit(width + direction * KEY_STEP);
      }}
    />
  );
}
