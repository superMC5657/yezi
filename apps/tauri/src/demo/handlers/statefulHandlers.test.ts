/** 测试演示站收录页、更新规则与关注提醒有状态 handler 的门禁与持久化。 */
import splitRelease from '../../../../../tests/fixtures/split_release.json';
import { handleGetAppDetails } from './catalog';
import { handlePreflightLaunchpadSubmission } from './launchpad';
import { summaries } from '../fixtures';
import { beforeEach, describe, expect, it } from 'vitest';
import { PROJECT_CONFIG } from '../../config/projectConfig';
import { demoStore, hydrateDemoStore, resetDemoStore } from '../demoState';
import {
  handleCollectLocalApp,
  handleDraftFromRepo,
  handleGetCustomAppPrPayload,
  handleGetCustomAppPrUrl,
  handleGetLicenseAllowlist,
  handleListCustomApps,
  handleSaveCustomApp,
  handleDeleteCustomApp,
  handleMoveInToDraft,
  handleMarkCustomSubmitted,
  handleRevertCollectedApp,
  handleWithdrawSubmitted,
  parseLicenseGate,
} from './customApps';
import {
  handleGetAppIconCycle,
  handleImportMatchedApps,
  handleScanAndMatchLocalApps,
} from './catalog';
import {
  handleGetSettings,
  handleImportUserData,
  handleListCustomScanDirs,
  handleSaveCustomScanDirs,
  handleSaveSetting,
  handleSwitchMirror,
} from './settings';
import {
  handleCancelDownload,
  handleCheckForUpdates,
  handleDownloadAsset,
  handleGetCachedUpdates,
  handleGetInstalledApps,
  handleGetUpdateRules,
  handleProbeAppVersion,
  handleSetAppFrozen,
  handleSetAppHidden,
  handleSetAppSkipVersion,
  handleSetAppVersion,
} from './installer';
import {
  handleDismissWatchNotification,
  handleGetDismissedWatchNotifications,
  handleGetWatchNotifications,
  handleRestoreWatchNotification,
  handleUnwatchApp,
} from './social';

beforeEach(() => {
  resetDemoStore();
});

