/** 测试侧栏拖动调宽：上下限、缩放换算、保存时机、复位与折叠。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';

// jsdom 没有 PointerEvent，缺了它指针事件会丢掉按键与坐标
if (!window.PointerEvent) {
  window.PointerEvent = class extends MouseEvent {} as unknown as typeof PointerEvent;
}

const prefs = vi.hoisted(() => ({
  stored: null as string | null,
  get: vi.fn(async (): Promise<string | null> => prefs.stored),
  set: vi.fn(async (_key: string, value: string): Promise<string> => {
    prefs.stored = value;
    return value;
  }),
}));

vi.mock('../services/api/client', async () => ({
  ...(await vi.importActual<typeof import('../services/api/client')>('../services/api/client')),
  isTauri: true,
}));
vi.mock('../services/api', async () => {
  const actual = await vi.importActual<typeof import('../services/api')>('../services/api');
  return { ...actual, tauriApi: { ...actual.tauriApi, uiPrefsGet: prefs.get, uiPrefsSet: prefs.set } };
});

/** 每次都重新加载模块，等同于重启应用：内存里的宽度清空，只剩已保存的值。 */
async function startApp(extra: Record<string, unknown> = {}) {
  vi.resetModules();
  const { Sidebar } = await import('./Sidebar');
  const props = { currentView: 'home' as const, onSelectView: () => {}, onOpenAccount: () => {} };
  const view = render(<Sidebar {...props} {...extra} />);
  await act(async () => {});
  return { ...view, setCollapsed: (isCollapsed: boolean) => view.rerender(<Sidebar {...props} {...extra} isCollapsed={isCollapsed} />) };
}

const sidebar = () => document.querySelector('.sidebar') as HTMLElement;
const handle = () => screen.getByRole('separator', { name: '调整侧栏宽度' });
const press = (x: number) => fireEvent.pointerDown(handle(), { button: 0, clientX: x, pointerId: 1 });
const moveTo = (x: number) => fireEvent.pointerMove(handle(), { clientX: x, pointerId: 1 });
const release = () => fireEvent.pointerUp(handle(), { pointerId: 1 });

beforeEach(() => {
  prefs.stored = null;
  prefs.get.mockClear();
  prefs.set.mockClear();
});

afterEach(() => {
  cleanup();
  document.documentElement.style.removeProperty('--app-zoom');
});

describe('SidebarResizeHandle', () => {
  it('commits the last keyboard adjustment if the drag is still active', async () => {
    await startApp();
    press(220);
    moveTo(250);
    fireEvent.keyDown(handle(), { key: 'ArrowRight' });
    expect(sidebar().style.width).toBe('260px');
    release();
    await act(async () => {});
    expect(prefs.stored).toBe('260');
    expect(prefs.set).toHaveBeenCalledTimes(1);
  });

  it.each([true, false])('distinguishes returning to the starting width from a click (moved=%s)', async moved => {
    let finishRead!: (value: string) => void;
    prefs.get.mockImplementationOnce(() => new Promise(resolve => { finishRead = resolve; }));
    await startApp();
    press(220);
    if (moved) moveTo(250);
    moveTo(220);
    await act(async () => { finishRead('264'); });
    release();
    await act(async () => {});
    expect(sidebar().style.width).toBe(moved ? '220px' : '264px');
    expect(prefs.set).toHaveBeenCalledTimes(moved ? 1 : 0);
  });

  it.each(['up', 'cancel', 'lost'] as const)('keeps the live drag when startup width arrives before %s', async (end) => {
    let finishRead!: (value: string) => void;
    prefs.get.mockImplementationOnce(() => new Promise(resolve => { finishRead = resolve; }));
    const { unmount } = await startApp();
    press(220);
    moveTo(250);
    await act(async () => { finishRead('264'); });
    expect(sidebar().style.width).toBe('250px');
    expect(prefs.set).not.toHaveBeenCalled();
    if (end === 'up') release();
    if (end === 'cancel') fireEvent.pointerCancel(handle());
    if (end === 'lost') fireEvent.lostPointerCapture(handle());
    await act(async () => {});
    expect(prefs.stored).toBe('250');
    expect(sidebar().style.width).toBe('250px');
    unmount();
    await startApp();
    expect(sidebar().style.width).toBe('250px');
  });

  it('follows the pointer within the limits and saves once on release', async () => {
    await startApp();
    expect(sidebar().style.width).toBe('220px');

    press(220);
    expect(handle().classList.contains('dragging')).toBe(true);
    moveTo(260);
    expect(sidebar().style.width).toBe('260px');
    moveTo(2000);
    expect(sidebar().style.width).toBe('280px');
    moveTo(0);
    expect(sidebar().style.width).toBe('180px');
    moveTo(250);
    expect(prefs.set).not.toHaveBeenCalled();
    release();
    await act(async () => {});
    expect(prefs.set).toHaveBeenCalledTimes(1);
    expect(prefs.set).toHaveBeenCalledWith('ui.sidebar.width', '250');
    expect(handle().classList.contains('dragging')).toBe(false);
    expect(handle().getAttribute('aria-valuenow')).toBe('250');

    moveTo(300);
    expect(sidebar().style.width).toBe('250px');
  });

  it('restores the saved width after a restart and keeps it through collapsing', async () => {
    prefs.stored = '264';
    const { setCollapsed } = await startApp();
    expect(sidebar().style.width).toBe('264px');
    setCollapsed(true);
    expect(sidebar().style.width).toBe('');
    expect(screen.queryByRole('separator')).toBeNull();
    setCollapsed(false);
    expect(sidebar().style.width).toBe('264px');
  });

  it.each([
    ['9999', '280px'],
    ['12', '180px'],
    ['"wide"', '220px'],
    ['null', '220px'],
  ])('reads a stored %s as %s', async (stored, expected) => {
    prefs.stored = stored;
    await startApp();
    expect(sidebar().style.width).toBe(expected);
  });

  it('converts pointer movement by the interface scale', async () => {
    document.documentElement.style.setProperty('--app-zoom', '1.5');
    await startApp();
    press(330);
    moveTo(375);
    expect(sidebar().style.width).toBe('250px');
  });

  it('resets on double click and nudges with the arrow keys', async () => {
    prefs.stored = '300';
    await startApp();
    fireEvent.doubleClick(handle());
    expect(sidebar().style.width).toBe('220px');
    fireEvent.keyDown(handle(), { key: 'ArrowRight' });
    expect(sidebar().style.width).toBe('230px');
    fireEvent.keyDown(handle(), { key: 'ArrowLeft' });
    fireEvent.keyDown(handle(), { key: 'ArrowLeft' });
    expect(sidebar().style.width).toBe('210px');
    await act(async () => {});
    expect(prefs.stored).toBe('210');
  });

  it('writes nothing for a plain click or the right button', async () => {
    await startApp();
    press(220);
    release();
    fireEvent.pointerDown(handle(), { button: 2, clientX: 220, pointerId: 1 });
    moveTo(300);
    expect(sidebar().style.width).toBe('220px');
    expect(prefs.set).not.toHaveBeenCalled();
  });
});
