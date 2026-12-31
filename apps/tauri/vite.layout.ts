import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import type { CSSOptions } from 'vite';
import { parseTomlSections } from './src/config/toml';

export const CONFIG_PATH = fileURLToPath(new URL('../../config/yezi.toml', import.meta.url));

/**
 * 样式里 `layout(<名称>)` 可用的值，全部取自 `config/yezi.toml` 的 `[layout]`，规则见 docs/guides/layout.md。
 * `compact-4` 这类名称是「一行放下 4 张紧凑卡片所需的宽度」，与 Rust 端的 `width_for_columns` 同一算法。
 */
export function layoutTokens(toml: string): Record<string, string> {
  const section = parseTomlSections(toml)['layout'] ?? {};
  const read = (key: string) => {
    const value = Number(section[key]);
    if (!(value > 0)) throw new Error(`config/yezi.toml: [layout].${key} must be a positive number`);
    return value;
  };
  const gap = read('card_gap');
  const tokens: Record<string, string> = {
    'content-max-width': `${read('content_max_width')}px`,
    'settings-max-width': `${read('settings_max_width')}px`,
    'gutter-min': `${read('gutter_min')}px`,
    // cqw 以窗口主体为准，并随界面缩放换算；vw 在 zoom 里会被多放大一次。
    gutter: `clamp(${read('gutter_min')}px, ${read('gutter_percent')}cqw, ${read('gutter_max')}px)`,
    'card-gap': `${gap}px`,
    'hero-visual-min-width': `${read('hero_visual_min_width')}px`,
    'list-row-compact-max-window': `${read('list_row_compact_max_window')}px`,
  };
  // 弹窗高度相对遮罩的内容区，边距已由遮罩的 padding 让出。
  tokens['modal-margin'] = `${read('modal_margin')}px`;
  tokens['modal-max-height'] = `${read('modal_height_percent')}%`;
  for (const size of ['sm', 'md', 'lg', 'xl']) tokens[`modal-${size}`] = `${read(`modal_${size}_width`)}px`;
  for (const size of ['compact', 'wide']) {
    const card = read(`${size}_card_min_width`);
    for (const columns of [2, 4]) tokens[`${size}-${columns}`] = `${card * columns + gap * (columns - 1)}px`;
  }
  return tokens;
}

type PostcssPlugins = NonNullable<Exclude<CSSOptions['postcss'], string | undefined>['plugins']>;

/** 打包样式时把 `layout(<名称>)` 换成实际数值；容器查询的条件里不能用 CSS 变量，只能在这一步替换。 */
export const layoutPlugin: PostcssPlugins[number] = {
  postcssPlugin: 'yezi-layout',
  Once(root, { result }) {
    const tokens = layoutTokens(readFileSync(CONFIG_PATH, 'utf8'));
    const fill = (text: string) =>
      text.replace(/\blayout\(([\w-]+)\)/g, (_, name: string) => {
        if (!(name in tokens)) throw new Error(`unknown layout token: ${name}`);
        return tokens[name];
      });
    root.walkDecls((decl) => {
      decl.value = fill(decl.value);
    });
    root.walkAtRules((rule) => {
      rule.params = fill(rule.params);
    });
    // 开发时改动 yezi.toml 也会重新生成样式。
    result.messages.push({ type: 'dependency', plugin: 'yezi-layout', file: CONFIG_PATH, parent: result.opts.from });
  },
};