describe('custom apps mock', () => {
  const byStatus = (status: string) =>
    handleListCustomApps({}).find((e) => e.status === status && !e.archived)!;

  it('stores the move-in command result as an editable draft', () => {
    const app = { ...byStatus('draft').item, id: 'Acme/Tool', owner: 'Acme', repo: 'Tool', platforms: ['windows'] };
    const entry = handleMoveInToDraft({ app });
    expect(entry.id).toBe('acme/tool');
    expect(entry.status).toBe('draft');
    expect(entry.item.identifiers.windows).toEqual(['Tool.exe', 'tool.exe']);
    expect(() => handleMoveInToDraft({ app: { ...app, name: 'Duplicate' } })).toThrow('已存在');
    expect(handleListCustomApps({})).toContainEqual(entry);
  });

  it('drafts a repository address and reports the ones that cannot be drafted', () => {
    const existing = byStatus('submitted').id;
    expect(handleDraftFromRepo({ repo: 'not a repo' })).toEqual({ status: 'invalid_repo' });
    expect(handleDraftFromRepo({ repo: `https://github.com/${existing.toUpperCase()}` }))
      .toEqual({ status: 'draft_exists', id: existing });
    const cataloged = summaries[0].id;
    expect(handleDraftFromRepo({ repo: cataloged })).toEqual({ status: 'cataloged', id: cataloged });
    const created = handleDraftFromRepo({ repo: 'github.com/Acme/Fresh-Tool' });
    expect(created).toMatchObject({
      status: 'created',
      entry: { id: 'acme/fresh-tool', status: 'draft', item: { homepage: 'https://github.com/acme/fresh-tool' } },
    });
    expect(handleListCustomApps({})[0].id).toBe('acme/fresh-tool');
  });

  it('fills missing move-in metadata and desktop candidates for bare trend rows', () => {
    const app = {
      ...byStatus('draft').item, id: 'Acme/My-Tool.X', owner: 'Acme', repo: 'My-Tool.X',
      name: 'My-Tool.X', description: 'Video player', description_en: '', homepage: null,
      category: 'external', category_name: 'external', latest_version: 'latest', platforms: [],
    };
    const { item } = handleMoveInToDraft({ app });
    expect(item.homepage).toBe('https://github.com/Acme/My-Tool.X');
    expect(item.default_version).toBe('v0.1.0');
    expect(item.category).toBe('media');
    expect(item.platforms).toEqual(['windows', 'macos', 'linux']);
    expect(item.identifiers.windows).toEqual(['My-Tool.X.exe', 'my-tool.x.exe', 'mytoolx.exe']);
    expect(item.identifiers.macos).toEqual(['My-Tool.X', 'my-tool.x', 'mytoolx']);
    expect(item.identifiers.linux).toEqual(item.identifiers.macos);
    expect(() => handleMoveInToDraft({ app: { ...app, owner: 'other' } })).toThrow();
  });

  it('editor create clears source-only fields and missing edit never upserts', () => {
    const item = {
      ...byStatus('draft').item, id: 'acme/copied', owner: 'acme', repo: 'copied',
      install_dirs: ['Original'], search_subdirs: ['bin'], publishers: ['Acme'], stars: 42, forks: 7,
    };
    expect(() => handleSaveCustomApp({ item, intent: { edit: 'missing' } })).toThrow('草稿不存在');
    expect(handleListCustomApps({ includeArchived: true }).some((e) => e.id === item.id)).toBe(false);
    expect(handleSaveCustomApp({ item, intent: 'create' }).item).toMatchObject({
      install_dirs: [], search_subdirs: [], publishers: [], stars: 0, forks: 0,
    });
    expect(() => handleSaveCustomApp({ item, intent: 'create' })).toThrow('draft-id-conflict:');
    const restored = handleSaveCustomApp({ item });
    expect(restored.item).toMatchObject({ install_dirs: ['Original'], stars: 42 });
    expect(handleSaveCustomApp({ item: { ...item, install_dirs: [], stars: 3 }, intent: { edit: restored.version_token } }).item)
      .toMatchObject({ install_dirs: ['Original'], stars: 42 });
  });

  it('rejects stale edits and deletes when a draft is recreated under the same id', () => {
    const draft = byStatus('draft');
    const item = { ...draft.item, id: 'acme/recreated', owner: 'acme', repo: 'recreated' };
    const old = handleSaveCustomApp({ item, intent: 'create' });
    expect(handleDeleteCustomApp({ id: item.id, versionToken: old.version_token })).toBe(true);
    const next = handleSaveCustomApp({ item, intent: 'create' });
    expect(handleDeleteCustomApp({ id: item.id, versionToken: old.version_token })).toBe(false);
    expect(() => handleSaveCustomApp({ item, intent: { edit: old.version_token } })).toThrow();
    expect(handleDeleteCustomApp({ id: item.id, versionToken: next.version_token })).toBe(true);
  });

  it('rejects a stale editor and a new draft for an existing catalog entry', () => {
    const draft = byStatus('draft');
    handleCollectLocalApp({ id: draft.id });
    expect(() => handleSaveCustomApp({ item: draft.item, intent: { edit: draft.version_token } })).toThrow('已不在草稿中');
    const item = { ...draft.item, id: summaries[0].id };
    expect(() => handleSaveCustomApp({ item, intent: 'create' })).toThrow('draft-already-cataloged:');
  });

  it('lists newest-updated first and hides archived rows by default', () => {
    const rows = handleListCustomApps({});
    expect(rows.every((r) => !r.archived)).toBe(true);
    expect(rows.map((r) => r.updated_at)).toEqual([...rows.map((r) => r.updated_at)].sort((a, b) => b - a));
    expect(handleListCustomApps({ includeArchived: true }).length).toBe(rows.length + 1);

    const draft = byStatus('draft');
    handleCollectLocalApp({ id: draft.id });
    expect(handleListCustomApps({})[0].id).toBe(draft.id);
  });

  it('rejects the same transitions the backend rejects', () => {
    const draft = byStatus('draft');
    const submitted = byStatus('submitted');
    const archived = handleListCustomApps({ includeArchived: true }).find((e) => e.archived)!;
    expect(() => handleMarkCustomSubmitted({ id: draft.id, prUrl: 'https://x.test/1' })).toThrow('须先收录');
    expect(() => handleRevertCollectedApp({ id: draft.id })).toThrow('仅已收录行');
    expect(() => handleWithdrawSubmitted({ id: draft.id })).toThrow('仅已提交行');
    expect(() => handleCollectLocalApp({ id: submitted.id })).toThrow('已提交行');
    expect(() => handleCollectLocalApp({ id: archived.id })).toThrow('归档');
    expect(() => handleGetCustomAppPrUrl({ id: draft.id })).toThrow('须先收录');
  });

  it('collected → submitted → withdrawn round-trip', () => {
    const collected = byStatus('collected');
    expect(() => handleMarkCustomSubmitted({ id: collected.id, prUrl: 'http://x.test' })).toThrow('https');
    const sub = handleMarkCustomSubmitted({ id: collected.id, prUrl: 'https://github.com/o/r/issues/9' });
    expect(sub.status).toBe('submitted');
    expect(sub.pr_url).toBe('https://github.com/o/r/issues/9');
    const back = handleWithdrawSubmitted({ id: collected.id });
    expect(back.status).toBe('collected');
    expect(back.pr_url).toBeNull();
    hydrateDemoStore();
    expect(handleListCustomApps({}).find((e) => e.id === collected.id)?.status).toBe('collected');
  });

  it('keeps a split release in the demo editor, issue and detail', () => {
    const {id, release_repo} = splitRelease;
    const draft = handleSaveCustomApp({item: splitRelease, intent: 'create'});
    expect(draft.item.release_repo).toBe(release_repo);
    handleCollectLocalApp({id});
    const payload = handleGetCustomAppPrPayload({id});
    expect(JSON.parse(payload)).toMatchObject({id, release_repo});
    expect(decodeURIComponent(handleGetCustomAppPrUrl({id}))).toContain(payload);
    expect(handleGetAppDetails({id}).release?.repo).toBe(release_repo);
  });

  it('builds the prefilled catalog Issue url and normalized payload', () => {
    const collected = byStatus('collected');
    const url = handleGetCustomAppPrUrl({ id: collected.id });
    expect(url.startsWith(`${PROJECT_CONFIG.catalog.submitIssueUrl}?title=`)).toBe(true);
    expect(decodeURIComponent(url)).toContain(`[收录申请] ${collected.id}`);

    const payload = JSON.parse(handleGetCustomAppPrPayload({ id: collected.id })) as Record<string, unknown>;
    expect(payload.id).toBe(collected.id);
    expect(payload.is_verified).toBe(true);
    expect(payload).not.toHaveProperty('install_dirs');
    expect(payload).not.toHaveProperty('publishers');
    expect(Object.keys(payload).slice(0, 4)).toEqual(['id', 'name', 'owner', 'repo']);
  });

  it('reads the license allowlist from the backend config', () => {
    const gate = handleGetLicenseAllowlist();
    expect(gate.enabled).toBe(PROJECT_CONFIG.licenseGate.enabled);
    expect(gate.allowed).toEqual(PROJECT_CONFIG.licenseGate.allowed);
    if (gate.enabled) {
      expect(gate.allowed.length).toBeGreaterThan(0);
    }
    expect(parseLicenseGate('[license_gate]\nenabled = false\nallowed = ["MIT", "ISC"]\n[other]\nallowed = ["X"]'))
      .toEqual({ enabled: false, allowed: ['MIT', 'ISC'] });
  });
});

