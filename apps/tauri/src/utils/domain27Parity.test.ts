import { describe, expect, it } from 'vitest';
import { normalizeId } from '../services/normalizeId';
import fixture from '../../../../crates/yezi-model/tests/fixtures/domain27_shared.json';
import type { AppSummary, InstalledApp, LaunchpadEntry, UpdateItem, UpdateRule } from '../types';
import { buildAppRepoUrl, formatBytes, resolveExternalHomepageUrl } from './appHelper';
import { parseLaunchpadTimestamp, sortLaunchpadItems } from '../views/LaunchpadView/sortLaunchpad';
import {
  buildRulesMap, buildUpdatesMap, computeInstalledStats, filterAndSortInstalledApps, formatInstallMethodLabel,
  inferInstalledFallbackPlatforms, selectUpdatableInstalled,
} from '../views/manage/manageModel';
import type { PlatformId } from '../lib/platformFilter';
import { buildShareBadgeArtifacts, type ShareBadgeKind, type ShareBadgeLinkTarget, type ShareBadgeStyle } from './shareBadge';
import { buildCollectionMarkdown } from './collectionShare';

describe('domain27 Rust/TS shared goldens', () => {
  it('uses the canonical own-repo and URL normalization contract', () => {
    for (const row of fixture.urls) {
      const target = buildAppRepoUrl({ forge_host: row.host, owner: row.owner, repo: row.repo });
      expect(resolveExternalHomepageUrl(row.input, target) !== null, row.case).toBe(row.canonicalVisible);
    }
  });

  it('uses the same UTC/offset parser, time ties and all three ranking modes', () => {
    for (const [input, expected] of fixture.timestamps) {
      expect(parseLaunchpadTimestamp(input as string), String(input)).toBe(expected);
    }
    const rows = fixture.launchpad.entries as unknown as LaunchpadEntry[];
    for (const mode of ['latest', 'discussions', 'recommended'] as const) {
      expect(sortLaunchpadItems(rows, mode, fixture.launchpad.nowMs).map(x => x.summary.id))
        .toEqual(fixture.launchpad.orders[mode]);
    }
  });

  it('shows the same inventory categories, numeric rounding and package labels', () => {
    const m = fixture.installed;
    const apps = m.rows as unknown as InstalledApp[];
    const rules = buildRulesMap(m.rules as UpdateRule[]);
    const updates = buildUpdatesMap(m.updates as UpdateItem[]);
    expect(selectUpdatableInstalled(apps, rules, updates).map(x => x.app_id)).toEqual(m.updatable);
    expect(computeInstalledStats(apps, rules, updates)).toEqual(m.stats);
    expect(filterAndSortInstalledApps(apps, new Map(), rules, 'updatable', '', 'recent', updates)
      .map(item => normalizeId(item.app_id)).sort()).toEqual([...fixture.installed.updatable].sort());
    for (const [value, view] of fixture.formats) expect(formatBytes(Number(value))).toBe(view);
    for (const [method, host, fallback] of fixture.fallbacks) {
      expect(inferInstalledFallbackPlatforms(method, host as PlatformId)).toEqual([fallback]);
    }
    for (const [method, label] of fixture.labels) expect(formatInstallMethodLabel(method)).toBe(label);
  });

  it('generates the same deep links, escaped badges and Markdown', () => {
    for (const { input, expect: golden } of fixture.badges) {
      const result = buildShareBadgeArtifacts({
        ...input, kind: input.kind as ShareBadgeKind, style: input.style as ShareBadgeStyle,
        linkTarget: input.linkTarget as ShareBadgeLinkTarget,
      });
      expect(result.deepLinkUrl).toBe(golden.deep);
      expect(result.shieldsBadgeUrl).toBe(golden.badge);
      expect(result.htmlSnippet).toContain(golden.htmlAlt);
      expect(result.markdownSnippet.endsWith(golden.mdLinked)).toBe(true);
    }
    const input = fixture.collection.input;
    expect(buildCollectionMarkdown({ ...input, apps: input.apps as AppSummary[] })).toBe(fixture.collection.expected);
  });
});
