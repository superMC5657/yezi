/** 静态契约测试：精选（4 / 2 / 1 列）与分类（2 / 1 列）的卡片网格按同一个内容区容器的宽度切换列数。 */
import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { ONE_COLUMN_MAX_WIDTH, TWO_COLUMN_MAX_WIDTH, contentContainerQuery } from '../test-utils/cardGrid';

const here = path.dirname(fileURLToPath(import.meta.url));
const read = (name: string) => fs.readFileSync(path.join(here, name), 'utf8');

const TWO_COLUMNS = contentContainerQuery(TWO_COLUMN_MAX_WIDTH);
const ONE_COLUMN = contentContainerQuery(ONE_COLUMN_MAX_WIDTH);

describe('featured / categories grid breakpoints', () => {
  it('content area is the shared inline-size container', () => {
    expect(read('layout-content.css')).toMatch(/\.content-area\s*\{[^}]*container:\s*content\s*\/\s*inline-size;/);
  });

  it('featured grid switches to two columns, then one', () => {
    const css = read('components-featured.css');
    expect(css).toContain(TWO_COLUMNS);
    expect(css).toContain(ONE_COLUMN);
  });

  it('categories grid is two equal columns that collapse to one below the wide breakpoint', () => {
    const css = read('components-categories.css');
    expect(css).toMatch(/\.category-grid\s*\{[^}]*grid-template-columns:\s*repeat\(2, minmax\(0, 1fr\)\);/);
    expect(css.slice(css.indexOf(TWO_COLUMNS))).toMatch(/grid-template-columns:\s*minmax\(0, 1fr\);/);
    expect(css).toContain(TWO_COLUMNS);
    expect(css).not.toContain('span ');
  });

  it('categories grid switches columns on content width, not viewport width', () => {
    const css = read('components-categories.css');
    expect(css).not.toMatch(/@media\s*\(max-width:\s*(1120|640)px\)/);
  });
});
