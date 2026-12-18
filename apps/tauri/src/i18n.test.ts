import { existsSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import enUS from '../../../assets/locales/en-US.json';
import zhCN from '../../../assets/locales/zh-CN.json';
import type { SeedRelation } from './types';
import { seedPhrase } from './views/FeaturedView/reasons';
import { describe, it, expect, beforeEach, vi } from 'vitest';
import i18n, { changeUiLanguage, chooseStartupLanguage, getSystemLanguage } from './i18n';

describe('i18n core configuration and language switching', () => {
  beforeEach(async () => {
    await i18n.changeLanguage('zh-CN');
  });

  it('initializes with zh-CN translations by default', () => {
    expect(i18n.language).toBe('zh-CN');
    expect(i18n.t('common.save')).toBe('保存');
    expect(i18n.t('settings.appearance')).toBe('外观');
    expect(i18n.t('nav.items.home')).toBe('精选');
  });

  it('switches to en-US and returns correct English text', async () => {
    await i18n.changeLanguage('en-US');
    expect(i18n.language).toBe('en-US');
    expect(i18n.t('common.save')).toBe('Save');
    expect(i18n.t('settings.appearance')).toBe('Appearance');
    expect(i18n.t('nav.items.home')).toBe('Featured');
    expect(i18n.t('titlebar.search_placeholder')).toContain('Search');
  });

  it('handles interpolation parameters correctly in both languages', async () => {
    expect(i18n.t('trends.stars_gained_today', { count: 5 })).toBe('今日 +5');

    await i18n.changeLanguage('en-US');
    expect(i18n.t('trends.stars_gained_today', { count: 5 })).toBe('+5 today');
  });

  it('falls back to zh-CN when key exists in fallback', async () => {
    await i18n.changeLanguage('en-US');
    // 测试不存在键的回退行为
    expect(i18n.t('non_existent.key' as any)).toBe('non_existent.key');
  });

  it('loads a missing locale on demand without letting a late switch override a newer request', async () => {
    i18n.removeResourceBundle('en-US', 'translation');
    const english = changeUiLanguage('en-US');
    await changeUiLanguage('zh-CN');
    await english;
    expect(i18n.language).toBe('zh-CN');
    expect(i18n.hasResourceBundle('en-US', 'translation')).toBe(false);

    await changeUiLanguage('en-US');
    expect(i18n.t('nav.items.home')).toBe('Featured');
    expect(document.documentElement.lang).toBe('en-US');
  });

  it('uses saved settings when ready but starts in the system language if settings IPC stalls', async () => {
    vi.useFakeTimers();
    try {
      await expect(chooseStartupLanguage(Promise.resolve({ language: 'en-US' }))).resolves.toBe('en-US');
      expect(vi.getTimerCount()).toBe(0);
      let finish!: (settings: Record<string, string>) => void;
      const pending = new Promise<Record<string, string>>(resolve => { finish = resolve; });
      const initial = chooseStartupLanguage(pending);
      await vi.advanceTimersByTimeAsync(350);
      await expect(initial).resolves.toBe(getSystemLanguage());
      finish({ language: 'en-US' });
      await expect(pending).resolves.toEqual({ language: 'en-US' });
    } finally {
      vi.useRealTimers();
    }
  });

  it('detects system language correctly', () => {
    const detected = getSystemLanguage();
    expect(['zh-CN', 'en-US']).toContain(detected);
  });
});

describe('the single shared locale contract', () => {
  function leaves(root: Record<string, unknown>, prefix = ''): [string, string][] {
    return Object.entries(root).flatMap(([key, value]): [string, string][] => {
      const name = prefix ? `${prefix}.${key}` : key;
      if (typeof value === 'string') return [[name, value]];
      if (!value || typeof value !== 'object' || Array.isArray(value)) {
        throw new Error(`Invalid locale leaf: ${name}`);
      }
      return leaves(value as Record<string, unknown>, name);
    });
  }

  function placeholders(message: string): string[] {
    return [...new Set(Array.from(message.matchAll(/\{\{\s*(-?\s*[\w.-]+)\s*\}\}/g), ([, key]) => key.trim()))].sort();
  }

  it('keeps both key sets and all interpolation sets in sync', () => {
    const en = new Map(leaves(enUS));
    const zh = new Map(leaves(zhCN));
    expect([...en.keys()].sort()).toEqual([...zh.keys()].sort());
    const mismatches = [...en]
      .filter(([key, value]) => JSON.stringify(placeholders(value)) !== JSON.stringify(placeholders(zh.get(key)!)))
      .map(([key]) => key);
    expect(mismatches).toEqual([]);
    expect(placeholders(en.get('collection.preview.batch_install_partial')!)).toEqual(['failed', 'skipped', 'success']);
    expect(placeholders(en.get('client_update.manual_install_deb')!)).toEqual(['path']);
    expect(placeholders(en.get('client_update.relaunch_failed')!)).toEqual(['error']);
    expect(placeholders(en.get('settings.quota_remaining')!)).toEqual(['limit', 'remaining']);
    expect(placeholders(en.get('settings.quota_reset_in')!)).toEqual(['minutes']);
  });

  it('does not restore retired leaves or private shell dictionaries', () => {
    const here = dirname(fileURLToPath(import.meta.url));
    const root = resolve(here, '../../..');
    expect(existsSync(resolve(here, 'locales'))).toBe(false);
    expect(existsSync(resolve(root, 'apps/gpui/locales'))).toBe(false);
    const dead = readFileSync(resolve(root, 'tests/fixtures/retired-locale-keys.txt'), 'utf8')
      .trim().split(/\r?\n/);
    for (const bundle of [enUS, zhCN]) {
      const keys = new Set(leaves(bundle).map(([key]) => key));
      expect(dead.filter(key => keys.has(key))).toEqual([]);
    }
  });

  it.each(['zh-CN', 'en-US'] as const)('resolves live dynamic and recently shipped keys in %s', async (language) => {
    await i18n.changeLanguage(language);
    const relations: readonly SeedRelation[] = ['favorite', 'installed', 'watched', 'starred', 'forked', 'owned'];
    for (const relation of relations) {
      const key = `featured.reason.seed_${relation}`;
      expect(i18n.getResource(language, 'translation', key), key).toBeTypeOf('string');
      expect(seedPhrase(i18n.t.bind(i18n), relation, 'FixtureApp'), key).toContain('FixtureApp');
    }
    for (const board of ['daily', 'weekly', 'monthly', 'new', 'rising', 'healthy'] as const) {
      for (const key of [`trends.board_${board}`, `trends.board_${board}_desc`]) {
        expect(i18n.getResource(language, 'translation', key), key).toBeTypeOf('string');
      }
    }
    for (const key of [
      'settings.quota_title', 'settings.quota_remaining', 'settings.quota_reset_in',
      'settings.quota_reset_soon', 'backup.export_cancelled', 'pending.validation_unavailable',
      'installed.hidden_empty_title', 'client_update.cancel_btn', 'client_update.cancelled',
      'client_update.retry_btn', 'client_update.manual_install_deb', 'client_update.relaunch_failed',
      'client_update.tauri_only',
    ]) {
      expect(i18n.getResource(language, 'translation', key), key).toBeTypeOf('string');
    }
  });
});
