/** 静态契约测试：精选与分类的卡片网格按同一个内容区容器、同一组宽度断点切换 4 / 2 / 1 列。 */
import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const read = (name: string) => fs.readFileSync(path.join(here, name), 'utf8');

const TWO_COLUMNS = '@container content (max-width: 799px)';
const ONE_COLUMN = '@container content (max-width: 439px)';

describe('featured / categories grid breakpoints', () => {
  it('content area is the shared inline-size container', () => {
    expect(read('layout-content.css')).toMatch(/\.content-area\s*\{[^}]*container:\s*content\s*\/\s*inline-size;/);
  });

  it.each(['components-featured.css', 'components-categories.css'])('%s switches columns on the shared breakpoints', (file) => {
    const css = read(file);
    expect(css).toContain(TWO_COLUMNS);
    expect(css).toContain(ONE_COLUMN);
  });

  it('categories grid switches columns on content width, not viewport width', () => {
    const css = read('components-categories.css');
    expect(css).not.toMatch(/@media\s*\(max-width:\s*(1120|640)px\)/);
  });
});