describe('update rules mock', () => {
  const rule = (id: string) => handleGetUpdateRules().find((r) => r.app_id === id);

  it('persists changes and sorts newest first', () => {
    handleSetAppHidden({ appId: 'rustdesk/rustdesk', isHidden: true });
    hydrateDemoStore();
    expect(handleGetUpdateRules()[0].app_id).toBe('rustdesk/rustdesk');
    expect(rule('rustdesk/rustdesk')?.is_hidden).toBe(true);
  });

  it('freezing clears the skipped version and blocks new skips', () => {
    expect(rule('obsproject/obs-studio')?.skipped_version).not.toBeNull();
    handleSetAppFrozen({ appId: 'obsproject/obs-studio', isFrozen: true });
    expect(rule('obsproject/obs-studio')?.skipped_version).toBeNull();
    handleSetAppSkipVersion({ appId: 'obsproject/obs-studio', version: '99.0.0' });
    expect(rule('obsproject/obs-studio')?.skipped_version).toBeNull();
  });

  it('drops a rule once every field is cleared', () => {
    handleSetAppHidden({ appId: 'alacritty/alacritty', isHidden: false });
    expect(rule('alacritty/alacritty')).toBeUndefined();
  });
});

describe('watch notifications mock', () => {
  it('dismiss and restore move one notification between the lists', () => {
    const [first] = handleGetWatchNotifications();
    expect(first).toBeDefined();
    expect(handleDismissWatchNotification({ appId: first.app_id, expectedVersion: first.version + '-other' })).toBe(false);
    expect(handleDismissWatchNotification({ appId: first.app_id, expectedVersion: first.version })).toBe(true);
    expect(handleGetWatchNotifications().some((n) => n.app_id === first.app_id)).toBe(false);
    expect(handleGetDismissedWatchNotifications()[0].app_id).toBe(first.app_id);

    expect(handleRestoreWatchNotification({ appId: first.app_id })).toBe(true);
    expect(handleGetWatchNotifications()[0]).toEqual(first);
    expect(handleDismissWatchNotification({ appId: 'nobody/nothing' })).toBe(false);
  });

  it('unwatching an app hides its notifications', () => {
    const [first] = handleGetWatchNotifications();
    expect(demoStore().watched.has(first.app_id)).toBe(true);
    handleUnwatchApp({ appId: first.app_id });
    expect(handleGetWatchNotifications().some((n) => n.app_id === first.app_id)).toBe(false);
  });
});

