import { createHash } from 'node:crypto';
import index from '../../../../assets/plugins/index.json?raw';
import { afterEach, describe, expect, it } from 'vitest';
import {
  PROJECT_CONFIG,
  applyRuntimeConfigOverride,
  getAppRepo,
  getLaunchpadDiscussionsRepo,
  getLaunchpadSubmitIssueUrl,
  getOnlineSearchPageSize,
  getRecentViewDisplayLimit,
  getWebBaseUrl,
  parseLicenseGate,
  parseProjectConfig,
  resetRuntimeConfigOverrideForTest,
} from './projectConfig';

afterEach(() => {
  resetRuntimeConfigOverrideForTest();
});

describe('projectConfig (SSOT from config/yezi.toml)', () => {
  it('keeps the bundled index digest separate from numeric plugin limits', () => {
    expect(PROJECT_CONFIG.plugins.bundledIndexSha256).toBe(createHash('sha256').update(index).digest('hex'));
    expect(PROJECT_CONFIG.plugins.limits).not.toHaveProperty('bundled_index_sha256');
  });

  it('reads the separate market section with empty production trust and locked limits', () => {
    expect(PROJECT_CONFIG.plugins.market).toEqual({
      indexUrl: '', rootKey: '', officialKey: '',
      indexBytes: 4194304, timeoutSeconds: 15, lifetimeSeconds: 604800, downloads: 2,
    });
    const fixture = parseProjectConfig('[plugins.market]\nindex_url="https://market.invalid/index.json"\nroot_key="root"\nofficial_key="official"\ndownloads=3');
    expect(fixture.plugins.market).toMatchObject({ indexUrl: 'https://market.invalid/index.json', rootKey: 'root', officialKey: 'official', downloads: 3 });
    expect(fixture.plugins.targets).toEqual({});
  });

  it('reads the locked plugin limits and pinned target from TOML', () => {
    const { limits, targets } = PROJECT_CONFIG.plugins;
    expect(limits.frame_bytes).toBeGreaterThan(limits.input_bytes);
    for (const key of ['table_columns', 'table_title_bytes', 'table_cell_bytes']) expect(limits[key]).toBeGreaterThan(0);
    expect(limits.storage_bytes).toBeGreaterThan(limits.value_bytes);
    expect(targets).not.toHaveProperty('market');
    const windows = targets['windows-x86_64'];
    expect(windows.url).toContain(windows.version);
    expect(windows.binary).toMatch(/^[a-f0-9]{64}$/);
    expect(windows.sha256).toMatch(/^[a-f0-9]{64}$/);
    expect(windows.size).toBeGreaterThan(windows.bytes);
    expect(parseProjectConfig('[plugins]\nqueue=9').plugins).toMatchObject({ bundledIndexSha256: '', limits: { queue: 9 }, targets: {}, market: { indexUrl: '', downloads: 0 } });
  });

  it('parses valid structural config from embedded config/yezi.toml without hardcoding literals', () => {
    expect(Array.isArray(PROJECT_CONFIG.compileLocks)).toBe(true);
    expect(PROJECT_CONFIG.compileLocks).toContain('plugins');
    expect(PROJECT_CONFIG.limits.onlineSearchPageSize).toBeGreaterThanOrEqual(1);
    expect(PROJECT_CONFIG.limits.recentViewDisplayLimit).toBeGreaterThanOrEqual(1);
    expect(PROJECT_CONFIG.limits.recentViewDisplayLimit).toBeLessThanOrEqual(30);
    const { sidebarWidth, sidebarMinWidth, sidebarMaxWidth } = PROJECT_CONFIG.layout;
    expect(sidebarMinWidth).toBeGreaterThan(0);
    expect(sidebarWidth).toBeGreaterThanOrEqual(sidebarMinWidth);
    expect(sidebarWidth).toBeLessThanOrEqual(sidebarMaxWidth);
    expect(PROJECT_CONFIG.cache.detailTtlMinutes).toBeGreaterThanOrEqual(0);
    expect(PROJECT_CONFIG.catalog.submitIssueUrl).toMatch(/^https:\/\//);
    expect(PROJECT_CONFIG.launchpad.discussionsRepo).toMatch(/^[^/\s]+\/[^/\s]+$/);
    expect(PROJECT_CONFIG.launchpad.submitIssueUrl).toMatch(/^https:\/\//);
    expect(PROJECT_CONFIG.launchpad.submitWebUrl).toMatch(/^https:\/\//);
    expect(PROJECT_CONFIG.site.webBaseUrl).toMatch(/^https:\/\//);
    expect(PROJECT_CONFIG.site.appRepo).toMatch(/^[^/\s]+\/[^/\s]+$/);
    expect(typeof PROJECT_CONFIG.licenseGate.enabled).toBe('boolean');
    expect(Array.isArray(PROJECT_CONFIG.licenseGate.allowed)).toBe(true);
    if (PROJECT_CONFIG.licenseGate.enabled) {
      expect(PROJECT_CONFIG.licenseGate.allowed.length).toBeGreaterThan(0);
    }
  });

  it('does not invent a catalog source when the TOML omits it or leaves it blank', () => {
    expect(parseProjectConfig('').catalog.defaultSourceUrl).toBe('');
    expect(parseProjectConfig('[catalog]\ndefault_source_url = "  "').catalog.defaultSourceUrl).toBe('');
    expect(parseProjectConfig('[catalog]\ndefault_source_url = "https://example.org/a.json"').catalog.defaultSourceUrl)
      .toBe('https://example.org/a.json');
  });

  it('falls back to defaults when sections are missing', () => {
    const parsed = parseProjectConfig('[cache]\ndetail_ttl_minutes = 10\n');
    expect(parsed.cache.detailTtlMinutes).toBe(10);
    expect(Array.isArray(parsed.compileLocks)).toBe(true);
    expect(parsed.compileLocks.length).toBeGreaterThan(0);
    expect(parsed.site.appRepo).toMatch(/^[^/\s]+\/[^/\s]+$/);
  });

  it('accepts recent_view_display_limit only within 1–30', () => {
    const limitOf = (value: number) =>
      parseProjectConfig(`[limits]\nrecent_view_display_limit = ${value}\n`).limits.recentViewDisplayLimit;
    const fallback = parseProjectConfig('').limits.recentViewDisplayLimit;
    expect([1, 12, 30].map(limitOf)).toEqual([1, 12, 30]);
    expect([0, 31].map(limitOf)).toEqual([fallback, fallback]);
  });

  it('parses explicit empty compile_locks without falling back', () => {
    const parsed = parseProjectConfig('[compile_locks]\nlocked = []\n');
    expect(parsed.compileLocks).toEqual([]);
  });

  it('parses custom values including comments and trailing slashes', () => {
    const parsed = parseProjectConfig(`
[compile_locks]
locked = [
  "license_gate", # keep gate
  "network.api_timeout_seconds",
]
[network]
default_mirror_url = "https://mirror.example.com/" # comment
[site]
web_base_url = "https://custom.example.com/"
app_repo = "org/yezi"
`);
    expect(parsed.compileLocks).toEqual(['license_gate', 'network.api_timeout_seconds']);
    expect(parsed).not.toHaveProperty('network');
    expect(parsed.site.webBaseUrl).toBe('https://custom.example.com');
    expect(parsed.site.appRepo).toBe('org/yezi');
  });

  it('parses license_gate section independently including comments', () => {
    expect(
      parseLicenseGate(
        '[license_gate]\nenabled = false # disabled\nallowed = [\n  "MIT", # ok\n  "ISC",\n]\n[other]\nallowed = ["X"]',
      ),
    ).toEqual({ enabled: false, allowed: ['MIT', 'ISC'] });
  });

  it('applies valid runtime overrides across all getters and ignores invalid values', () => {
    const expectEmbeddedDefaults = () => {
      expect(getOnlineSearchPageSize()).toBe(PROJECT_CONFIG.limits.onlineSearchPageSize);
      expect(getRecentViewDisplayLimit()).toBe(PROJECT_CONFIG.limits.recentViewDisplayLimit);
      expect(getWebBaseUrl()).toBe(PROJECT_CONFIG.site.webBaseUrl);
      expect(getAppRepo()).toBe(PROJECT_CONFIG.site.appRepo);
      expect(getLaunchpadDiscussionsRepo()).toBe(PROJECT_CONFIG.launchpad.discussionsRepo);
      expect(getLaunchpadSubmitIssueUrl()).toBe(PROJECT_CONFIG.launchpad.submitIssueUrl);
    };

    expectEmbeddedDefaults();

    applyRuntimeConfigOverride({
      online_search_page_size: 0,
      recent_view_display_limit: 31,
      web_base_url: 'http://bad.example.com',
      app_repo: 'invalid repo',
      launchpad_discussions_repo: 'onlyone',
      launchpad_submit_issue_url: 'not-url',
    });
    expectEmbeddedDefaults();

    applyRuntimeConfigOverride({
      online_search_page_size: 30,
      recent_view_display_limit: 12,
      web_base_url: 'https://web.example.com/',
      app_repo: 'org/yezi',
      launchpad_discussions_repo: 'org/lp',
      launchpad_submit_issue_url: 'https://github.com/org/lp/issues/new',
    });
    expect(getOnlineSearchPageSize()).toBe(30);
    expect(getRecentViewDisplayLimit()).toBe(12);
    expect(getWebBaseUrl()).toBe('https://web.example.com');
    expect(getAppRepo()).toBe('org/yezi');
    expect(getLaunchpadDiscussionsRepo()).toBe('org/lp');
    expect(getLaunchpadSubmitIssueUrl()).toBe('https://github.com/org/lp/issues/new');
  });
});
