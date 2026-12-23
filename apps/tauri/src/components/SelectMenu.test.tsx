import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { SelectMenu } from './SelectMenu';

afterEach(cleanup);

const options = [
  { value: 'a', label: '甲' },
  { value: 'b', label: '乙' },
  { value: 'c', label: '丙' },
] as const;

describe('SelectMenu', () => {
  it('平时只显示当前值，选中其他项后回调并收起，焦点回到触发按钮', () => {
    const onChange = vi.fn();
    render(<SelectMenu label="字号" value="b" options={options} onChange={onChange} />);
    const trigger = screen.getByRole('button', { name: '字号: 乙' });
    expect(screen.queryByRole('listbox')).toBeNull();

    fireEvent.click(trigger);
    expect(screen.getAllByRole('option').map((item) => item.textContent)).toEqual(['甲', '乙', '丙']);
    fireEvent.click(screen.getByRole('option', { name: '丙' }));
    expect(onChange).toHaveBeenCalledExactlyOnceWith('c');
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });

  it('重选当前值不回调', () => {
    const onChange = vi.fn();
    render(<SelectMenu label="字号" value="b" options={options} onChange={onChange} />);
    fireEvent.click(screen.getByRole('button'));
    fireEvent.click(screen.getByRole('option', { name: '乙' }));
    expect(onChange).not.toHaveBeenCalled();
    expect(screen.queryByRole('listbox')).toBeNull();
  });

  it('方向键从当前项开始循环移动，Esc 收起', () => {
    render(<SelectMenu label="字号" value="b" options={options} onChange={() => undefined} />);
    fireEvent.keyDown(screen.getByRole('button'), { key: 'ArrowDown' });
    const list = screen.getByRole('listbox');
    expect(document.activeElement?.textContent).toBe('乙');
    fireEvent.keyDown(list, { key: 'ArrowDown' });
    fireEvent.keyDown(list, { key: 'ArrowDown' });
    expect(document.activeElement?.textContent).toBe('甲');
    fireEvent.keyDown(list, { key: 'End' });
    expect(document.activeElement?.textContent).toBe('丙');
    fireEvent.keyDown(list, { key: 'Escape' });
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(document.activeElement).toBe(screen.getByRole('button'));
  });
});
