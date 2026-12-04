import { afterEach, describe, expect, it } from 'vitest';
import {
  PROJECT_CONFIG,
  applyRuntimeConfigOverride,
  getAppRepo,
  getDefaultMirrorUrl,
  getDoforceUrl,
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
  it('parses all expected fields from embedded config.toml', () => {
    expect(PROJECT_CONFIG.compileLocks).toEqual([
      'license_gate',
      'launchpad',
      'trends',
      'site',
      'catalog.submit_issue_url',
    ]);
    expect(PROJECT_CONFIG.network.defaultMirrorUrl).toBe('https://gh-proxy.com');
    expect(PROJECT_CONFIG.limits.onlineSearchPageSize).toBe(20);
    expect(PROJECT_CONFIG.cache.detailTtlMinutes).toBe(60);
    expect(PROJECT_CONFIG.catalog.defaultSourceUrl).toBe(
      'https://raw.githubusercontent.com/superMC5657/yezi-catalog/main/catalog.json',
    );
    expect(PROJECT_CONFIG.catalog.submitIssueUrl).toBe(
      'https://github.com/superMC5657/yezi-catalog/issues/new',
    );
    expect(PROJECT_CONFIG.launchpad.discussionsRepo).toBe('superMC5657/yezi-launchpad');
    expect(PROJECT_CONFIG.launchpad.submitIssueUrl).toBe(
      'https://github.com/superMC5657/yezi-launchpad/issues/new?template=submit-launchpad.yml',
    );
    expect(PROJECT_CONFIG.launchpad.submitWebUrl).toBe('https://yezi-web.pages.dev/launchpad/submit');
    expect(PROJECT_CONFIG.trends.doforceUrl).toBe('https://trend.doforce.dpdns.org/repo');
    expect(PROJECT_CONFIG.trends.doforceHost).toBe('trend.doforce.dpdns.org');
    expect(PROJECT_CONFIG.site.webBaseUrl).toBe('https://yezi-web.pages.dev');
    expect(PROJECT_CONFIG.site.appRepo).toBe('superMC5657/yezi');
    expect(PROJECT_CONFIG.licenseGate.enabled).toBe(true);
    expect(PROJECT_CONFIG.licenseGate.allowed.length).toBe(37);
  });

  it('falls back to defaults when sections are missing', () => {
    const parsed = parseProjectConfig('[cache]\ndetail_ttl_minutes = 10\n');
    expect(parsed.cache.detailTtlMinutes).toBe(10);
    expect(parsed.compileLocks).toEqual([
      'license_gate',
      'launchpad',
      'trends',
      'site',
      'catalog.submit_issue_url',
    ]);
    expect(parsed.network.defaultMirrorUrl).toBe('https://gh-proxy.com');
    expect(parsed.trends.doforceUrl).toBe('https://trend.doforce.dpdns.org/repo');
    expect(parsed.site.appRepo).toBe('superMC5657/yezi');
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
[trends]
doforce_url = "https://custom-trend.example.com/feed"
[site]
web_base_url = "https://custom.example.com/"
app_repo = "org/yezi"
`);
    expect(parsed.compileLocks).toEqual(['license_gate', 'network.api_timeout_seconds']);
    expect(parsed.network.defaultMirrorUrl).toBe('https://mirror.example.com');
    expect(parsed.trends.doforceHost).toBe('custom-trend.example.com');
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
    expect(getDefaultMirrorUrl()).toBe('https://gh-proxy.com');
    expect(getOnlineSearchPageSize()).toBe(20);
    expect(getDoforceUrl()).toBe('https://trend.doforce.dpdns.org/repo');
    expect(getWebBaseUrl()).toBe('https://yezi-web.pages.dev');
    expect(getAppRepo()).toBe('superMC5657/yezi');
    expect(getLaunchpadDiscussionsRepo()).toBe('superMC5657/yezi-launchpad');

    applyRuntimeConfigOverride({
      default_mirror_url: 'http://insecure.example.com',
      online_search_page_size: 0,
      web_base_url: 'http://bad.example.com',
      app_repo: 'invalid repo',
      doforce_url: 'ftp://bad.example.com',
      launchpad_discussions_repo: 'onlyone',
      launchpad_submit_issue_url: 'not-url',
    });
    expect(getDefaultMirrorUrl()).toBe('https://gh-proxy.com');
    expect(getOnlineSearchPageSize()).toBe(20);
    expect(getWebBaseUrl()).toBe('https://yezi-web.pages.dev');
    expect(getAppRepo()).toBe('superMC5657/yezi');
    expect(getDoforceUrl()).toBe('https://trend.doforce.dpdns.org/repo');
    expect(getLaunchpadDiscussionsRepo()).toBe('superMC5657/yezi-launchpad');

    applyRuntimeConfigOverride({
      default_mirror_url: 'https://mirror.example.com/',
      online_search_page_size: 30,
      web_base_url: 'https://web.example.com/',
      app_repo: 'org/yezi',
      doforce_url: 'https://trends.example.com/repo',
      launchpad_discussions_repo: 'org/lp',
      launchpad_submit_issue_url: 'https://github.com/org/lp/issues/new',
    });
    expect(getDefaultMirrorUrl()).toBe('https://mirror.example.com');
    expect(getOnlineSearchPageSize()).toBe(30);
    expect(getWebBaseUrl()).toBe('https://web.example.com');
    expect(getAppRepo()).toBe('org/yezi');
    expect(getDoforceUrl()).toBe('https://trends.example.com/repo');
    expect(getLaunchpadDiscussionsRepo()).toBe('org/lp');
    expect(getLaunchpadSubmitIssueUrl()).toBe('https://github.com/org/lp/issues/new');
  });
});
