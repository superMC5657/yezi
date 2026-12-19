/** 测试 `AppIcon` 的透明底单色图标反差底板：解码后按像素写出 `data-tone`，容器底色引用 `--app-icon-plate`。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { AppIcon } from './AppIcon';
import { __resetIconStoreForTests } from '../services/iconStore';
import { __resetIconToneForTests } from '../services/iconTone';

const SIZE = 32;

/** 让画布采样返回 32×32 线框：四周透明，中间一圈 2px 描边取给定颜色。 */
function stubCanvasOutline(rgb: [number, number, number]) {
  const data = new Uint8ClampedArray(SIZE * SIZE * 4);
  for (let y = 4; y < 28; y += 1) {
    for (let x = 4; x < 28; x += 1) {
      const onEdge = x < 6 || x >= 26 || y < 6 || y >= 26;
      if (onEdge) data.set([...rgb, 255], (y * SIZE + x) * 4);
    }
  }
  const ctx = { clearRect: () => undefined, drawImage: () => undefined, getImageData: () => ({ data }) };
  return vi
    .spyOn(HTMLCanvasElement.prototype, 'getContext')
    .mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
}

function loadImage(container: HTMLElement) {
  act(() => {
    fireEvent.load(container.querySelector('img.app-icon-image') as HTMLImageElement);
  });
}

beforeEach(() => {
  __resetIconStoreForTests();
  __resetIconToneForTests();
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('AppIcon 透明底单色图标反差底板', () => {
  it('深色线条图标加载后标记 data-tone="dark"，容器底色引用 --app-icon-plate', () => {
    stubCanvasOutline([10, 10, 10]);
    const { container } = render(
      <AppIcon icon="data:image/png;base64,AAAA" name="PBH" appId="o/pbh" insetPadding={3} />,
    );
    const box = container.querySelector('.app-icon-container') as HTMLElement;
    expect(box.getAttribute('data-tone')).toBeNull();

    loadImage(container);
    expect(box.getAttribute('data-tone')).toBe('dark');
    expect(box.style.background).toBe('var(--app-icon-plate, transparent)');
  });

  it('浅色线条图标标记 data-tone="light"', () => {
    stubCanvasOutline([250, 250, 250]);
    const { container } = render(<AppIcon icon="data:image/png;base64,AAAA" name="OC" appId="o/oc" />);
    loadImage(container);
    expect(container.querySelector('.app-icon-container')?.getAttribute('data-tone')).toBe('light');
  });

  it('画布读取失败（跨域污染）时不加底板，容器保持透明', () => {
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(() => {
      throw new Error('tainted');
    });
    const { container } = render(
      <AppIcon icon="data:image/png;base64,AAAA" name="X" appId="o/x" insetPadding={3} />,
    );
    loadImage(container);
    const box = container.querySelector('.app-icon-container') as HTMLElement;
    expect(box.getAttribute('data-tone')).toBeNull();
    expect(box.style.background).toBe('transparent');
  });

  it('拿不到 2D 上下文时不记结果，下次加载可重测', () => {
    const getContext = vi
      .spyOn(HTMLCanvasElement.prototype, 'getContext')
      .mockReturnValue(null);
    const first = render(<AppIcon icon="data:image/png;base64,AAAA" name="X" appId="o/x" />);
    loadImage(first.container);
    expect(first.container.querySelector('[data-tone]')).toBeNull();
    first.unmount();

    getContext.mockRestore();
    stubCanvasOutline([10, 10, 10]);
    const second = render(<AppIcon icon="data:image/png;base64,AAAA" name="X" appId="o/x" />);
    loadImage(second.container);
    expect(second.container.querySelector('[data-tone]')?.getAttribute('data-tone')).toBe('dark');
  });
});
