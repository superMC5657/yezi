import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { ModalHeader } from './ModalHeader';

afterEach(cleanup);

describe('ModalHeader', () => {
  it('puts titleId on the heading so ModalShell ariaLabelledBy can point at it', () => {
    render(<ModalHeader titleId="t1" title="规则管理" subtitle="副标题" onClose={() => {}} closeLabel="关闭" />);
    const heading = screen.getByRole('heading', { name: '规则管理' });
    expect(heading.id).toBe('t1');
    expect(heading.className).toBe('modal-title');
    expect(screen.getByText('副标题').className).toBe('modal-subtitle');
  });

  it('renders actions before the close button inside the header action group', () => {
    const onClose = vi.fn();
    render(
      <ModalHeader
        title="T"
        actions={<button type="button">添加</button>}
        onClose={onClose}
        closeLabel="关闭"
      />,
    );
    const close = screen.getByRole('button', { name: '关闭' });
    const group = close.parentElement!;
    expect(group.className).toBe('modal-header-actions');
    expect(group.firstElementChild).toBe(screen.getByRole('button', { name: '添加' }));
    fireEvent.click(close);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('disables the close button with closeDisabled', () => {
    const onClose = vi.fn();
    render(<ModalHeader title="T" onClose={onClose} closeLabel="关闭" closeDisabled />);
    const close = screen.getByRole('button', { name: '关闭' }) as HTMLButtonElement;
    expect(close.disabled).toBe(true);
    fireEvent.click(close);
    expect(onClose).not.toHaveBeenCalled();
  });
});
