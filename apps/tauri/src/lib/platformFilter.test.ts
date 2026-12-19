/** 设备平台全局过滤器测试。 */
import { describe, expect, it } from 'vitest';

interface BaselineApp {
  platforms?: string[];
}

// 单选平台匹配的基线特征化断言函数。
function baselineMatchPlatform(app: BaselineApp, platform: string): boolean {
  if (platform === 'all') return true;
  if (!app.platforms || app.platforms.length === 0) {
    return platform === 'windows';
  }
  return app.platforms.some((p) => p.toLowerCase() === platform.toLowerCase());
}

describe('baseline: single-select matchPlatform (selectors.matchPlatform)', () => {
  it("matches everything when platform is 'all'", () => {
    expect(baselineMatchPlatform({ platforms: ['linux'] }, 'all')).toBe(true);
    expect(baselineMatchPlatform({}, 'all')).toBe(true);
  });

  it('treats missing/empty platforms as windows-only', () => {
    expect(baselineMatchPlatform({}, 'windows')).toBe(true);
    expect(baselineMatchPlatform({ platforms: [] }, 'windows')).toBe(true);
    expect(baselineMatchPlatform({}, 'linux')).toBe(false);
    expect(baselineMatchPlatform({ platforms: [] }, 'ios')).toBe(false);
  });

  it('matches case-insensitively', () => {
    expect(baselineMatchPlatform({ platforms: ['Windows'] }, 'windows')).toBe(true);
    expect(baselineMatchPlatform({ platforms: ['macOS'] }, 'MACOS')).toBe(true);
  });

  it('rejects non-listed platforms', () => {
    expect(baselineMatchPlatform({ platforms: ['linux'] }, 'windows')).toBe(false);
  });
});

/** 多选集合语义与 formatPlatformLabels 单元测试。 */
import {
  PLATFORM_IDS,
  formatPlatformLabels,
  isPlatformLoading,
  matchPlatformSetWithLoading,
  matchPlatformSet,
  normalizePlatform,
  parseSelectedPlatformArray,
  togglePlatformSet,
} from './platformFilter';
import type { PlatformId } from './platformFilter';

