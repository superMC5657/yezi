import React, { useCallback, useEffect, useRef, useState } from 'react';
import { Check, ChevronDown } from 'lucide-react';
import { FlyoutMenu } from './FlyoutMenu';

interface SelectMenuOption<T extends string> {
  value: T;
  label: string;
  icon?: React.ReactNode;
}

interface SelectMenuProps<T extends string> {
  value: T;
  options: readonly SelectMenuOption<T>[];
  onChange: (value: T) => void;
  /** 所属设置的名称，读屏时与当前值一起读出。 */
  label: string;
}

/** 下拉选择：平时只显示当前值，点开才列出全部选项。 */
export function SelectMenu<T extends string>({ value, options, onChange, label }: SelectMenuProps<T>): React.ReactElement {
  const [open, setOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const listRef = useRef<HTMLDivElement | null>(null);
  const current = options.find((option) => option.value === value) ?? options[0];
  const close = useCallback(() => setOpen(false), []);

  // 打开后焦点落在当前项上，方向键从这里开始移动。
  useEffect(() => {
    if (open) listRef.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.focus();
  }, [open]);

  const handleListKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === 'Escape' || event.key === 'Tab') {
      triggerRef.current?.focus();
      close();
      return;
    }
    const items = [...(listRef.current?.querySelectorAll<HTMLElement>('[role="option"]') ?? [])];
    const index = items.indexOf(document.activeElement as HTMLElement);
    const targets: Record<string, number> = {
      ArrowDown: (index + 1) % items.length,
      ArrowUp: (index - 1 + items.length) % items.length,
      Home: 0,
      End: items.length - 1,
    };
    const next = targets[event.key];
    if (next === undefined) return;
    event.preventDefault();
    items[next]?.focus();
  };

  return (
    <div className="select-menu">
      <button
        ref={triggerRef}
        type="button"
        className="btn-fluent btn-fill btn-compact"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={`${label}: ${current.label}`}
        onClick={() => setOpen((prev) => !prev)}
        onKeyDown={(event) => {
          if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
          event.preventDefault();
          setOpen(true);
        }}
      >
        {current.icon}
        <span className="select-menu-value">{current.label}</span>
        <ChevronDown strokeWidth={1.5} className="select-menu-chevron" aria-hidden="true" />
      </button>
      <FlyoutMenu isOpen={open} onClose={close} align="right" width={160}>
        <div ref={listRef} role="listbox" aria-label={label} className="select-menu-list" onKeyDown={handleListKeyDown}>
          {options.map((option) => {
            const selected = option.value === current.value;
            return (
              <button
                key={option.value}
                type="button"
                role="option"
                aria-selected={selected}
                className="flyout-item"
                onClick={() => {
                  triggerRef.current?.focus();
                  close();
                  if (!selected) onChange(option.value);
                }}
              >
                {option.icon && <span className="flyout-item-icon">{option.icon}</span>}
                <span className="flyout-item-content">{option.label}</span>
                {selected && <Check className="flyout-item-check" strokeWidth={1.5} aria-hidden="true" />}
              </button>
            );
          })}
        </div>
      </FlyoutMenu>
    </div>
  );
}
