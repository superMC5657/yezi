/** Native scroll anchoring does not always compensate for a lazy image growing
 * in front of selected text. Preserve the current reading line when the user
 * has not scrolled, not the old numerical scrollTop. */
export function markdownScrollAnchor(container: HTMLDivElement) {
  type Anchor = { scroller: Element; top: number; scroll: number; read: () => number | undefined };
  let anchor: Anchor | undefined;
  let frame: number | undefined;
  const waiting = new Set<HTMLImageElement>();
  const doc = container.ownerDocument;

  const capture = (): Anchor | undefined => {
    const viewport = doc.defaultView;
    if (!viewport) return;
    const documentScroller = doc.scrollingElement;
    let scroller = documentScroller;
    for (let el: Element | null = container; el && el !== documentScroller; el = el.parentElement) {
      if (el.scrollHeight > el.clientHeight && /^(auto|scroll|overlay)$/.test(viewport.getComputedStyle(el).overflowY)) {
        scroller = el;
        break;
      }
    }
    if (!scroller || scroller.scrollTop <= 0) return;
    const viewportBounds = scroller === documentScroller
      ? { top: 0, bottom: viewport.innerHeight, left: 0, right: viewport.innerWidth }
      : scroller.getBoundingClientRect();
    const bounds = container.getBoundingClientRect();
    const clipTop = Math.max(0, viewportBounds.top, bounds.top);
    const clipBottom = Math.min(viewport.innerHeight, viewportBounds.bottom, bounds.bottom);
    if (clipTop >= clipBottom) return;

    const selection = doc.getSelection();
    const focus = selection?.focusNode;
    if (selection && focus && !selection.isCollapsed && container.contains(focus)) {
      const offset = selection.focusOffset;
      const range = doc.createRange();
      range.setStart(focus, offset);
      range.collapse(true);
      const read = () =>
        selection.focusNode === focus && selection.focusOffset === offset && !selection.isCollapsed && focus.isConnected
          ? range.getBoundingClientRect?.().top
          : undefined;
      const top = read();
      if (top !== undefined && top >= clipTop && top < clipBottom) return { scroller, top, scroll: scroller.scrollTop, read };
    }

    // Hit-test a few positions just below the top of the visible document,
    // avoiding a whole-document walk for every arriving image.
    const x = Math.max(0, viewportBounds.left, bounds.left) + 16;
    if (x >= Math.min(viewport.innerWidth, viewportBounds.right, bounds.right)) return;
    for (const offset of [4, 16, 32, 56]) {
      if (clipTop + offset >= clipBottom) break;
      const hit = doc.elementFromPoint?.(x, clipTop + offset);
      if (!hit || hit === container || !container.contains(hit)) continue;
      const block = hit.closest('p, h1, h2, h3, h4, h5, h6, li, pre, img, tr') ?? hit;
      if (!container.contains(block)) continue;
      const read = () => block.isConnected ? block.getBoundingClientRect().top : undefined;
      return { scroller, top: read()!, scroll: scroller.scrollTop, read };
    }
  };

  const schedule = () => {
    if (!anchor || frame !== undefined) return;
    frame = requestAnimationFrame(() => {
      frame = undefined;
      if (!anchor) return;
      const top = anchor.read();
      if (top === undefined || Math.abs(anchor.scroller.scrollTop - anchor.scroll) > 1) {
        // Either the browser already applied its own scroll anchoring or the
        // reader changed selection/scroll. In either case don't override it.
        anchor = undefined;
        waiting.clear();
        return;
      }
      const shift = top - anchor.top;
      if (Math.abs(shift) >= 1) {
        anchor.scroller.scrollTo({ top: anchor.scroller.scrollTop + shift, behavior: 'instant' });
      }
      anchor.top = anchor.read() ?? top;
      anchor.scroll = anchor.scroller.scrollTop;
      if (!waiting.size) anchor = undefined;
    });
  };
  const onSettled = (event: Event) => {
    const image = event.target as HTMLImageElement;
    if (waiting.delete(image)) schedule();
  };
  container.addEventListener('load', onSettled, true);
  container.addEventListener('error', onSettled, true);

  return {
    beforeUpdate(image: HTMLImageElement) {
      if (anchor && Math.abs(anchor.scroller.scrollTop - anchor.scroll) > 1) {
        anchor = undefined;
        waiting.clear();
      }
      const candidate = anchor ?? capture();
      if (!candidate || image.getBoundingClientRect().top >= candidate.top) return;
      anchor = candidate;
      waiting.add(image);
      schedule();
    },
    dispose() {
      container.removeEventListener('load', onSettled, true);
      container.removeEventListener('error', onSettled, true);
      if (frame !== undefined) cancelAnimationFrame(frame);
    },
  };
}
