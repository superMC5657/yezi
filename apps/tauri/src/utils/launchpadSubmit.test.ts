import { parseLaunchpadCoord } from '../services/normalizeId';
import fixture from '../../../../tests/fixtures/launchpad-submission.json';
import projects from '../../../../tests/fixtures/launchpad-projects.json';
import { handleBuildLaunchpadIssueUrl, handlePreflightLaunchpadSubmission } from '../demo/handlers/launchpad';
import { describe, expect, it } from 'vitest';
import {
  buildPreviewLaunchpadEntry,
  LAUNCHPAD_CATEGORIES,
  validateCustomIconUrl,
  validateMakerNote,
  validateMakerNoteEn,
} from './launchpadSubmit';
import type { LaunchpadPreflightResult } from '../types';

const PASS_PREFLIGHT: LaunchpadPreflightResult = {
  ok: true,
  expires_at: fixture.target.expiresAt,
  canonical_id: 'acme/hyper-term',
  forge: 'github',
  forge_host: 'github.com',
  owner: 'acme',
  repo: 'hyper-term',
  repo_name: 'HyperTerm',
  description: 'GPU terminal',
  homepage: 'https://hyper.example.dev',
  license: 'MIT',
  latest_version: 'v1.2.0',
  platforms: ['windows', 'linux'],
  installable_asset_count: 2,
  has_checksum_manifest: true,
  resolved_icon_url: 'https://cdn.simpleicons.org/hyper',
  stars: 420,
  forks: 30,
  maker_avatar_url: 'https://github.com/acme.png',
  already_in_launchpad: false,
  already_in_catalog: false,
  checks: [],
};

