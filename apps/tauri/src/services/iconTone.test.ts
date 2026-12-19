/** 测试透明底图标明暗判定与缓存键：只有线条/镂空且几乎全为深色或浅色像素的图标才需要反差底板。 */
import { describe, expect, it, vi } from 'vitest';
import { __resetIconToneForTests, classifyIconTone, getIconPlateTone, iconToneKey, measureIconTone } from './iconTone';

type Rgba = [number, number, number, number];

const SIZE = 16;
const CLEAR: Rgba = [0, 0, 0, 0];
const BLACK: Rgba = [20, 20, 20, 255];
const WHITE: Rgba = [245, 245, 245, 255];
const BLUE: Rgba = [2, 132, 199, 255];

/** 按坐标着色铺出 16×16 的 RGBA 数组。 */
function grid(paint: (x: number, y: number) => Rgba): Uint8ClampedArray {
  const out = new Uint8ClampedArray(SIZE * SIZE * 4);
  for (let y = 0; y < SIZE; y += 1) {
    for (let x = 0; x < SIZE; x += 1) out.set(paint(x, y), (y * SIZE + x) * 4);
  }
  return out;
}

/** 透明底上 [2,14) 区域的 1px 描边加对角线，线条取 `line(x, y)` 给的颜色。 */
function outline(line: (x: number, y: number) => Rgba): Uint8ClampedArray {
  return grid((x, y) => {
    const inside = x >= 2 && x < 14 && y >= 2 && y < 14;
    const onStroke = x === 2 || x === 13 || y === 2 || y === 13 || x === y;
    return inside && onStroke ? line(x, y) : CLEAR;
  });
}

/** 四周留白 `margin` 的实心方块，`glyph` 覆盖中心 3×3（四周留白 3 时约占 9%）。 */
function tile(margin: number, body: Rgba, glyph: Rgba): Uint8ClampedArray {
  return grid((x, y) => {
    const inside = x >= margin && x < SIZE - margin && y >= margin && y < SIZE - margin;
    if (!inside) return CLEAR;
    return x >= 7 && x < 10 && y >= 7 && y < 10 ? glyph : body;
  });
}

/** 透明底上的实心圆形剪影。 */
function disc(color: Rgba): Uint8ClampedArray {
  return grid((x, y) => ((x - 7.5) ** 2 + (y - 7.5) ** 2 <= 36 ? color : CLEAR));
}

describe('classifyIconTone', () => {
  it('透明底深色线条图标判为 dark', () => {
    expect(classifyIconTone(outline(() => BLACK), SIZE)).toBe('dark');
  });

  it('透明底浅色线条图标判为 light', () => {
    expect(classifyIconTone(outline(() => WHITE), SIZE)).toBe('light');
  });

  it('自带底色的方块图标判为 neutral：满铺与四周留白都算，即使只有一小块反差图案', () => {
    expect(classifyIconTone(tile(0, BLACK, WHITE), SIZE)).toBe('neutral');
    expect(classifyIconTone(tile(3, BLACK, WHITE), SIZE)).toBe('neutral');
    expect(classifyIconTone(tile(3, WHITE, BLACK), SIZE)).toBe('neutral');
  });

  it('没有任何反差细节的实心剪影仍按相撞判定', () => {
    expect(classifyIconTone(disc(BLACK), SIZE)).toBe('dark');
    expect(classifyIconTone(disc(WHITE), SIZE)).toBe('light');
  });

  it('线条图标允许少量反差像素：低于一成仍判相撞，达到一成即可辨', () => {
    // 描边 44 + 对角线内段 10 共 54 个像素；整条对角线 12 个像素取白 → 约 22% 白。
    expect(classifyIconTone(outline((x, y) => (x === y ? WHITE : BLACK)), SIZE)).toBe('neutral');
    // 仅左上角 3 个像素为白 → 约 6% 白。
    expect(
      classifyIconTone(outline((x, y) => (x + y <= 5 ? WHITE : BLACK)), SIZE),
    ).toBe('dark');
  });

  it('深浅混合或饱和色的线条图标判为 neutral', () => {
    expect(classifyIconTone(outline((x) => (x < 8 ? BLACK : WHITE)), SIZE)).toBe('neutral');
    expect(classifyIconTone(outline(() => BLUE), SIZE)).toBe('neutral');
  });

  it('可见像素按 alpha 加权：几乎透明的浅色描边不影响深色判定', () => {
    const faintWhite: Rgba = [255, 255, 255, 20];
    expect(classifyIconTone(outline((x, y) => (x === y ? faintWhite : BLACK)), SIZE)).toBe('dark');
  });

  it('全透明或空数据判为 neutral', () => {
    expect(classifyIconTone(grid(() => CLEAR), SIZE)).toBe('neutral');
    expect(classifyIconTone(new Uint8ClampedArray(0), SIZE)).toBe('neutral');
  });
});

describe('iconToneKey', () => {
  it('远端 URL 原样作键', () => {
    expect(iconToneKey('https://cdn.example.com/a.png')).toBe('https://cdn.example.com/a.png');
  });

  it('data: 图标折成定长短键，内容不同则键不同', () => {
    const a = `data:image/png;base64,${'A'.repeat(40_000)}`;
    const b = `data:image/png;base64,${'A'.repeat(39_999)}B`;
    expect(iconToneKey(a).length).toBeLessThan(40);
    expect(iconToneKey(a)).toBe(iconToneKey(a));
    expect(iconToneKey(a)).not.toBe(iconToneKey(b));
  });
});


it('reuses the same 32×32 Canvas, clears before each draw, and recovers after a tainted read', () => {
  __resetIconToneForTests();
  const canvasSample = (rgb: Rgba) => {
    const data = new Uint8ClampedArray(32 * 32 * 4);
    for (let y = 5; y < 25; y++) for (let x = 5; x < 10; x++) data.set(rgb, (y * 32 + x) * 4);
    return data;
  };
  const getImageData = vi.fn()
    .mockReturnValueOnce({ data: canvasSample(BLACK) })
    .mockImplementationOnce(() => { throw new Error('tainted'); })
    .mockReturnValueOnce({ data: canvasSample(WHITE) });
  const clearRect = vi.fn();
  const drawImage = vi.fn();
  const sources: HTMLCanvasElement[] = [];
  const getContext = vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(function(this: HTMLCanvasElement) {
    sources.push(this);
    return { clearRect, drawImage, getImageData } as unknown as CanvasRenderingContext2D;
  });
  try {
    const img = new Image();
    for (const key of ['black', 'tainted', 'white', 'black']) measureIconTone(key, img);
    expect(sources).toEqual([sources[0], sources[0], sources[0]]);
    expect(sources[0].width).toBe(32);
    expect(sources[0].height).toBe(32);
    expect(clearRect.mock.calls).toEqual(Array(3).fill([0, 0, 32, 32]));
    expect(drawImage).toHaveBeenCalledTimes(3);
    expect(getIconPlateTone('black')).toBe('dark');
    expect(getIconPlateTone('tainted')).toBeUndefined();
    expect(getIconPlateTone('white')).toBe('light');
  } finally {
    getContext.mockRestore();
    __resetIconToneForTests();
  }
});
