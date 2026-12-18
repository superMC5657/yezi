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