describe('local app scan mock', () => {
  it('offers only unmanaged apps across tiers and imports them into my apps', () => {
    const installedIds = new Set(handleGetInstalledApps().map((i) => i.app_id.toLowerCase()));
    const scanned = handleScanAndMatchLocalApps();
    expect(scanned.length).toBeGreaterThan(0);
    expect(scanned.some((m) => installedIds.has(m.catalog_id.toLowerCase()))).toBe(false);
    expect(new Set(scanned.map((m) => m.confidence_tier))).toEqual(new Set(['high', 'medium', 'low']));
    expect(scanned.every((m) => (m.match_reasons ?? []).length > 0)).toBe(true);

    const high = scanned.filter((m) => m.confidence_tier === 'high');
    const requests = high.map((m) => ({
      app_id: m.catalog_id,
      app_name: m.name,
      version: m.local_version,
      install_path: m.resolved_executable_path,
    }));
    expect(handleImportMatchedApps({ apps: requests })).toBe(high.length);
    // 重复导入不新增
    expect(handleImportMatchedApps({ apps: requests })).toBe(0);

    const after = handleGetInstalledApps();
    for (const m of high) {
      const row = after.find((i) => i.app_id === m.catalog_id);
      expect(row?.install_method).toBe('system_import');
    }
    const rescanned = handleScanAndMatchLocalApps().map((m) => m.catalog_id);
    expect(rescanned.some((id) => high.some((m) => m.catalog_id === id))).toBe(false);
  });
});

