/**
 * 透明底单色图标的明暗判定：图标框底色随主题变化，深色线条图标在暗色主题、
 * 浅色线条图标在亮色主题下会与底色融为一体。图片解码后按像素判出明暗，
 * AppIcon 写出 `data-tone`，样式在相撞的主题下经 `--app-icon-plate` 垫一块反差底板。
 */
import { trimBoundedMap } from './iconStore';

/** `dark`：几乎只有深色像素；`light`：几乎只有浅色像素；`neutral`：自带底色或配色混合，不需要底板。 */
export type IconTone = 'dark' | 'light' | 'neutral';

/** 需要反差底板的明暗；`neutral` 不在其中。 */
export type IconPlateTone = Exclude<IconTone, 'neutral'>;

/** 采样边长：缩到 32×32 足以判断整体明暗，且单次计算开销可忽略。 */
const SAMPLE_SIZE = 32;
/** alpha 低于此值的像素计为透明。 */
const TRANSPARENT_ALPHA = 16;
/**
 * 外接矩形内「行内无透明缺口」的行占比达到此值，视为实心形状（方块/圆形底、实心剪影）；
 * 线条与镂空图形几乎每行都有缺口。按行判断而非按面积，是因为缩到 32×32 后线条会变粗，
 * 面积占比与实心底接近，缺口却仍在。
 */
const MIN_SOLID_ROW_SHARE = 0.85;
/** 亮度高于此值的像素在深色底上可见；低于 `1 - VISIBLE_LUMA` 的像素在浅色底上可见。 */
const VISIBLE_LUMA = 0.45;
/** 色度（RGB 极差）高于此值的像素视为饱和色。 */
const MIN_VISIBLE_CHROMA = 0.25;
/** 在某种底色上可见的像素权重占比低于此值，即判为与该底色相撞。 */
const MAX_VISIBLE_SHARE = 0.1;
/**
 * 实心形状：亮度偏离整体均值超过 `DETAIL_LUMA_DELTA`（或为饱和色）的像素占比达到此值，
 * 视为底上带有图案（如深色方块上的浅色字形），图标自成一体、不加底板；毫无图案的
 * 实心剪影仍按明暗判定（其抗锯齿边缘只变透明度、不变颜色，偏离为零）。按偏离均值而非
 * 绝对亮度计，是因为细笔画缩小后会与底色混成中灰；门槛取低，小字形也能算作图案。
 */
const MIN_SOLID_DETAIL_SHARE = 0.01;
const DETAIL_LUMA_DELTA = 0.12;

const sampleRowFirst = new Int32Array(SAMPLE_SIZE);
const sampleRowLast = new Int32Array(SAMPLE_SIZE);
const sampleRowCount = new Int32Array(SAMPLE_SIZE);
const sampleLumas = new Float32Array(SAMPLE_SIZE ** 2);
const sampleColorfuls = new Uint8Array(SAMPLE_SIZE ** 2);

/** 按 `width` 宽的 RGBA 像素（`ImageData.data` 排布）判定图标明暗；可见像素按 alpha 加权。 */
export function classifyIconTone(rgba: ArrayLike<number>, width: number): IconTone {
  const pixelCount = Math.floor(rgba.length / 4);
  if (pixelCount === 0 || width <= 0) return 'neutral';
  const height = Math.ceil(pixelCount / width);

  // 每行不透明像素的首末横坐标与个数：个数等于首末跨度即该行无透明缺口。
  const rowFirst = (height <= SAMPLE_SIZE ? sampleRowFirst : new Int32Array(height)).fill(-1, 0, height);
  const rowLast = (height <= SAMPLE_SIZE ? sampleRowLast : new Int32Array(height)).fill(-1, 0, height);
  const rowCount = (height <= SAMPLE_SIZE ? sampleRowCount : new Int32Array(height)).fill(0, 0, height);
  // 不透明像素的亮度（透明像素为 -1）与是否饱和色，供实心形状的图案判定复用。
  const lumas = (pixelCount <= sampleLumas.length ? sampleLumas : new Float32Array(pixelCount)).fill(-1, 0, pixelCount);
  const colorfuls = pixelCount <= sampleColorfuls.length ? sampleColorfuls : new Uint8Array(pixelCount);
  let minY = -1;
  let maxY = -1;
  let totalWeight = 0;
  let lumaSum = 0;
  let visibleOnDark = 0;
  let visibleOnLight = 0;
  for (let i = 0; i < pixelCount; i += 1) {
    const o = i * 4;
    const alpha = rgba[o + 3];
    if (alpha < TRANSPARENT_ALPHA) continue;
    const x = i % width;
    const y = Math.floor(i / width);
    if (rowFirst[y] < 0) rowFirst[y] = x;
    rowLast[y] = x;
    rowCount[y] += 1;
    if (minY < 0) minY = y;
    maxY = y;

    const r = rgba[o];
    const g = rgba[o + 1];
    const b = rgba[o + 2];
    const weight = alpha / 255;
    const luma = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
    // 饱和色靠色相即可与灰阶底色区分，两种底色上都算可见。
    const colorful = (Math.max(r, g, b) - Math.min(r, g, b)) / 255 > MIN_VISIBLE_CHROMA;
    lumas[i] = luma;
    colorfuls[i] = colorful ? 1 : 0;
    totalWeight += weight;
    lumaSum += luma * weight;
    if (colorful || luma > VISIBLE_LUMA) visibleOnDark += weight;
    if (colorful || luma < 1 - VISIBLE_LUMA) visibleOnLight += weight;
  }

  if (minY < 0 || totalWeight === 0) return 'neutral';
  if (isSolidShape(rowFirst, rowLast, rowCount, minY, maxY)) {
    const meanLuma = lumaSum / totalWeight;
    let detailWeight = 0;
    for (let i = 0; i < pixelCount; i += 1) {
      if (lumas[i] < 0) continue;
      if (colorfuls[i] || Math.abs(lumas[i] - meanLuma) > DETAIL_LUMA_DELTA) {
        detailWeight += rgba[i * 4 + 3] / 255;
      }
    }
    if (detailWeight / totalWeight >= MIN_SOLID_DETAIL_SHARE) return 'neutral';
  }
  if (visibleOnDark / totalWeight < MAX_VISIBLE_SHARE) return 'dark';
  if (visibleOnLight / totalWeight < MAX_VISIBLE_SHARE) return 'light';
  return 'neutral';
}

