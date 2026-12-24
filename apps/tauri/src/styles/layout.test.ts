// @vitest-environment node
/** 页面布局的静态契约，规则见 docs/guides/layout.md：数值只来自 `config/yezi.toml`，宽度判断随界面缩放换算。 */
import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { preprocessCSS, resolveConfig } from 'vite';
import { CONFIG_PATH, layoutPlugin, layoutTokens } from '../../vite.layout';

const here = path.dirname(fileURLToPath(import.meta.url));
const read = (file: string) => fs.readFileSync(path.join(here, file), 'utf8');
const withoutComments = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, '');
const styles = fs.readdirSync(here).filter((name) => name.endsWith('.css'));

const SAMPLE = `
[layout]
content_max_width = 1000
settings_max_width = 500
gutter_percent = 5
gutter_min = 10
gutter_max = 40
card_gap = 10
compact_card_min_width = 100
wide_card_min_width = 300
hero_visual_min_width = 450
list_row_compact_max_window = 700
`;

describe('layout tokens', () => {
  it('turn the card widths into the width each column count needs', () => {
    expect(layoutTokens(SAMPLE)).toEqual({
      'content-max-width': '1000px',
      'settings-max-width': '500px',
      gutter: 'clamp(10px, 5cqw, 40px)',
      'card-gap': '10px',
      'hero-visual-min-width': '450px',
      'list-row-compact-max-window': '700px',
      'compact-2': '210px',
      'compact-4': '430px',
      'wide-2': '610px',
      'wide-4': '1230px',
    });
  });

  it.each(['', '0', '-16', 'abc'])('reject a card gap of "%s"', (value) => {
    const broken = SAMPLE.replace('card_gap = 10', value && `card_gap = ${value}`);
    expect(() => layoutTokens(broken)).toThrow('[layout].card_gap');
  });

  it('are filled into every stylesheet from the product config', async () => {
    const config = await resolveConfig(
      { configFile: false, css: { postcss: { plugins: [layoutPlugin] } } },
      'build',
    );
    const tokens = layoutTokens(fs.readFileSync(CONFIG_PATH, 'utf8'));
    for (const name of styles.filter((name) => read(name).includes('layout('))) {
      const { code } = await preprocessCSS(read(name), path.join(here, name), config);
      expect(withoutComments(code), name).not.toContain('layout(');
      if (name !== 'layout-content.css') continue;
      for (const columns of ['compact-2', 'compact-4', 'wide-2', 'wide-4']) {
        expect(code).toContain(`@container content (min-width: ${tokens[columns]})`);
      }
    }
  });
});

describe('width rules follow the interface scale', () => {
  // `.app-window` 用 zoom 缩放：@media 仍按缩放前的窗口宽度判断，vw / vh 会被多放大一次。
  it.each(styles)('%s asks containers, not the viewport', (name) => {
    const css = withoutComments(read(name));
    expect(css).not.toMatch(/@media[^{]*\((min|max)-(width|height)/);
    expect(css).not.toMatch(/\d(vw|vh|dvw|dvh|svh|lvh)\b/);
  });

  it('the window and the content column are the containers', () => {
    expect(read('base.css')).toMatch(/\.app-window\s*\{[^}]*container:\s*app-window\s*\/\s*size;/);
    // 声明在内容列上：内容区可以比最大宽度更宽，按它判断会多排一列。
    expect(read('layout-content.css')).toMatch(/\.content-area > \*\s*\{[^}]*container:\s*content\s*\/\s*inline-size;/);
  });
});

describe('page card grids', () => {
  it.each(styles)('%s does not choose its own column count from the content width', (name) => {
    const css = withoutComments(read(name));
    expect(css).not.toMatch(/@container content[^{]*\dpx/);
    expect(css).not.toMatch(/repeat\(auto-(fill|fit)/);
  });

  it.each([
    ['FeaturedView.tsx', 'compact', 2],
    ['CategoriesView.tsx', 'wide', 1],
    ['LaunchpadView.tsx', 'wide', 2],
  ])('%s uses the shared %s grid', (view, size, grids) => {
    const source = fs.readFileSync(path.join(here, '../views', view), 'utf8');
    expect(source.match(/className="card-grid [^"]*"/g)).toHaveLength(grids);
    expect(source.split(`card-grid card-grid-${size}`)).toHaveLength(grids + 1);
  });
});
