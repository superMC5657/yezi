const SELECTABLE_ACTION = '.modal-owner-btn, .modal-header-info a, .readme-preview a';

function caretAt(event: MouseEvent) {
  const { clientX: x, clientY: y } = event;
  const caret = document.caretPositionFromPoint?.(x, y);
  if (caret) return { node: caret.offsetNode, offset: caret.offset };
  const range = document.caretRangeFromPoint?.(x, y);
  return range && { node: range.startContainer, offset: range.startOffset };
}

function selectedTextIn(action: Element) {
  const selection = window.getSelection();
  return selection && !selection.isCollapsed && selection.rangeCount > 0
    && selection.getRangeAt(0).intersectsNode(action) ? selection : null;
}

/** WebKit 在按钮和链接内可能只派发鼠标事件，不建立原生选区。 */
export function installDetailSelection(panel: HTMLElement) {
  let press: MouseEvent | null = null;
  let start: ReturnType<typeof caretAt>;
  let dragged = false;
  let manual = false;

  function onDown(event: MouseEvent) {
    press = null;
    start = null;
    dragged = manual = false;
    if (event.button !== 0 || !(event.target instanceof Element)) return;
    const action = event.target.closest(SELECTABLE_ACTION);
    if (!action) return;
    // WebKit 会保留上一次在链接内建立的选区，普通单击应能重新激活链接。
    if (!event.shiftKey && event.detail === 1) selectedTextIn(action)?.removeAllRanges();
    press = event;
    start = caretAt(event);
  }

  function onDragStart(event: DragEvent) {
    // 浏览器可能把刚建立的选区当成拖放源，导致后续 mousemove 和 mouseup 丢失。
    if (press) event.preventDefault();
  }

  function onMove(event: MouseEvent) {
    if (!press) return;
    if (event.type === 'mousemove' && !(event.buttons & 1)) {
      press = null;
      return;
    }
    if (!dragged && Math.hypot(event.clientX - press.clientX, event.clientY - press.clientY) <= 3) return;
    dragged = true;
    const selection = window.getSelection();
    if (!selection || !start || !panel.contains(start.node)) return;
    if (!manual && !selection.isCollapsed && selection.anchorNode === start.node) return;
    const end = caretAt(event);
    if (!end || !panel.contains(end.node)) return;
    manual = true;
    selection.setBaseAndExtent(start.node, start.offset, end.node, end.offset);
  }

  function onUp(event: MouseEvent) {
    if (event.button !== 0) return;
    onMove(event);
    press = null;
    start = null;
  }

  function onClick(event: MouseEvent) {
    if (event.detail === 0 || !(event.target instanceof Element) || !panel.contains(event.target)) return;
    const action = event.target.closest(SELECTABLE_ACTION);
    if (!action) return;
    if (dragged || event.shiftKey || selectedTextIn(action)) {
      event.preventDefault();
      event.stopPropagation();
    }
  }

  // 必须先于 document 捕获阶段的全局外链转发处理点击。
  panel.addEventListener('mousedown', onDown, true);
  panel.addEventListener('dragstart', onDragStart, true);
  window.addEventListener('mousemove', onMove, true);
  window.addEventListener('mouseup', onUp, true);
  window.addEventListener('click', onClick, true);
  return () => {
    panel.removeEventListener('mousedown', onDown, true);
    panel.removeEventListener('dragstart', onDragStart, true);
    window.removeEventListener('mousemove', onMove, true);
    window.removeEventListener('mouseup', onUp, true);
    window.removeEventListener('click', onClick, true);
  };
}
