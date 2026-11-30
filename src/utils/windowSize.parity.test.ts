/** 校验 Rust `window_size.rs` 的窗口尺寸常量与前端缩放预设、卡片网格断点、`tauri.conf.json` 主窗口尺寸保持一致。 */
import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { VALID_UI_SCALES, appZoomFactor } from './density';

const here = path.dirname(fileURLToPath(import.meta.url));
const windowSizeRs = fs.readFileSync(path.resolve(here, '../../src-tauri/src/window_size.rs'), 'utf8');

/** 解析 `pub const NAME: f64 = 800.0;`；缺失返回 null。 */
function rustF64Const(name: string): number | null {
  const m = windowSizeRs.match(new RegExp(`const\\s+${name}\\s*:\\s*f64\\s*=\\s*([\\d.]+)\\s*;`));
  return m ? Number(m[1]) : null;
}

/** 解析 `ui_zoom_factor` 的 `Some("110") => 1.1` 分支。 */
function rustZoomArms(): Map<string, number> {
  const body = windowSizeRs.match(/fn\s+ui_zoom_factor[\s\S]*?\n}/);
  const arms = new Map<string, number>();
  if (!body) return arms;
  for (const m of body[0].matchAll(/Some\("(\d+)"\)\s*=>\s*([\d.]+)/g)) {
    arms.set(m[1], Number(m[2]));
  }
  return arms;
}

describe('window_size.rs parity', () => {
  it('ui_zoom_factor covers every non-default frontend ui_scale preset with the same factor', () => {
    const arms = rustZoomArms();
    const presets = [...VALID_UI_SCALES].filter((s) => appZoomFactor(s) !== 1);
    expect([...arms.keys()].sort()).toEqual(presets.sort());
    for (const [scale, factor] of arms) {
      expect(factor, `ui_scale ${scale}`).toBe(appZoomFactor(scale));
    }
  });

  it('FOUR_COLUMN_CONTENT_WIDTH is the content width where the card grid leaves the 2-column breakpoint', () => {
    const width = rustF64Const('FOUR_COLUMN_CONTENT_WIDTH');
    expect(width, 'FOUR_COLUMN_CONTENT_WIDTH not found').not.toBeNull();
    const breakpoint = `@container content (max-width: ${width! - 1}px)`;
    for (const file of ['components-featured.css', 'components-categories.css']) {
      const css = fs.readFileSync(path.resolve(here, '../styles', file), 'utf8');
      expect(css, file).toContain(breakpoint);
    }
  });

  it('DEFAULT_WIDTH / MIN_WIDTH / MIN_HEIGHT equal the main window sizes in tauri.conf.json', () => {
    const conf = JSON.parse(fs.readFileSync(path.resolve(here, '../../src-tauri/tauri.conf.json'), 'utf8')) as {
      app: { windows: { label: string; width: number; minWidth: number; minHeight: number }[] };
    };
    const main = conf.app.windows.find((w) => w.label === 'main');
    expect(main, 'main window not found').toBeDefined();
    expect(rustF64Const('DEFAULT_WIDTH')).toBe(main!.width);
    expect(rustF64Const('MIN_WIDTH')).toBe(main!.minWidth);
    expect(rustF64Const('MIN_HEIGHT')).toBe(main!.minHeight);
  });
});
