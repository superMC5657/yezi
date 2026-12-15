// Generates the brand icon and bakes every platform icon from it.
//
// The mark is a single marker stroke (a sprout: stem, right leaf, left leaf) on a white tile.
// Pen pressure and ink colour vary along the stroke: it lands heavy and dark, then thins
// and fades toward the lift-off. SVG has no along-the-path gradient or variable
// stroke width, so the stroke is emitted as overlapping round stamps, each with its own radius
// and colour.
//
// Outputs under assets/brand/:
//   app-icon.svg        master, used for 64 px and up and for every non-Windows size above 32 px
//   app-icon-small.svg  heavier, less tapered cut on a fuller tile: favicon, in-app logo, 32x32.png,
//                       Square30x30Logo.png and the 16–48 px entries of icon.ico (title bar, taskbar)
//   icons/*                via `tauri icon`, then icon.ico is rebuilt from per-size renders of both cuts
//
//   preview/*.svg       black-to-gray versions of both cuts for GPUI Preview
//
// Usage: pnpm icons (pass --svg-only to rewrite only the SVGs)

import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { execSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const BRAND_DIR = path.join(ROOT, 'assets', 'brand');
const ICONS_DIR = path.join(BRAND_DIR, 'icons');

// One continuous stroke on a 48-unit grid: start point, then cubic Bézier segments.
const STROKE_START = [22, 42];
const STROKE_CUBICS = [
  [[22, 36], [23, 30], [24, 26]],
  [[26, 18], [33, 12], [41, 12]],
  [[40, 21], [32, 26], [24, 26]],
  [[17, 26], [10, 22], [8, 15]],
  // The pen lifts just short of the leaf heart so the faded tail doesn't overpaint the stem.
  [[14, 15], [19, 18], [21.5, 22.5]],
];

const STABLE_INK = { dark: [20, 110, 55], light: [150, 226, 170], rim: '#DDE7E0' };
const PREVIEW_INK = { dark: [12, 12, 12], light: [188, 188, 188], rim: '#E3E3E3' };
const TILE_FILL = '#FFFFFF';
const CANVAS = 512;

const VARIANTS = {
  master: {
    file: 'app-icon.svg',
    tileInset: 36,
    tileRadiusRatio: 0.227,
    rimWidth: 3,
    glyphRatio: 0.7,
    widthRatio: 0.112,
    taper: 0.55,
    fade: 1,
  },
  small: {
    file: 'app-icon-small.svg',
    tileInset: 10,
    tileRadiusRatio: 0.227,
    rimWidth: 8,
    glyphRatio: 0.78,
    widthRatio: 0.15,
    taper: 0.3,
    fade: 0.6,
  },
};

const SAMPLE_STEP = 0.12; // design units
const STAMP_EVERY = 3; // emit every Nth sample

function cubicPoint(p0, p1, p2, p3, t) {
  const u = 1 - t;
  const a = u * u * u;
  const b = 3 * u * u * t;
  const c = 3 * u * t * t;
  const d = t * t * t;
  return [a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0], a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1]];
}

