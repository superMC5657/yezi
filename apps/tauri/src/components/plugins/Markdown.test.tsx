import { cleanup, render } from '@testing-library/react';
import { marked } from 'marked';
import { afterEach, expect, it, vi } from 'vitest';
import { PluginMarkdown } from './Markdown';

afterEach(cleanup);

function show(source: string) {
  const { container } = render(<PluginMarkdown source={source} />);
  // Anything that could navigate, load or run.
  expect(container.querySelector('a, img, script, style, iframe, object, svg, video, audio, form, input, link, [href], [src], [srcset], [style], [onclick], [onerror]')).toBeNull();
  return container.firstElementChild!;
}

it('keeps headings, lists, emphasis, tables and code', () => {
  const root = show('# A &amp; \\*B\\*\n\n1. **one**\n2. *two* ~~three~~\n   - [x] `a<b &amp;`\n\n> q\n\n---\n\n|n|v|\n|-|:-:|\n|1|2|\n\n```js\nlet a = "<b>";\n```');
  expect(root.querySelector('h1')?.textContent).toBe('A & *B*');
  expect(root.querySelectorAll('ol > li')).toHaveLength(2);
  expect(root.querySelector('strong')?.textContent).toBe('one');
  expect(root.querySelector('del')?.textContent).toBe('three');
  expect(root.querySelector('ol ul > li')?.textContent).toBe('☑ a<b &amp;');
  expect(root.querySelector('blockquote')?.textContent).toBe('q');
  expect(root.querySelector('hr')).toBeTruthy();
  expect(root.querySelector('td[align=center]')?.textContent).toBe('2');
  expect(root.querySelector('pre code')?.textContent).toBe('let a = "<b>";');
});

it.each([
  ['<script>fetch("https://x.test")</script>', '<script>fetch("https://x.test")</script>'],
  ['a <img src="https://x.test/p.png" onerror="run()"> b', 'a <img src="https://x.test/p.png" onerror="run()"> b'],
  ['![logo](https://x.test/p.png "t")', 'logo'],
  ['[open](javascript:alert(1))', 'open'],
  ['[open][r]\n\n[r]: https://x.test', 'open'],
  ['![pic][r]\n\n[r]: https://x.test/p.png', 'pic'],
  ['<https://x.test> https://y.test www.z.test a@b.test', 'https://x.test https://y.test www.z.test a@b.test'],
  ['[![logo](https://x.test/p.png)](https://x.test)', 'logo'],
  ['<details open><summary>S</summary><svg onload="run()"></svg></details>', '<details open><summary>S</summary><svg onload="run()"></svg></details>'],
  ['&lt;img src=x&gt; &#60;b&#x3E; &constructor;', '<img src=x> <b> &constructor;'],
])('shows %s as plain words', (source, text) => {
  expect(show(source).textContent?.trim()).toBe(text);
});

it('does not inherit extensions registered for the README', () => {
  const lexer = vi.spyOn(marked, 'lexer');
  show('text');
  expect(lexer).not.toHaveBeenCalled();
});

it('falls back to the source when nesting cannot be followed, and shows long tables in full', () => {
  const deep = '>'.repeat(6000) + ' end';
  expect(show(deep).textContent).toContain('end');
  cleanup();
  const nested = show('> '.repeat(100) + 'inner');
  expect(nested.querySelectorAll('blockquote').length).toBeLessThan(40);
  expect(nested.textContent).toContain('inner');
  cleanup();
  const row = '|' + 'cell|'.repeat(60) + '\n';
  const table = show(row + '|' + '-|'.repeat(60) + '\n' + row.repeat(200));
  expect(table.querySelectorAll('tbody tr')).toHaveLength(200);
});