describe('platformFilter: multi-select set semantics', () => {
  it('hides unresolved rows only when no platform is selected', () => {
    const app = { id: 'external/pending', platforms: [] };
    const unresolved = new Set<string>();
    expect(isPlatformLoading(app, unresolved)).toBe(true);
    expect(matchPlatformSetWithLoading(app, new Set(), unresolved)).toBe(false);
    expect(matchPlatformSetWithLoading(app, new Set(['linux']), unresolved)).toBe(true);
    const confirmed = new Set([app.id]);
    expect(matchPlatformSetWithLoading(app, new Set(['linux']), confirmed)).toBe(false);
    expect(matchPlatformSetWithLoading(app, new Set(['other']), confirmed)).toBe(true);
  });

  it('exposes the five OS ids plus the virtual other bucket', () => {
    expect(PLATFORM_IDS).toEqual(['windows', 'macos', 'linux', 'ios', 'android', 'other']);
  });

  it('normalizePlatform lowercases ids', () => {
    expect(normalizePlatform('Windows')).toBe('windows');
    expect(normalizePlatform('MACOS')).toBe('macos');
  });

  it('matches case-insensitively against the selected set', () => {
    expect(matchPlatformSet({ platforms: ['Windows'] }, new Set(['windows']))).toBe(true);
    expect(matchPlatformSet({ platforms: ['macOS'] }, new Set(['MacOS']))).toBe(true);
    expect(matchPlatformSet({ platforms: ['linux'] }, new Set(['windows']))).toBe(false);
  });

  it('empty/missing-platforms app matches the virtual other bucket only', () => {
    expect(matchPlatformSet({}, new Set(['other']))).toBe(true);
    expect(matchPlatformSet({ platforms: [] }, new Set(['other']))).toBe(true);
    expect(matchPlatformSet({}, new Set(['windows']))).toBe(false);
    expect(matchPlatformSet({ platforms: [] }, new Set(['windows']))).toBe(false);
    expect(matchPlatformSet({}, new Set(['linux', 'ios']))).toBe(false);
    expect(matchPlatformSet({ platforms: [] }, new Set(['linux', 'ios']))).toBe(false);
    // 具名 OS 应用永不落入 other 桶
    expect(matchPlatformSet({ platforms: ['windows'] }, new Set(['other']))).toBe(false);
    expect(matchPlatformSet({ platforms: ['ios'] }, new Set(['other']))).toBe(false);
  });

  it('discards unknown ids at set-construction (matches known ids only)', () => {
    expect(matchPlatformSet({ platforms: ['windows'] }, new Set(['windows', 'amigaos']))).toBe(true);
    expect(matchPlatformSet({ platforms: ['amigaos'] }, new Set(['windows']))).toBe(false);
    expect(matchPlatformSet({ platforms: ['windows'] }, new Set(['amigaos']))).toBe(false);
  });

  it('full-select matches all apps', () => {
    const all = new Set(PLATFORM_IDS);
    expect(matchPlatformSet({ platforms: ['ios'] }, all)).toBe(true);
    expect(matchPlatformSet({}, all)).toBe(true);
    expect(matchPlatformSet({ platforms: [] }, all)).toBe(true);
    expect(matchPlatformSet({ platforms: ['android', 'linux'] }, all)).toBe(true);
  });

  it('toggle adds a missing id (returns the next Set)', () => {
    expect(togglePlatformSet(new Set<PlatformId>(['windows']), 'linux')).toEqual(
      new Set(['windows', 'linux'])
    );
  });

  it('toggle removes a present id (returns the next Set)', () => {
    expect(togglePlatformSet(new Set<PlatformId>(['windows', 'linux']), 'linux')).toEqual(
      new Set(['windows'])
    );
  });

  it('toggle-last-one allows the empty set (select-nothing is valid)', () => {
    expect(togglePlatformSet(new Set<PlatformId>(['windows']), 'windows')).toEqual(
      new Set<PlatformId>([])
    );
  });

  it('toggle chain can empty all 6 then re-add (empty matches nothing)', () => {
    let current: Set<PlatformId> = new Set(PLATFORM_IDS);
    for (const id of PLATFORM_IDS) {
      current = togglePlatformSet(current, id);
    }
    expect(current).toEqual(new Set<PlatformId>([]));
    // 空选择时不匹配任何应用 -> 各页面展示筛选为空引导界面
    expect(matchPlatformSet({ platforms: ['windows'] }, current)).toBe(false);
    expect(matchPlatformSet({}, current)).toBe(false);
    // 重新勾选恢复有效匹配
    expect(togglePlatformSet(current, 'linux')).toEqual(new Set(['linux']));
  });

  it('toggle with unknown id is a no-op returning an equal copy (no fallback-to-all)', () => {
    const prev = new Set<PlatformId>(['windows', 'linux']);
    const next = togglePlatformSet(prev, 'amigaos');
    expect(next).toEqual(prev);
    expect(next).not.toBe(prev);
  });

  it('parseSelectedPlatformArray([]) -> empty Set (no fallback-to-all)', () => {
    expect(parseSelectedPlatformArray([])).toEqual(new Set<PlatformId>([]));
  });

  it('parseSelectedPlatformArray(null/undefined) -> empty Set', () => {
    expect(parseSelectedPlatformArray(null)).toEqual(new Set<PlatformId>([]));
    expect(parseSelectedPlatformArray(undefined)).toEqual(new Set<PlatformId>([]));
  });

  it('parseSelectedPlatformArray(unknown-only) -> empty Set (valid, not corrupt)', () => {
    expect(parseSelectedPlatformArray(['amigaos'])).toEqual(new Set<PlatformId>([]));
    expect(parseSelectedPlatformArray(['amigaos', 'commodore64'])).toEqual(new Set<PlatformId>([]));
  });

  it('parseSelectedPlatformArray whitelists unknown ids and lowercases known ones', () => {
    expect(parseSelectedPlatformArray(['windows', 'amigaos'])).toEqual(new Set(['windows']));
    expect(parseSelectedPlatformArray(['WINDOWS', 'Ios'])).toEqual(new Set(['windows', 'ios']));
  });

  it('unknown-only selection matches nothing (empty-filter premise)', () => {
    const unknownOnly = parseSelectedPlatformArray(['amigaos']);
    expect(unknownOnly.size).toBe(0);
    expect(matchPlatformSet({ platforms: ['windows'] }, unknownOnly)).toBe(false);
    expect(matchPlatformSet({}, unknownOnly)).toBe(false);
  });
});

describe('formatPlatformLabels', () => {
  it('按传入顺序输出展示名，大小写不敏感，未知平台原样保留', () => {
    expect(formatPlatformLabels(['windows', 'MacOS', 'linux'])).toBe('Windows, macOS, Linux');
    expect(formatPlatformLabels(['harmony', 'ios'])).toBe('harmony, iOS');
    expect(formatPlatformLabels([])).toBe('');
  });
});
