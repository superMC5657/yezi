/** 通过 handler 外部接口验证 `DemoStore`：本地库 overlay、任意卡片解析、隐藏规则与重置隔离。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { demoStore, resetDemoStore, visibleCatalogSummaries } from '../demoState';
import { findSummary, summaries } from '../fixtures';
import { DEMO_TREND_SNAPSHOT } from '../trendSnapshot';
import {
  handleGetAppDetails,
  handleGetCategoryApps,
  handleGetLatestCatalogApps,
  handleGetReadmeVariants,
  handleGetRepoCardsBatch,
  handleGetSearchListCache,
  handleGetSimilarApps,
  handleSaveSearchListCache,
  handleSearchApps,
} from './catalog';
import { handleClearFeedFeedback, handleDismissFeatured, handleGetFeaturedPage } from './featured';
import { handleDemoLifecycle, handleGetInstalledApps, handleInstallApp, handleSetAppHidden } from './installer';
import { handleSaveSetting } from './settings';
import { handleToggleLaunchpadUpvote, handleGetLaunchpadFeed } from './launchpad';
import { handleAddFavorite, handleGetFavoriteEntries, handleGetFavorites, handleToggleFavorite } from './social';

const LOCAL_ID = 'tw93/pake';
const LAUNCHPAD_ID = 'acme/hyper-term';
const TREND = DEMO_TREND_SNAPSHOT.daily.find((t) => !findSummary(`${t.owner}/${t.repo}`))!;
const TREND_ID = `${TREND.owner}/${TREND.repo}`.toLowerCase();

beforeEach(() => {
  resetDemoStore();
});

function featuredIds(): string[] {
  const page = handleGetFeaturedPage({ visitSeed: 1 });
  return [...page.hero, ...page.shelves.flatMap((s) => s.items)].map((p) => p.app.id.toLowerCase());
}

describe('DemoStore catalog overlay', () => {
  it('merges active Local Library entries stamped as local and searchable', () => {
    expect(findSummary(LOCAL_ID)).toBeUndefined();
    const hit = handleSearchApps({ query: 'pake' }).find((s) => s.id === LOCAL_ID);
    expect(hit).toMatchObject({ source: 'local', is_cataloged: true, is_verified: false });
    const localIds = visibleCatalogSummaries()
      .filter((s) => s.source === 'local')
      .map((s) => s.id);
    // 4 条本地库：2 已收录 + 2 已提交；草稿与归档行不入目录
    expect(localIds.sort()).toEqual(['ente-io/ente', 'lencx/noi', 'tagstudiodev/tagstudio', 'tw93/pake']);
  });
});

describe('DemoStore resolves non-catalog cards', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it.each([
    ['Local Library', LOCAL_ID],
    ['Launchpad', LAUNCHPAD_ID],
    ['Launchpad (codeberg)', 'codeberg:pixel-forge/palette'],
    ['external trend', TREND_ID],
    ['arbitrary coordinate', 'someone/somewhere'],
  ])('%s detail, readme and install succeed', async (_label, id) => {
    const detail = handleGetAppDetails({ id });
    expect(detail.id.toLowerCase()).toBe(id);
    expect(detail.releases.length).toBeGreaterThan(0);
    expect(handleGetReadmeVariants({ appId: id }).variants.length).toBe(2);

    const pending = handleInstallApp({ appId: id });
    await vi.runAllTimersAsync();
    const installed = await pending;
    expect(installed.app_id.toLowerCase()).toBe(id);
    expect(handleGetInstalledApps().some((i) => i.app_id.toLowerCase() === id)).toBe(true);
  });

  it('repo cards hydrate known cards and keep unknown coordinates DB-only null', () => {
    const [local, launchpad, trend, unknown] = handleGetRepoCardsBatch({
      ids: [LOCAL_ID, LAUNCHPAD_ID, TREND_ID, 'someone/somewhere'],
    });
    expect(local?.summary.source).toBe('local');
    expect(launchpad?.summary.id).toBe(LAUNCHPAD_ID);
    expect(trend?.summary.id).toBe(TREND_ID);
    expect(unknown).toBeNull();
  });

  it('still rejects ids that are not coordinates', () => {
    expect(() => handleGetAppDetails({ id: 'not a repo' })).toThrow('unknown app');
  });

  it('update mode preserves existing install_path, install_method, install_scope and uninstall_command', async () => {
    demoStore().installed = [
      {
        app_id: LOCAL_ID,
        app_name: 'Pake',
        version: 'v0.1.0',
        installed_at: 1700000000,
        install_method: 'portable_exe',
        install_path: 'D:\\Tools\\bin\\pake.exe',
        install_scope: 'external_inplace',
        asset_name: 'pake-windows.exe',
        asset_sha256: 'abc',
        uninstall_command: 'custom-uninstall',
      },
    ];

    const pending = handleInstallApp({ appId: LOCAL_ID, mode: 'update' });
    await vi.runAllTimersAsync();
    const updated = await pending;

    expect(updated.install_path).toBe('D:\\Tools\\bin\\pake.exe');
    expect(updated.install_method).toBe('portable_exe');
    expect(updated.install_scope).toBe('external_inplace');
    expect(updated.uninstall_command).toBe('custom-uninstall');
    expect(updated.asset_name).toBe('pake-windows.exe');
    expect(updated.version).not.toBe('v0.1.0');
  });
});

describe('demo install location', () => {
  const appId = 'acme/tool';
  beforeEach(() => {
    vi.useFakeTimers();
    handleSaveSetting({ key: 'portable_dir', value: 'D:/portable' });
    handleSaveSetting({ key: 'shared_dir', value: 'D:/mine' });
  });
  afterEach(() => vi.useRealTimers());

  it.each([
    ['portable', undefined, 'D:/portable/acme-tool', 'D:/portable/acme-tool'],
    ['shared', undefined, 'D:/mine', 'D:/mine/tool.exe'],
    ['portable', 'E:/once', 'E:/once/acme-tool', 'E:/once/acme-tool'],
    ['shared', 'E:/once', 'E:/once', 'E:/once/tool.exe'],
  ] as const)('previews and installs %s with override %s', async (placement, dir, path, target) => {
    const asset = { name: 'tool.zip', kind: 'portable_zip', os: 'windows' };
    const preview = handleDemoLifecycle('preview_install_dir', { appId, placement, dir, asset });
    expect(preview).toMatchObject({ path });
    const pending = handleInstallApp({
      appId, assetName: asset.name, customInstallDir: dir,
      expectedInstallDir: path,
      placement: placement === 'shared' ? placement : undefined,
    });
    await vi.runAllTimersAsync();
    expect(await pending).toMatchObject({ install_path: target, install_scope: 'yezi_portable' });
    expect(demoStore().history[0].target).toBe(target);
    expect(demoStore().settings).toMatchObject({ portable_dir: 'D:/portable', shared_dir: 'D:/mine' });
    handleSaveSetting({ key: placement + '_dir', value: 'E:/changed' });
    const update = handleInstallApp({ appId, mode: 'update' });
    await vi.runAllTimersAsync();
    expect((await update).install_path).toBe(target);
  });

  it.each([
    ['Tool.app.zip', 'portable_zip', undefined, '/Applications'],
    ['Tool.app.tar.gz', 'portable_tarball', '/Users/Demo/Apps', '/Users/Demo/Apps'],
  ] as const)('uses the macOS bundle parent for %s and refuses shared placement', async (name, kind, dir, path) => {
    const asset = { name, kind, os: 'macos' };
    expect(handleDemoLifecycle('preview_install_dir', { appId, placement: 'shared', dir, asset })).toBeNull();
    await expect(handleInstallApp({ appId, assetName: name, placement: 'shared' })).rejects.toThrow('共享目录');
    expect(demoStore().history).toHaveLength(0);
    expect(handleDemoLifecycle('preview_install_dir', { appId, placement: 'portable', dir, asset })).toMatchObject({ path });
    const install = handleInstallApp({ appId, assetName: name, customInstallDir: dir });
    await vi.runAllTimersAsync();
    expect(await install).toMatchObject({ install_scope: 'macos_app', install_path: path + '/Tool.app' });
  });

  it('expands default placeholders without redirecting the default MSI', async () => {
    handleSaveSetting({ key: 'portable_dir', value: '%LOCALAPPDATA%\\Programs\\yezi-apps' });
    handleSaveSetting({ key: 'shared_dir', value: '~/.local/bin' });
    expect(handleDemoLifecycle('preview_install_dir', { appId, placement: 'shared' }))
      .toMatchObject({ path: 'C:\\Users\\Demo\\.local\\bin' });
    expect(handleDemoLifecycle('preview_install_dir', { appId, placement: 'portable' }))
      .toMatchObject({ path: 'C:\\Users\\Demo\\AppData\\Local\\Programs\\yezi-apps\\acme-tool' });
    const pending = handleInstallApp({ appId });
    await vi.runAllTimersAsync();
    expect((await pending).install_path).toBe('C:\\Program Files\\tool');
  });

  it('refuses a changed shared destination before starting a download', async () => {
    handleSaveSetting({ key: 'shared_dir', value: 'E:/changed' });
    await expect(handleInstallApp({
      appId, assetName: 'tool.zip', placement: 'shared', expectedInstallDir: 'D:/mine',
    })).rejects.toThrow('安装位置已变化');
    expect(demoStore().history).toHaveLength(0);
  });
});

describe('UpdateRule.is_hidden filters every catalog list', () => {
  it('hides the app from search, category, latest, featured and similar', () => {
    const target = summaries.find((s) => s.added_at && featuredIds().includes(s.id.toLowerCase()))!;
    expect(target).toBeDefined();
    const id = target.id;
    const inSearch = () => handleSearchApps({ query: target.name }).some((s) => s.id === id);
    const inCategory = () =>
      handleGetCategoryApps({ category: target.category, perPage: 50, page: 1 }).matched_ids.includes(id);
    const inLatest = () => handleGetLatestCatalogApps({ perPage: 50 }).matched_ids.includes(id);
    const inFeatured = () => featuredIds().includes(id.toLowerCase());
    expect([inSearch(), inCategory(), inLatest(), inFeatured()]).toEqual([true, true, true, true]);

    handleSetAppHidden({ appId: id, isHidden: true });

    expect([inSearch(), inCategory(), inLatest(), inFeatured()]).toEqual([false, false, false, false]);
    const similar = handleGetSimilarApps({ appId: summaries.find((s) => s.category === target.category && s.id !== id)!.id, limit: 8 });
    expect(similar.items.some((i) => i.app.id === id)).toBe(false);
  });
});

describe('favorites keep uncataloged entries', () => {
  it('returns uncataloged favorites newest first with is_cataloged=false', () => {
    handleToggleFavorite({ appId: TREND_ID });
    expect(handleGetFavorites()[0]).toBe(TREND_ID);
    const entry = handleGetFavoriteEntries().find((e) => e.app_id === TREND_ID);
    expect(entry?.is_cataloged).toBe(false);

    handleToggleFavorite({ appId: LOCAL_ID });
    expect(handleGetFavoriteEntries().find((e) => e.app_id === LOCAL_ID)?.is_cataloged).toBe(true);
  });
});

describe('resetDemoStore isolates every slice', () => {
  it('drops persisted and session state in one call', () => {
    handleToggleFavorite({ appId: TREND_ID });
    handleSetAppHidden({ appId: 'rustdesk/rustdesk', isHidden: true });
    handleDismissFeatured({ target: 'dev', scope: 'category' });
    handleSaveSearchListCache({ cacheKey: 'k', normQuery: 'q', payloadJson: '[]' });
    const lp = handleGetLaunchpadFeed({}).spotlight[0];
    handleToggleLaunchpadUpvote({ discussionNumber: lp.discussion_number, currentlyUpvoted: false });
    demoStore().iconLevel.set('x/y', 3);

    resetDemoStore();

    expect(handleGetFavorites()).not.toContain(TREND_ID);
    expect(demoStore().updateRules.some((r) => r.app_id === 'rustdesk/rustdesk')).toBe(false);
    expect(handleClearFeedFeedback()).toBe(0);
    expect(handleGetSearchListCache({ cacheKey: 'k' })).toBeNull();
    expect(handleGetLaunchpadFeed({}).spotlight[0].viewer_has_upvoted).toBe(false);
    expect(demoStore().iconLevel.size).toBe(0);
  });
});

it('adds a demo favorite only once and leaves an existing favorite in place', () => {
  expect(handleAddFavorite({ appId: 'test/collection-new' })).toBe(true);
  const saved = handleGetFavorites();
  expect(handleAddFavorite({ appId: 'TEST/COLLECTION-NEW' })).toBe(false);
  expect(handleGetFavorites()).toEqual(saved);
  expect(saved.filter((id) => id === 'test/collection-new')).toHaveLength(1);
  expect(() => handleAddFavorite({ appId: 'not an app' })).toThrow('Invalid app ID');
});