describe('settings & icon cycle demo parity', () => {
  it('handleImportUserData returns numeric settings_applied matching Rust usize', () => {
    const res = handleImportUserData();
    expect(typeof res.settings_applied).toBe('number');
    expect(res).toEqual({
      favorites_added: 0,
      watched_added: 0,
      settings_applied: 0,
      custom_apps_restored: 0,
      custom_apps_skipped: 0,
      custom_apps_failed: 0,
      custom_apps_invalid: false,
    });
  });

  it('only exposes extra sources and persists their order, including an explicit empty list', () => {
    const read = () => handleGetSettings({ ui_scale: '100', font_size: '14' });
    const key = 'catalog_source_urls';
    const official = PROJECT_CONFIG.catalog.defaultSourceUrl;
    demoStore().settings.catalog_source_url = official;
    expect(read()).not.toHaveProperty('catalog_source_url');
    expect(read()[key]).toBe('[]');
    const a = 'https://example.com/a';
    const b = 'https://example.com/b';
    demoStore().settings.catalog_source_url = a;
    expect(read()[key]).toBe(JSON.stringify([a]));
    handleSaveSetting({ key, value: JSON.stringify(['  ' + b, a]) });
    hydrateDemoStore();
    expect(read()[key]).toBe(JSON.stringify([b, a]));
    for (const list of [[official], [a, a + '#same'], [''], ['https://u:p@example.org'], ['//network'], ['smb://host/file']]) {
      expect(() => handleSaveSetting({ key, value: JSON.stringify(list) })).toThrow();
    }
    expect(read()[key]).toBe(JSON.stringify([b, a]));
    handleSaveSetting({ key, value: '[]' });
    hydrateDemoStore();
    expect(read()[key]).toBe('[]');
  });

  it('handleSaveSetting and handleSwitchMirror persist across hydrate and merge into handleGetSettings', () => {
    handleSaveSetting({ key: 'portable_dir', value: 'D:\\Apps' });
    handleSaveSetting({ key: 'update_frequency', value: 'manual' });
    handleSwitchMirror({ mirrorId: 'direct' });

    hydrateDemoStore();

    const settings = handleGetSettings({
      ui_scale: '110',
      font_size: '16',
      theme: 'dark',
      language: 'en-US',
    });
    expect(settings).toMatchObject({
      portable_dir: 'D:\\Apps',
      update_frequency: 'manual',
      active_mirror: 'direct',
      ui_scale: '110',
      font_size: '16',
      theme: 'dark',
      language: 'en-US',
    });
  });

  it('handleGetAppIconCycle starts at level 1 and wraps cleanly within 1..=total_levels', () => {
    const restored = handleGetAppIconCycle(
      { appId: 'rustdesk/rustdesk' },
      'restore_or_fetch_icon_cycle',
    );
    expect(restored).not.toBeNull();
    expect(restored!.level).toBe(1);
    expect(restored!.total_levels).toBeGreaterThanOrEqual(1);

    for (let i = 0; i < 4; i += 1) {
      const cycled = handleGetAppIconCycle({ appId: 'rustdesk/rustdesk' }, 'cycle_app_icon');
      expect(cycled).not.toBeNull();
      expect(cycled!.total_levels).toBeDefined();
      expect(cycled!.level).toBeGreaterThanOrEqual(1);
      expect(cycled!.level).toBeLessThanOrEqual(cycled!.total_levels!);
    }
  });

  it('handleSaveCustomScanDirs validates, persists, and imports Node PM install_method cleanly', () => {
    for (const bad of [
      'C:\\',
      '%WINDIR%',
      '%SystemRoot%\\System32',
      'C:\\ProgramData\\Microsoft\\Windows',
      'D:\\Apps\u0000Evil',
      '\\\\attacker\\share',
      '/etc/ssh',
    ]) {
      expect(() => handleSaveCustomScanDirs({ dirs: [bad], previousDirs: [] }), bad).toThrow();
    }
    const saved = handleSaveCustomScanDirs({ dirs: ['D:\\PortableApps\\', 'D:\\MissingTools'], previousDirs: [] });
    expect(saved).toEqual([
      { path: 'D:\\PortableApps', exists: true },
      { path: 'D:\\MissingTools', exists: false },
    ]);
    hydrateDemoStore();
    expect(handleListCustomScanDirs()).toEqual(saved);
    expect(() => handleSaveCustomScanDirs({ dirs: [] })).toThrow();
    expect(handleSaveCustomScanDirs({ dirs: [], previousDirs: [saved[0].path] })).toEqual([saved[1]]);

    const added = handleImportMatchedApps({
      apps: [
        {
          app_id: 'openai/codex',
          app_name: 'Codex',
          version: '0.9.0',
          install_path: 'D:\\nodejs\\node_modules\\@openai\\codex',
          install_method: 'npm',
          package_name: '@openai/codex',
        },
      ],
    });
    expect(added).toBe(1);
    const installed = handleGetInstalledApps().find((a) => a.app_id === 'openai/codex');
    expect(installed?.install_method).toBe('npm');
    expect(installed?.asset_name).toBe('@openai/codex');

    // 与后端同口径：未知安装方式按 system_import 纳管，Node 包缺包名整条跳过
    const mixed = handleImportMatchedApps({
      apps: [
        { app_id: 'demo-test/plain-tool', app_name: 'Plain', version: '1.0.0', install_method: 'evil_method' },
        { app_id: 'demo-test/node-tool', app_name: 'Node Tool', version: '1.0.0', install_method: 'pnpm' },
      ],
    });
    expect(mixed).toBe(1);
    expect(handleGetInstalledApps().find((a) => a.app_id === 'demo-test/plain-tool')?.install_method).toBe(
      'system_import',
    );
    expect(handleGetInstalledApps().some((a) => a.app_id === 'demo-test/node-tool')).toBe(false);
  });
});

