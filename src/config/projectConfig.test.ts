import { afterEach, describe, expect, it } from 'vitest';
import {
  PROJECT_CONFIG,
  applyRuntimeConfigOverride,
  getAppRepo,
  getDefaultMirrorUrl,
  getLaunchpadDiscussionsRepo,
  getLaunchpadSubmitIssueUrl,
  getOnlineSearchPageSize,
  getWebBaseUrl,
  parseLicenseGate,
  parseProjectConfig,
  resetRuntimeConfigOverrideForTest,
} from './projectConfig';

afterEach(() => {
  resetRuntimeConfigOverrideForTest();
});

describe('projectConfig (SSOT from src-tauri/config.toml)', () => {
  it('parses valid structural config from embedded config.toml without hardcoding literals', () => {
    expect(Array.isArray(PROJECT_CONFIG.compileLocks)).toBe(true);
    expect(PROJECT_CONFIG.network.defaultMirrorUrl).toMatch(/^https:\/\//);
    expect(PROJECT_CONFIG.limits.onlineSearchPageSize).toBeGreaterThanOrEqual(1);
    expect(PROJECT_CONFIG.cache.detailTtlMinutes).toBeGreaterThanOrEqual(0);
    expect(PROJECT_CONFIG.catalog.defaultSourceUrl).toMatch(/^https:\/\//);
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

  it('falls back to defaults when sections are missing', () => {
    const parsed = parseProjectConfig('[cache]\ndetail_ttl_minutes = 10\n');
    expect(parsed.cache.detailTtlMinutes).toBe(10);
    expect(Array.isArray(parsed.compileLocks)).toBe(true);
    expect(parsed.compileLocks.length).toBeGreaterThan(0);
    expect(parsed.network.defaultMirrorUrl).toMatch(/^https:\/\//);
    expect(parsed.site.appRepo).toMatch(/^[^/\s]+\/[^/\s]+$/);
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
    expect(parsed.network.defaultMirrorUrl).toBe('https://mirror.example.com');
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
      expect(getDefaultMirrorUrl()).toBe(PROJECT_CONFIG.network.defaultMirrorUrl);
      expect(getOnlineSearchPageSize()).toBe(PROJECT_CONFIG.limits.onlineSearchPageSize);
      expect(getWebBaseUrl()).toBe(PROJECT_CONFIG.site.webBaseUrl);
      expect(getAppRepo()).toBe(PROJECT_CONFIG.site.appRepo);
      expect(getLaunchpadDiscussionsRepo()).toBe(PROJECT_CONFIG.launchpad.discussionsRepo);
      expect(getLaunchpadSubmitIssueUrl()).toBe(PROJECT_CONFIG.launchpad.submitIssueUrl);
    };

    expectEmbeddedDefaults();

    applyRuntimeConfigOverride({
      default_mirror_url: 'http://insecure.example.com',
      online_search_page_size: 0,
      web_base_url: 'http://bad.example.com',
      app_repo: 'invalid repo',
      launchpad_discussions_repo: 'onlyone',
      launchpad_submit_issue_url: 'not-url',
    });
    expectEmbeddedDefaults();

    applyRuntimeConfigOverride({
      default_mirror_url: 'https://mirror.example.com/',
      online_search_page_size: 30,
      web_base_url: 'https://web.example.com/',
      app_repo: 'org/yezi',
      launchpad_discussions_repo: 'org/lp',
      launchpad_submit_issue_url: 'https://github.com/org/lp/issues/new',
    });
    expect(getDefaultMirrorUrl()).toBe('https://mirror.example.com');
    expect(getOnlineSearchPageSize()).toBe(30);
    expect(getWebBaseUrl()).toBe('https://web.example.com');
    expect(getAppRepo()).toBe('org/yezi');
    expect(getLaunchpadDiscussionsRepo()).toBe('org/lp');
    expect(getLaunchpadSubmitIssueUrl()).toBe('https://github.com/org/lp/issues/new');
  });
});