/** Uniform arc-length samples along the stroke, each tagged with smoothed curvature. */
function sampleStroke() {
  const dense = [STROKE_START];
  let from = STROKE_START;
  for (const [c1, c2, to] of STROKE_CUBICS) {
    for (let i = 1; i <= 600; i++) dense.push(cubicPoint(from, c1, c2, to, i / 600));
    from = to;
  }

  const pts = [{ x: dense[0][0], y: dense[0][1] }];
  let carried = 0;
  for (let i = 1; i < dense.length; i++) {
    const [ax, ay] = dense[i - 1];
    const [bx, by] = dense[i];
    const seg = Math.hypot(bx - ax, by - ay);
    let along = SAMPLE_STEP - carried;
    while (along <= seg) {
      const f = along / seg;
      pts.push({ x: ax + (bx - ax) * f, y: ay + (by - ay) * f });
      along += SAMPLE_STEP;
    }
    carried = seg - (along - SAMPLE_STEP);
  }

  // Turning angle over ±1.44 units, then averaged over ±2.4 units: the pen slows into
  // turns, so ink pools there (slightly wider and darker).
  const n = pts.length;
  const reach = Math.round(1.44 / SAMPLE_STEP);
  for (let i = 0; i < n; i++) {
    const a = pts[Math.max(0, i - reach)];
    const b = pts[i];
    const c = pts[Math.min(n - 1, i + reach)];
    let turn = Math.abs(Math.atan2(c.y - b.y, c.x - b.x) - Math.atan2(b.y - a.y, b.x - a.x));
    if (turn > Math.PI) turn = 2 * Math.PI - turn;
    pts[i].turn = turn;
  }
  const window = Math.round(2.4 / SAMPLE_STEP);
  for (let i = 0; i < n; i++) {
    let sum = 0;
    let count = 0;
    for (let j = Math.max(0, i - window); j <= Math.min(n - 1, i + window); j++) {
      sum += pts[j].turn;
      count++;
    }
    pts[i].pool = sum / count;
  }
  return pts;
}

const hex = (rgb) => '#' + rgb.map((v) => Math.round(v).toString(16).padStart(2, '0')).join('').toUpperCase();
const num = (v) => (Math.round(v * 10) / 10).toString();

function renderVariant(v, pts, { dark, light, rim }) {
  const tile = CANVAS - 2 * v.tileInset;
  const tileRadius = tile * v.tileRadiusRatio;
  const baseWidth = tile * v.widthRatio;
  const maxRadius = (baseWidth * 1.22) / 2;

  const xs = pts.map((p) => p.x);
  const ys = pts.map((p) => p.y);
  const minX = Math.min(...xs);
  const maxX = Math.max(...xs);
  const minY = Math.min(...ys);
  const maxY = Math.max(...ys);
  const scale = (tile * v.glyphRatio - 2 * maxRadius) / Math.max(maxX - minX, maxY - minY);
  const offX = CANVAS / 2 - ((minX + maxX) / 2) * scale;
  const offY = CANVAS / 2 - ((minY + maxY) / 2) * scale;

  const stamps = [];
  const last = pts.length - 1;
  for (let i = 0; i <= last; i++) {
    if (i % STAMP_EVERY !== 0 && i !== last) continue;
    const p = pts[i];
    const t = i / last;
    let pressure = (0.78 + 0.22 * Math.min(1, t / 0.05)) * (1 - v.taper * Math.pow(t, 2.4));
    pressure *= 1 + Math.min(0.22, p.pool * 0.9);
    const fade = Math.min(1, Math.pow(t, 1.1) * 0.9 + Math.max(0, 0.25 - p.pool * 1.2) * t) * v.fade;
    const ink = dark.map((c, j) => c + (light[j] - c) * fade);
    stamps.push(
      `<circle cx="${num(p.x * scale + offX)}" cy="${num(p.y * scale + offY)}" r="${num((baseWidth * pressure) / 2)}" fill="${hex(ink)}"/>`,
    );
  }

  const half = v.rimWidth / 2;
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${CANVAS} ${CANVAS}" width="${CANVAS}" height="${CANVAS}">`,
    `<rect x="${num(v.tileInset + half)}" y="${num(v.tileInset + half)}" width="${num(tile - v.rimWidth)}" height="${num(tile - v.rimWidth)}" rx="${num(tileRadius)}" fill="${TILE_FILL}" stroke="${rim}" stroke-width="${v.rimWidth}"/>`,
    `<g>`,
    ...stamps,
    `</g>`,
    `</svg>`,
    '',
  ].join('\n');
}