/** 外接矩形内无透明缺口的行占比达到 `MIN_SOLID_ROW_SHARE` 即为实心形状。 */
function isSolidShape(
  rowFirst: Int32Array,
  rowLast: Int32Array,
  rowCount: Int32Array,
  minY: number,
  maxY: number,
): boolean {
  let solidRows = 0;
  for (let y = minY; y <= maxY; y += 1) {
    if (rowCount[y] > 0 && rowCount[y] === rowLast[y] - rowFirst[y] + 1) solidRows += 1;
  }
  return solidRows / (maxY - minY + 1) >= MIN_SOLID_ROW_SHARE;
}

// Inline/override props may have no store revision; retain at most 32 exact strings.
const inlineKeys = new Map<string, number>();
let nextInlineKey = 0;

export function iconToneKey(src: string, identity = '', dataRevision?: number): string {
  if (!src.startsWith('data:')) return src;
  if (identity && dataRevision !== undefined) return `data:store:${dataRevision}:${identity}`;
  let key = inlineKeys.get(src);
  if (key === undefined) {
    key = ++nextInlineKey;
    inlineKeys.set(src, key);
    if (inlineKeys.size > 32) {
      const oldest = inlineKeys.keys().next().value;
      if (oldest !== undefined) inlineKeys.delete(oldest);
    }
  }
  return `data:inline:${key}`;
}

let sampleCanvas: HTMLCanvasElement | undefined;
const toneByKey = new Map<string, IconTone>();

/** 读取需要垫底板的明暗：已测得 `dark`/`light` 时返回之；未测或测得 `neutral` 时为 `undefined`。 */
export function getIconPlateTone(key: string): IconPlateTone | undefined {
  const tone = toneByKey.get(key);
  return tone === 'neutral' ? undefined : tone;
}

/**
 * 对已解码的 `<img>` 采样并按 `key`（见 `iconToneKey`）记忆结果，同键只测一次。
 * 跨域未授权的远端图会污染画布使 `getImageData` 抛错，此时记为 `neutral`，保持原样显示；
 * 拿不到 2D 上下文时不记，留待下次加载重测。
 */
export function measureIconTone(key: string, img: HTMLImageElement): void {
  if (toneByKey.has(key)) return;
  let tone: IconTone;
  try {
    if (!sampleCanvas) {
      sampleCanvas = document.createElement('canvas');
      sampleCanvas.width = SAMPLE_SIZE;
      sampleCanvas.height = SAMPLE_SIZE;
    }
    const ctx = sampleCanvas.getContext('2d', { willReadFrequently: true });
    if (!ctx) return;
    ctx.clearRect(0, 0, SAMPLE_SIZE, SAMPLE_SIZE);
    ctx.drawImage(img, 0, 0, SAMPLE_SIZE, SAMPLE_SIZE);
    tone = classifyIconTone(ctx.getImageData(0, 0, SAMPLE_SIZE, SAMPLE_SIZE).data, SAMPLE_SIZE);
  } catch {
    // Reset origin-clean after a tainted image without allocating another canvas.
    if (sampleCanvas) sampleCanvas.width = SAMPLE_SIZE;
    tone = 'neutral';
  }
  toneByKey.set(key, tone);
  trimBoundedMap(toneByKey);
}

/** 仅供测试：清空明暗缓存。 */
export function __resetIconToneForTests(): void {
  toneByKey.clear();
  inlineKeys.clear();
  sampleCanvas = undefined;
}
