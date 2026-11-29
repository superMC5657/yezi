// Generates the brand icon and bakes every platform icon from it.
//
// The mark is a single marker stroke (a sprout: stem, right leaf, left leaf) on a white tile.
// Pen pressure and ink colour vary along the stroke: it lands heavy and dark green, then thins
// and fades to light green toward the lift-off. SVG has no along-the-path gradient or variable
// stroke width, so the stroke is emitted as overlapping round stamps, each with its own radius
// and colour.
//
// Outputs:
//   app-icon.svg        master, used for every size above 32 px
//   app-icon-small.svg  heavier, less tapered cut for 32 px and below (favicon, title bar, ICO 16–32)
//   src-tauri/icons/*   via `tauri icon`, with the ≤32 px slots replaced by the small cut
//
// Usage: pnpm icons            (pass --svg-only to rewrite just the two SVGs)

import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { execSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const ICONS_DIR = path.join(ROOT, 'src-tauri', 'icons');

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

const INK_DARK = [20, 110, 55];
const INK_LIGHT = [150, 226, 170];
const TILE_FILL = '#FFFFFF';
const TILE_RIM = '#DDE7E0';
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

function renderVariant(v, pts) {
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
    const ink = INK_DARK.map((c, j) => c + (INK_LIGHT[j] - c) * fade);
    stamps.push(
      `<circle cx="${num(p.x * scale + offX)}" cy="${num(p.y * scale + offY)}" r="${num((baseWidth * pressure) / 2)}" fill="${hex(ink)}"/>`,
    );
  }

  const half = v.rimWidth / 2;
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${CANVAS} ${CANVAS}" width="${CANVAS}" height="${CANVAS}">`,
    `<rect x="${num(v.tileInset + half)}" y="${num(v.tileInset + half)}" width="${num(tile - v.rimWidth)}" height="${num(tile - v.rimWidth)}" rx="${num(tileRadius)}" fill="${TILE_FILL}" stroke="${TILE_RIM}" stroke-width="${v.rimWidth}"/>`,
    `<g>`,
    ...stamps,
    `</g>`,
    `</svg>`,
    '',
  ].join('\n');
}

/** ICONDIR entries: width 0 means 256. */
function readIco(file) {
  const buf = readFileSync(file);
  const count = buf.readUInt16LE(4);
  const entries = [];
  for (let i = 0; i < count; i++) {
    const at = 6 + i * 16;
    const size = buf.readUInt32LE(at + 8);
    const offset = buf.readUInt32LE(at + 12);
    entries.push({ px: buf[at] || 256, head: buf.subarray(at, at + 8), data: buf.subarray(offset, offset + size) });
  }
  return entries;
}

function writeIco(file, entries) {
  entries.sort((a, b) => a.px - b.px);
  const header = Buffer.alloc(6 + entries.length * 16);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(entries.length, 4);
  let offset = header.length;
  entries.forEach((e, i) => {
    const at = 6 + i * 16;
    e.head.copy(header, at);
    header.writeUInt32LE(e.data.length, at + 8);
    header.writeUInt32LE(offset, at + 12);
    offset += e.data.length;
  });
  writeFileSync(file, Buffer.concat([header, ...entries.map((e) => e.data)]));
}

function tauriIcon(input, output) {
  execSync(`pnpm exec tauri icon "${input}" --output "${output}"`, { cwd: ROOT, stdio: 'inherit' });
}

const SMALL_MAX_PX = 32;
const SMALL_PNGS = ['32x32.png', 'Square30x30Logo.png'];

const pts = sampleStroke();
for (const v of Object.values(VARIANTS)) writeFileSync(path.join(ROOT, v.file), renderVariant(v, pts));
if (process.argv.includes('--svg-only')) process.exit(0);

tauriIcon(VARIANTS.master.file, ICONS_DIR);

const smallDir = mkdtempSync(path.join(tmpdir(), 'app-icon-small-'));
try {
  tauriIcon(VARIANTS.small.file, smallDir);
  const merged = [
    ...readIco(path.join(smallDir, 'icon.ico')).filter((e) => e.px <= SMALL_MAX_PX),
    ...readIco(path.join(ICONS_DIR, 'icon.ico')).filter((e) => e.px > SMALL_MAX_PX),
  ];
  writeIco(path.join(ICONS_DIR, 'icon.ico'), merged);
  for (const name of SMALL_PNGS) copyFileSync(path.join(smallDir, name), path.join(ICONS_DIR, name));
} finally {
  rmSync(smallDir, { recursive: true, force: true });
}

console.log('Brand icon written: app-icon.svg, app-icon-small.svg, src-tauri/icons/');