describe('version probe & manual override mock', () => {
  it('rejects probing auto and node_pm apps while permitting editable apps', () => {
    const autoApp = handleGetInstalledApps().find((a) => a.version.trim() && !a.version_source);
    expect(autoApp).toBeDefined();
    expect(() => handleProbeAppVersion({ appId: autoApp!.app_id })).toThrow('已有版本号');

    handleImportMatchedApps({
      apps: [
        {
          app_id: 'openai/codex',
          app_name: 'Codex',
          version: '0.9.0',
          install_path: 'D:\\nodejs\\node_modules\\@openai\\codex',
          install_method: 'npm',
          package_name: '@openai/codex',
        },
      ],
    });
    expect(() => handleProbeAppVersion({ appId: 'openai/codex' })).toThrow('package.json');

    handleImportMatchedApps({
      apps: [
        {
          app_id: 'demo-test/unknown-ver',
          app_name: 'Unknown Ver',
          version: '',
          install_path: 'D:\\Tools\\unknown.exe',
          install_method: 'system_import',
        },
      ],
    });
    expect(handleProbeAppVersion({ appId: 'demo-test/unknown-ver' })).toBe('1.0.0');
    expect(
      handleGetInstalledApps().find((a) => a.app_id === 'demo-test/unknown-ver')?.version_source,
    ).toBe('probed');
  });

  it('clearing a version excludes the app from cached and live demo updates', () => {
    const target = handleGetInstalledApps()[0];
    expect(target).toBeDefined();
    demoStore().installed = demoStore().installed.map((item) =>
      item.app_id === target.app_id ? { ...item, version_source: 'probed' } : item,
    );

    expect(handleSetAppVersion({ appId: target.app_id, version: '   ' })).toBe('');
    const updated = handleGetInstalledApps().find((a) => a.app_id === target.app_id);
    expect(updated?.version).toBe('');
    expect(updated?.version_source).toBe('manual');

    expect(handleGetCachedUpdates().some((u) => u.app_id === target.app_id)).toBe(false);
    expect(handleCheckForUpdates().some((u) => u.app_id === target.app_id)).toBe(false);
  });
});

describe('installer download & cancel mock', () => {
  it('returns false when idle and cancels active download_asset mid-flight', async () => {
    expect(handleCancelDownload({ appId: 'acme/idle-app' })).toBe(false);

    const dlPromise = handleDownloadAsset({ appId: 'acme/demo-dl', assetName: 'demo.apk' });
    expect(handleCancelDownload({ appId: 'acme/demo-dl' })).toBe(true);
    await expect(dlPromise).rejects.toThrow('download-cancelled:');
    expect(handleCancelDownload({ appId: 'acme/demo-dl' })).toBe(false);
  });
});

it('applies the configured Launchpad subset even when the local draft gate is off', () => {
  const args = { repoUrl: 'acme/no-claude' };
  const review = handlePreflightLaunchpadSubmission(args, { enabled: true, allowed: ['MITNC-1.0'] });
  expect(review.license).toBe('MITNC-1.0');
  expect(review.ok).toBe(true);
  expect(review.checks.find((c) => c.key === 'license')?.status).toBe('warn');
  const denied = handlePreflightLaunchpadSubmission(args, { enabled: false, allowed: ['MIT'] });
  expect(denied.ok).toBe(false);
  expect(denied.checks.find((c) => c.key === 'license')?.status).toBe('fail');
});