describe('launchpadSubmit helpers', () => {
  it.each(projects)('Demo 预检与预填保留同一项目 $url', ({ url, id, host, owner, repo }) => {
    const result = handlePreflightLaunchpadSubmission({ repoUrl: url });
    if (!id) {
      expect(result).toMatchObject({ ok: false, canonical_id: '' });
      return;
    }
    expect(result).toMatchObject({ ok: true, canonical_id: id, forge_host: host });
    const issue = handleBuildLaunchpadIssueUrl({
      baseIssueUrl: fixture.baseIssueUrl,
      form: { ...fixture.form, repoUrl: url },
      target: {
        canonicalId: result.canonical_id, forge: result.forge, expiresAt: result.expires_at,
        ok: result.ok, forgeHost: result.forge_host, owner: result.owner, repo: result.repo,
        resolvedIconUrl: result.resolved_icon_url,
      },
    });
    const final = new URL(issue).searchParams.get('repo_url')!;
    expect(parseLaunchpadCoord(final)?.id).toBe(id);
    expect(final.toLowerCase()).toBe(`https://${host === 'office' ? 'office.' : host}/${owner}/${repo}`);
  });

  it('rejects expired, incomplete and cross-forge preflight targets', () => {
    const form = { ...fixture.form, repoUrl: 'acme/demo' };
    const target = { ...fixture.target, forge: 'github', forgeHost: 'github.com', canonicalId: form.repoUrl };
    for (const patch of [{ expiresAt: 1 }, { ok: false }, { forgeHost: '' }, { owner: '' }, { repo: '' },
      { forge: 'gitea' }, { canonicalId: 'acme/other' }, { forge: 'gitea', canonicalId: 'gitea:github.com/acme/demo' }]) {
      expect(() => handleBuildLaunchpadIssueUrl({
        baseIssueUrl: fixture.baseIssueUrl, form, target: { ...target, ...patch },
      })).toThrow('preflight_required');
    }
  });

  it('Demo 对已经上架的项目提示更新资料', () => {
    const result = handlePreflightLaunchpadSubmission({ repoUrl: '@Acme/Hyper-Term' });
    expect(result.already_in_launchpad).toBe(true);
    expect(result.checks).toContainEqual({
      key: 'duplicate', status: 'warn', detail: '已在广场上架，再次提交会更新现有资料',
    });
  });

  it('Demo 拒绝与预检不符的仓库并接受等价坐标', () => {
    const build = (repoUrl: string) => handleBuildLaunchpadIssueUrl({
      baseIssueUrl: fixture.baseIssueUrl, form: { ...fixture.form, repoUrl }, target: fixture.target,
    });
    for (const input of ['acme/demo', 'cb:acme/other', '', 'not a repo']) {
      expect(() => build(input)).toThrow('preflight_required');
    }
    expect(build('https://codeberg.org/Acme/DEMO.git')).toBe(build('cb:acme/demo'));
  });

  it('validates maker_note single-line and 140 Unicode char limit', () => {
    expect(validateMakerNote('')).toMatchObject({ ok: false, error: 'empty' });
    expect(validateMakerNote('   ')).toMatchObject({ ok: false, error: 'empty' });
    expect(validateMakerNote('line 1\nline 2')).toMatchObject({
      ok: false,
      hasNewline: true,
      error: 'newline',
    });
    expect(validateMakerNote('a'.repeat(140))).toMatchObject({ ok: true, length: 140, error: null });
    expect(validateMakerNote('中'.repeat(141))).toMatchObject({
      ok: false,
      length: 141,
      error: 'too_long',
    });

    expect(validateMakerNoteEn('')).toMatchObject({ ok: true, error: null });
    expect(validateMakerNoteEn('two\nlines')).toMatchObject({ ok: false, error: 'newline' });
    expect(validateMakerNoteEn('x'.repeat(141))).toMatchObject({ ok: false, error: 'too_long' });
  });

  it('rejects non-https custom icon URLs', () => {
    expect(validateCustomIconUrl('')).toMatchObject({ ok: true, clean: '' });
    expect(validateCustomIconUrl('https://example.com/icon.png')).toMatchObject({ ok: true });
    expect(validateCustomIconUrl('http://example.com/icon.png')).toMatchObject({
      ok: false,
      error: 'invalid_https',
    });
    expect(validateCustomIconUrl('data:image/png;base64,AAAA')).toMatchObject({
      ok: false,
      error: 'invalid_https',
    });
  });

  it('aligns categories and tiers and encodes submit-launchpad.yml Issue Form URL', () => {
    expect(LAUNCHPAD_CATEGORIES).toEqual([
      'dev',
      'system',
      'network',
      'media',
      'security',
      'graphics',
      'office',
      'reading',
      'ops',
      'games',
    ]);

    const urlStr = handleBuildLaunchpadIssueUrl({
      baseIssueUrl: 'https://github.com/superMC5657/yezi-launchpad/issues/new?template=submit-launchpad.yml&source=yezi',
      form: {
        repoUrl: 'https://github.com/acme/hyper-term',
        appName: 'HyperTerm',
        category: 'dev',
        makerNote: '轻量 GPU 终端工具，支持跨平台配置。',
        makerNoteEn: 'Lightweight GPU terminal.',
        launchTier: 'spotlight-7d',
        customIconUrl: 'https://example.com/logo.png',
      },
      target: {
        canonicalId: 'acme/hyper-term', forge: 'github', expiresAt: fixture.target.expiresAt,
        ok: true, forgeHost: 'github.com', owner: 'acme', repo: 'hyper-term',
        resolvedIconUrl: 'https://example.com/logo.png',
      },
    });
    const parsed = new URL(urlStr);
    expect(parsed.origin + parsed.pathname).toBe(
      'https://github.com/superMC5657/yezi-launchpad/issues/new',
    );
    expect(parsed.searchParams.get('template')).toBe('submit-launchpad.yml');
    expect(parsed.searchParams.get('source')).toBe('yezi');
    expect(parsed.searchParams.get('title')).toBe('[Launchpad] HyperTerm');
    expect(parsed.searchParams.get('repo_url')).toBe('https://github.com/acme/hyper-term');
    expect(parsed.searchParams.get('app_name')).toBe('HyperTerm');
    expect(parsed.searchParams.get('category')).toMatch(/^dev\b/);
    expect(parsed.searchParams.get('maker_note')).toBe('轻量 GPU 终端工具，支持跨平台配置。');
    expect(parsed.searchParams.get('maker_note_en')).toBe('Lightweight GPU terminal.');
    expect(parsed.searchParams.get('launch_tier')).toMatch(/^spotlight-7d\b/);
    expect(parsed.searchParams.get('custom_icon_url')).toBe('https://example.com/logo.png');
    expect(parsed.searchParams.has('homepage')).toBe(false);
  });

  it('matches the shared native Issue fixture and rejects invalid raw values', () => {
    const { form, target, baseIssueUrl, query } = fixture;
    const args = { baseIssueUrl, form, target };
    const url = new URL(handleBuildLaunchpadIssueUrl(args));
    expect(url.hash).toBe('#submit');
    expect(Object.fromEntries(
      [...url.searchParams.keys()].map((key) => [key, url.searchParams.getAll(key)]),
    )).toEqual(query);
    expect(() => handleBuildLaunchpadIssueUrl({
      ...args, form: { ...form, makerNote: '🍃'.repeat(140) },
    })).not.toThrow();
    for (const invalid of [
      { makerNote: '🍃'.repeat(141) }, { makerNote: 'a\r\nb' }, { makerNoteEn: 'a\r\nb' },
      { discordInviteUrl: 'https://discord.gg/code?bad' },
      { qqGroupUrl: 'https://discord.gg/code' },
      { customIconUrl: 'http://invalid.test/icon.png' },
    ]) {
      expect(() => handleBuildLaunchpadIssueUrl({ ...args, form: { ...form, ...invalid } })).toThrow();
    }
  });

  it('builds LaunchpadEntry preview reflecting tier pin state and preflight resolved icon', () => {
    const entry = buildPreviewLaunchpadEntry(
      {
        repoUrl: 'https://github.com/acme/hyper-term',
        appName: 'HyperTerm Pro',
        category: 'dev',
        makerNote: '一句话自荐',
        launchTier: 'spotlight-14d',
        customIconUrl: '',
      },
      PASS_PREFLIGHT,
    );
    expect(entry.summary.id).toBe('acme/hyper-term');
    expect(entry.summary.name).toBe('HyperTerm Pro');
    expect(entry.summary.icon).toBe('https://cdn.simpleicons.org/hyper');
    expect(entry.summary.platforms).toEqual(['windows', 'linux']);
    expect(entry.is_pinned).toBe(true);
    expect(entry.pin_tier).toBe('sponsor');

    // When preflight has completed (including D8 fallback), preview uses preflight.resolved_icon_url
    const fallbackEntry = buildPreviewLaunchpadEntry(
      {
        repoUrl: 'https://github.com/acme/hyper-term',
        appName: 'HyperTerm',
        category: 'dev',
        makerNote: '一句话自荐',
        launchTier: 'free',
        customIconUrl: 'https://example.com/broken.png',
      },
      PASS_PREFLIGHT,
    );
    expect(fallbackEntry.is_pinned).toBe(false);
    expect(fallbackEntry.pin_tier).toBeNull();
    expect(fallbackEntry.summary.icon).toBe('https://cdn.simpleicons.org/hyper');

    // Before preflight completes, a valid https:// customIconUrl is previewed directly
    const unverifiedEntry = buildPreviewLaunchpadEntry(
      {
        repoUrl: 'https://github.com/acme/hyper-term',
        appName: 'HyperTerm',
        category: 'dev',
        makerNote: '一句话自荐',
        launchTier: 'free',
        customIconUrl: 'https://example.com/custom.png',
      },
      null,
    );
    expect(unverifiedEntry.summary.icon).toBe('https://example.com/custom.png');
  });
});
