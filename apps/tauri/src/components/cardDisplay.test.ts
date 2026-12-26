import { expect, it } from 'vitest';
import { cardDescription } from './cardDisplay';

it.each([
  ['zh-CN', '用于管理开源软件项目的工具'],
  ['en-US', 'Shows “No description available” for missing entries'],
])('keeps a curated description containing a fallback phrase in %s', (locale, text) => {
  const row = { description: text, category: 'external', is_cataloged: true };
  expect(cardDescription(row, locale, 'fallback')).toBe(text);
  expect(cardDescription({ ...row, is_cataloged: false }, locale, 'fallback')).toBe('fallback');
  expect(cardDescription({ ...row, description: 'No description available' }, locale, 'fallback')).toBe('fallback');
});
