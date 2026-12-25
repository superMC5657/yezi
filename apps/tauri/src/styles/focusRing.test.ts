/** 静态契约测试：键盘焦点只用中性的 --focus-ring，品牌色留给选中与开启。 */
import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));

/** 选择器带 :focus 的规则，形如 `文件: 选择器 { 声明 }`。 */
const focusRules = fs
  .readdirSync(here)
  .filter((name) => name.endsWith('.css'))
  .flatMap((name) => {
    const css = fs.readFileSync(path.join(here, name), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
    return [...css.matchAll(/([^{}]*:focus[^{}]*)\{([^{}]*)\}/g)].map(
      ([, selector, body]) => `${name}: ${selector.trim()} { ${body.replace(/\s+/g, ' ').trim()} }`,
    );
  });

describe('keyboard focus styles', () => {
  it('draws one neutral outline for every control', () => {
    expect(focusRules).toContain(
      'base.css: :focus-visible { outline: 1px solid var(--focus-ring); outline-offset: 1px; }',
    );
  });

  it('never signals focus with the brand color or redefines the outline per component', () => {
    const offenders = focusRules.filter(
      (rule) => !rule.startsWith('base.css:') && /--brand-|outline: (?!none)/.test(rule),
    );
    expect(offenders).toEqual([]);
  });
});
