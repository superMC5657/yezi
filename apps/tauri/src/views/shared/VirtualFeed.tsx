import { defaultRangeExtractor, useVirtualizer } from '@tanstack/react-virtual';
import { useCallback, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';

const VIRTUALIZE_ABOVE = 40;
const OVERSCAN = 5;
const TABBABLE = 'button, a[href], input:not([type="hidden"]), select, textarea, [tabindex], [contenteditable="true"]';

// The positioned .content-area ends the offset chain. Layout offsets use the
// same units as scrollTop, even when CSS zoom scales the viewport rectangles.
function feedOffset(node: HTMLElement, root: HTMLElement): number {
  let offset = node.offsetTop;
  for (let parent = node.offsetParent; parent instanceof HTMLElement && parent !== root; parent = parent.offsetParent) {
    offset += parent.offsetTop + parent.clientTop;
  }
  return offset;
}

interface VirtualFeedProps<T> {
  items: readonly T[];
  rowKey: (row: T) => string;
  renderRow: (row: T, index: number) => ReactNode;
  className?: string;
  testId?: string;
  estimateSize?: number;
  gap?: number;
  keepMountedKeys?: readonly (string | null | undefined)[];
}

/** Rows stay in normal flow so flyouts, outline, width and the external page sentinel retain their layout. */
export function VirtualFeed<T>({
  items, rowKey, renderRow, className = 'app-grid', testId, estimateSize = 48, gap = 2, keepMountedKeys,
}: VirtualFeedProps<T>) {
  const list = useRef<HTMLDivElement>(null);
  const [geometry, setGeometry] = useState<{ root: HTMLElement | null; margin: number }>();
  const large = items.length > VIRTUALIZE_ABOVE;

  useLayoutEffect(() => {
    if (!large) {
      setGeometry(undefined);
      return;
    }
    const node = list.current;
    const root = node?.closest<HTMLElement>('.content-area') ?? null;
    if (!node || !root) {
      setGeometry({ root: null, margin: 0 });
      return;
    }
    const measure = () => {
      const scrollRoot = root.clientHeight > 0 ? root : null;
      const margin = scrollRoot ? feedOffset(node, scrollRoot) : 0;
      setGeometry((prev) => prev?.root === scrollRoot && prev.margin === margin ? prev : { root: scrollRoot, margin });
    };
    measure();
    // The list can start below headers, filters, or another independently measured list.
    const observer = typeof ResizeObserver === 'undefined' ? undefined : new ResizeObserver(measure);
    let ancestor: HTMLElement | null = node;
    while (ancestor && ancestor !== root) {
      observer?.observe(ancestor);
      for (let sibling = ancestor.previousElementSibling; sibling; sibling = sibling.previousElementSibling) {
        observer?.observe(sibling);
      }
      ancestor = ancestor.parentElement;
    }
    observer?.observe(root);
    return () => observer?.disconnect();
  }, [large]);

  const [focusedKey, setFocusedKey] = useState<string>();
  const [pendingFocus, setPendingFocus] = useState<{ key: string; backward: boolean }>();
  const indexByKey = useMemo(() => new Map(items.map((item, index) => [rowKey(item), index])), [items, rowKey]);
  const rangeExtractor = useCallback((range: Parameters<typeof defaultRangeExtractor>[0]) => {
    const indexes = new Set(defaultRangeExtractor(range));
    // The last opener must remain connected while a modal temporarily owns focus.
    for (const key of [focusedKey, pendingFocus?.key, ...(keepMountedKeys ?? [])]) {
      const index = key == null ? undefined : indexByKey.get(key);
      if (index !== undefined) indexes.add(index);
    }
    return Array.from(indexes).sort((a, b) => a - b);
  }, [focusedKey, pendingFocus, keepMountedKeys, indexByKey]);
  const enabled = large && !!geometry?.root;
  const root = geometry?.root ?? null;
  const getScrollElement = useCallback(() => root, [root]);
  const getItemKey = useCallback((index: number) => rowKey(items[index]), [items, rowKey]);
  const rowEstimate = useCallback(() => estimateSize, [estimateSize]);
  const virtualizer = useVirtualizer({
    count: items.length,
    enabled,
    getScrollElement,
    getItemKey,
    estimateSize: rowEstimate,
    overscan: OVERSCAN,
    gap,
    scrollMargin: geometry?.margin ?? 0,
    rangeExtractor,
    useFlushSync: false,
  });

  const virtual = virtualizer.getVirtualItems();
  const totalSize = virtualizer.getTotalSize();
  useLayoutEffect(() => {
    if (!pendingFocus || !list.current) return;
    const index = indexByKey.get(pendingFocus.key);
    const row = list.current.querySelector<HTMLElement>(`[data-feed-index="${index}"]`);
    if (!row) return;
    const targets = Array.from(row.querySelectorAll<HTMLElement>(TABBABLE)).filter(
      (el) => el.tabIndex >= 0 && !el.matches(':disabled') &&
        !el.closest('[hidden], [inert], [aria-hidden="true"]') && el.getClientRects().length > 0,
    );
    const target = pendingFocus.backward ? targets.at(-1) : targets[0];
    // A row with no enabled controls can still be reached/reviewed without dropping focus to the body.
    (target ?? row).focus();
    setPendingFocus(undefined);
  }, [pendingFocus, indexByKey, virtual]);

  const row = (index: number) => {
    const item = items[index];
    return (
      <div
        key={rowKey(item)}
        className="virtual-feed-row"
        data-feed-index={index}
        data-first={index === 0 ? '' : undefined}
        data-last={index === items.length - 1 ? '' : undefined}
        ref={enabled ? virtualizer.measureElement : undefined}
        data-index={index}
        tabIndex={-1}
        style={{ marginBlockEnd: index < items.length - 1 ? gap : undefined }}
      >
        {renderRow(item, index)}
      </div>
    );
  };

  const span = (first: number, last: number, size: number) => (
    <div
      // Keep the leading spacer mounted as its end moves with the viewport.
      key={`gap:${first}`}
      data-virtual-gap
      tabIndex={0}
      style={{ height: Math.max(0, size), flexShrink: 0, pointerEvents: 'none' }}
      onFocus={(event) => {
        const previous = event.relatedTarget;
        const backward = previous instanceof Node &&
          !!(event.currentTarget.compareDocumentPosition(previous) & Node.DOCUMENT_POSITION_FOLLOWING);
        setPendingFocus({ key: rowKey(items[backward ? last : first]), backward });
      }}
    />
  );

  const nodes: ReactNode[] = [];
  if (!enabled || virtual.length === 0) {
    // Keep the already mounted small list (including focus) while the first
    // scroll measurement arrives. Its estimated tail preserves scroll extent.
    const count = large && (!geometry || enabled) ? VIRTUALIZE_ABOVE : items.length;
    for (let index = 0; index < count; index++) nodes.push(row(index));
    if (count < items.length) {
      nodes.push(span(count, items.length - 1, (items.length - count) * (estimateSize + gap) - gap));
    }
  } else {
    let index = 0;
    let position = geometry?.margin ?? 0;
    for (const item of virtual) {
      if (item.index > index) nodes.push(span(index, item.index - 1, item.start - position));
      nodes.push(row(item.index));
      index = item.index + 1;
      position = item.end + gap;
    }
    if (index < items.length) {
      nodes.push(span(index, items.length - 1, totalSize + (geometry?.margin ?? 0) - position));
    }
  }

  return (
    <div
      ref={list}
      // WebKit can clamp scrollTop between removing old spacers and inserting new ones.
      style={enabled ? { minHeight: totalSize } : undefined}
      className={`${className} virtual-feed`}
      data-testid={testId}
      data-windowed={enabled ? '' : undefined}
      onFocusCapture={(event) => {
        const target = event.target as HTMLElement;
        const owner = target.closest<HTMLElement>('[data-feed-index]');
        if (!owner || owner.parentElement !== event.currentTarget) return;
        setFocusedKey(rowKey(items[Number(owner.dataset.feedIndex)]));
      }}
    >
      {nodes}
    </div>
  );
}
