import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';

interface FlyoutMenuProps {
  isOpen: boolean;
  onClose: () => void;
  children: React.ReactNode;
  /** 数字按 px 计；`100%` 与父元素同宽。 */
  width?: number | '100%';
  align?: 'right' | 'left' | 'center';
}

const enabledAction = 'button.flyout-item:enabled:not([aria-disabled="true"])';

export const FlyoutMenu: React.FC<FlyoutMenuProps> = ({
  isOpen,
  onClose,
  children,
  width = 210,
  align = 'right',
}) => {
  const menuRef = useRef<HTMLDivElement | null>(null);
  const [placement, setPlacement] = useState<'bottom' | 'top'>('bottom');

  useLayoutEffect(() => {
    if (!isOpen || !menuRef.current) return;
    const parent = menuRef.current.parentElement;
    if (!parent) return;

    const parentRect = parent.getBoundingClientRect();
    const spaceBelow = window.innerHeight - parentRect.bottom;
    const spaceAbove = parentRect.top;

    // 浮出菜单高度约为 180px
    // 若下方空间不足（< 210px）且上方空间更充裕，则向上弹出！
    if (spaceBelow < 210 && spaceAbove > spaceBelow) {
      setPlacement('top');
    } else {
      setPlacement('bottom');
    }
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;

    const handlePointerDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (menuRef.current && !menuRef.current.contains(target)) {
        const parent = menuRef.current.parentElement;
        if (!parent || !parent.contains(target)) {
          onClose();
        }
      }
    };

    const handleKeyDown = (e: KeyboardEvent) => {
      const menu = menuRef.current;
      if (e.defaultPrevented || !menu) return;
      const trigger = menu.previousElementSibling;
      const inside = e.target instanceof Node && menu.contains(e.target);
      if (e.key === 'Escape') {
        if (inside && trigger instanceof HTMLButtonElement) trigger.focus();
        onClose();
        return;
      }
      if (!inside && e.target !== trigger) return;
      if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'Home' && e.key !== 'End') return;
      // 选择框有自己的当前值与键盘行为，确认面板不参与菜单导航。
      if (menu.querySelector('[role="listbox"], [role="dialog"]')) return;
      const items = [...menu.querySelectorAll<HTMLButtonElement>(enabledAction)];
      if (!items.length) return;
      const index = items.indexOf(document.activeElement as HTMLButtonElement);
      const last = items.length - 1;
      const targets = {
        Home: 0,
        End: last,
        ArrowDown: (index + 1) % items.length,
        ArrowUp: index <= 0 ? last : index - 1,
      };
      e.preventDefault();
      items[targets[e.key]].focus();
    };

    document.addEventListener('mousedown', handlePointerDown);
    window.addEventListener('keydown', handleKeyDown);

    return () => {
      document.removeEventListener('mousedown', handlePointerDown);
      window.removeEventListener('keydown', handleKeyDown);
    };
  }, [isOpen, onClose]);

  if (!isOpen) return null;

  return (
    <div
      ref={menuRef}
      data-align={align}
      data-placement={placement}
      style={{
        position: 'absolute',
        ...(align === 'right'
          ? { right: 0 }
          : align === 'center'
            ? { left: '50%', transform: 'translateX(-50%)' }
            : { left: 0 }),
        ...(placement === 'bottom'
          ? { top: 'calc(100% + 6px)' }
          : { bottom: 'calc(100% + 6px)' }),
        width,
        zIndex: 1000,
      }}
    >
      <div
        className="popover-surface flyout-menu"
        style={{ width: '100%' }}
        onPointerMove={(event) => {
          if (event.pointerType === 'touch' || !(event.target instanceof Element)) return;
          const item = event.target.closest<HTMLButtonElement>(enabledAction);
          if (item && item !== document.activeElement && !item.closest('[role="listbox"]')) {
            item.focus({ preventScroll: true });
          }
        }}
        onClick={(e) => e.stopPropagation()}
      >
        {children}
      </div>
    </div>
  );
};
