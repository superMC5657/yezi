/** 测试移入收录入口状态：精选收录优先排除，本地库/草稿为已移入，其余可移入。 */
import { describe, expect, it } from 'vitest';
import { resolveMoveInState } from './moveInState';

describe('resolveMoveInState', () => {
  it.each([
    ['蓝标', { is_cataloged: true, is_verified: true }, false, 'official'],
    ['蓝标即使草稿存在仍为精选', { is_cataloged: true, is_verified: true }, true, 'official'],
    ['远端目录行', { is_cataloged: true, source: 'remote' }, false, 'official'],
    ['转正归档草稿（id 仍在草稿集）', { is_cataloged: true, source: 'remote' }, true, 'official'],
    ['收录位缺席按分类兜底为精选', { category: 'dev' }, false, 'official'],
    ['本地库黄标', { is_cataloged: true, source: 'local' }, false, 'moved_in'],
    ['已提交本地库', { is_cataloged: true, status: 'submitted' }, false, 'moved_in'],
    ['草稿行', { is_cataloged: true, source: 'custom' }, false, 'moved_in'],
    ['未收录但草稿已存在', { is_cataloged: false }, true, 'moved_in'],
    ['未收录', { is_cataloged: false }, false, 'available'],
    ['收录位缺席且 external', { category: 'external' }, false, 'available'],
  ] as const)('%s', (_label, app, existing, expected) => {
    expect(resolveMoveInState(app, existing)).toBe(expected);
  });
});