// Every size Windows asks a .ico for at 100–200 % display scaling: small icons (16/20/24/32),
// large icons and the taskbar (32/40/48/64), Explorer views (96/256). Up to 48 px the master's
// thin, faded tail and wide tile margin read as a pale smudge, so the taskbar sizes use the small cut.
const ICO_SMALL_PX = [16, 20, 24, 32, 40, 48];
const ICO_LARGE_PX = [64, 96, 256];
// Tauri embeds the first .ico entry as the runtime window icon, and the window is frameless, so
// that one bitmap is all the taskbar gets; Windows rescales it to its own icon size. 48 px is the
// exact taskbar size at 150 % and only scales down below that. A 16 px first entry gets blown up
// 3× and blurs.
const WINDOW_ICON_PX = 48;
// Small-cut PNGs Tauri also ships outside the .ico: published name -> rendered size.
const SMALL_PNGS = { '32x32.png': 32, 'Square30x30Logo.png': 30 };

/** Writes a PNG-compressed .ico; entries appear in the given order. */
function writeIco(file, images) {
  const header = Buffer.alloc(6 + images.length * 16);
  header.writeUInt16LE(1, 2); // type: icon
  header.writeUInt16LE(images.length, 4);
  let offset = header.length;
  images.forEach(({ px, data }, i) => {
    const at = 6 + i * 16;
    header[at] = px % 256; // 0 means 256
    header[at + 1] = px % 256;
    header.writeUInt16LE(1, at + 4); // colour planes
    header.writeUInt16LE(32, at + 6); // bits per pixel
    header.writeUInt32LE(data.length, at + 8);
    header.writeUInt32LE(offset, at + 12);
    offset += data.length;
  });
  writeFileSync(file, Buffer.concat([header, ...images.map((e) => e.data)]));
}

function tauriIcon(input, output, pngSizes) {
  const png = pngSizes ? ` --png ${pngSizes.join(',')}` : '';
  execSync(`pnpm --dir apps/tauri exec tauri icon "${path.resolve(BRAND_DIR, input)}" --output "${output}"${png}`, { cwd: ROOT, stdio: 'inherit' });
}

const pts = sampleStroke();
const previewDir = path.join(BRAND_DIR, 'preview');
mkdirSync(previewDir, { recursive: true });
for (const v of Object.values(VARIANTS)) {
  writeFileSync(path.join(BRAND_DIR, v.file), renderVariant(v, pts, STABLE_INK));
  writeFileSync(path.join(previewDir, v.file), renderVariant(v, pts, PREVIEW_INK));
}
if (process.argv.includes('--svg-only')) process.exit(0);

tauriIcon(VARIANTS.master.file, ICONS_DIR);

const renderDir = mkdtempSync(path.join(tmpdir(), 'app-icon-'));
try {
  const smallDir = path.join(renderDir, 'small');
  const largeDir = path.join(renderDir, 'large');
  tauriIcon(VARIANTS.small.file, smallDir, [...new Set([...ICO_SMALL_PX, ...Object.values(SMALL_PNGS)])]);
  tauriIcon(VARIANTS.master.file, largeDir, ICO_LARGE_PX);

  const load = (dir, px) => ({ px, data: readFileSync(path.join(dir, `${px}x${px}.png`)) });
  const images = [...ICO_SMALL_PX.map((px) => load(smallDir, px)), ...ICO_LARGE_PX.map((px) => load(largeDir, px))];
  images.sort((a, b) => (a.px === WINDOW_ICON_PX ? -1 : b.px === WINDOW_ICON_PX ? 1 : a.px - b.px));
  writeIco(path.join(ICONS_DIR, 'icon.ico'), images);

  for (const [name, px] of Object.entries(SMALL_PNGS)) {
    copyFileSync(path.join(smallDir, `${px}x${px}.png`), path.join(ICONS_DIR, name));
  }
} finally {
  rmSync(renderDir, { recursive: true, force: true });
}

execSync('cargo xtask icons --channel preview', { cwd: ROOT, stdio: 'inherit' });
console.log('Stable and Preview icons written under assets/brand/');
