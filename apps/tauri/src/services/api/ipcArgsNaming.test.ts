/** 校验 `services/api` 所有 IPC 请求参数键均为 camelCase。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fixture from '../../../../../tests/fixtures/backup-v1.json';
import * as tauriEvents from '@tauri-apps/api/event';
import type { DownloadProgressPayload } from '../../types';
import * as clientModule from './client';
import * as catalog from './catalog';
import * as installer from './installer';
import * as launchpad from './launchpad';
import * as plugins from './plugins';
import { webcrypto, createHash } from 'node:crypto';
import issue from '../../../../../tests/fixtures/launchpad-submission.json';
import * as settings from './settings';
import * as social from './social';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));

const CAMEL = /^[a-z][a-zA-Z0-9]*$/;

type Captured = { cmd: string; args: Record<string, unknown> };

function stubFor(cmd: string): unknown {
  switch (cmd) {
    case 'get_launchpad_feed':
      return { spotlight: [], items: [], is_stale: false };
    case 'get_category_apps':
      return { items: [], total: 0, has_more: false };
    case 'search_apps_online':
      return { rows: [], sid: 'sid' };
    case 'get_platforms_lite':
      return { id: 'x', platforms: [] };
    case 'get_readme_variants':
      return { variants: [] };
    case 'get_similar_apps':
      return { target_id: 'o/r', target_alternatives: [], items: [] };
    case 'resolve_collection_apps':
      return [];
    case 'fetch_or_cache_asset_url':
      return 'https://example.com/x.png';
    case 'get_or_fetch_icon':
      return 'data:,';
    case 'cycle_app_icon':
      return { url: '', level: 1 };
    case 'get_license_allowlist':
      return { enabled: true, allowed: ['MIT'] };
    case 'get_custom_app_pr_url':
      return 'https://example.com/pr';
    case 'get_custom_app_pr_payload':
      return '{}';
    case 'collect_local_app':
    case 'revert_collected_to_draft':
    case 'withdraw_submitted':
      return {
        id: 'o/r',
        item: { id: 'o/r' },
        status: 'collected',
        pr_url: null,
        created_at: 1,
        updated_at: 1,
        archived: false,
      };
    case 'import_matched_apps':
      return 0;
    case 'delete_custom_app':
    case 'unwatch_app':
    case 'watch_app':
    case 'dismiss_watch_notification':
    case 'restore_watch_notification':
    case 'unstar_app':
    case 'add_favorite':
    case 'toggle_favorite':
    case 'uninstall_app':
    case 'unmanage_app':
    case 'launch_app':
    case 'show_file_in_folder':
    case 'open_folder':
    case 'switch_mirror':
    case 'save_setting':
      return true;
    case 'fetch_starred_status':
      return false;
    case 'oauth_device_poll':
      return { status: 'pending' };
    case 'get_runtime_config':
      return {
        online_search_page_size: 20,
        recent_view_display_limit: 8,
        web_base_url: 'https://yezi-webx.pages.dev',
        app_repo: 'superMC5657/yezi',
        launchpad_discussions_repo: 'superMC5657/yezi-launchpad',
        launchpad_submit_issue_url:
          'https://github.com/superMC5657/yezi-launchpad/issues/new?template=submit-launchpad.yml',
      };
    case 'select_folder':
    case 'get_cli_deep_link':
    case 'get_oauth_user':
    case 'restore_or_fetch_icon_cycle':
      return null;
    default:
      return undefined;
  }
}

describe('ipc args naming (camelCase)', () => {
  const captured: Captured[] = [];

  beforeEach(() => {
    captured.length = 0;
    vi.restoreAllMocks();
    vi.spyOn(clientModule, 'isTauri', 'get').mockReturnValue(true);
    vi.spyOn(clientModule, 'tauriInvoke').mockImplementation(async (cmd: string, args = {}) => {
      captured.push({ cmd, args: { ...(args as Record<string, unknown>) } });
      return stubFor(cmd) as never;
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('passes only camelCase identity and digest for a plugin document', async () => {
    vi.stubGlobal('crypto', webcrypto);
    await plugins.choosePlugin(false);
    const text = '私有标记';
    const source = { appId: 'owner/repo', releaseId: '204', tag: 'v1', language: '', kind: 'changelog' as const };
    const reference = await plugins.pluginReference({ ...source }, text);
    const payload = { action: 'authorize' as const, id: 'test.demo', command: 'echo', reference, request: 'req', locale: 'en-US' };
    await plugins.pluginAction(payload);
    expectAllCamel();
    expect(captured).toEqual([
      { cmd: 'plugin_preview', args: { development: false } },
      { cmd: 'plugin_reference', args: { reference: { ...source, digest: createHash('sha256').update(text).digest('hex') } } },
      { cmd: 'plugin_action', args: { payload } },
    ]);
    for (const key of [...Object.keys(payload), ...Object.keys(reference)]) expect(key).toMatch(CAMEL);
    expect(JSON.stringify(captured)).not.toContain(text);
  });

  it('binds cancellation to the active transfer and does not cancel a finished command', async () => {
    let finish!: () => void;
    vi.spyOn(clientModule, 'tauriInvoke').mockImplementationOnce(() =>
      new Promise<never>((resolve) => { finish = () => resolve(undefined as never); }),
    );
    const pending = installer.downloadAsset('Acme/App', 'file.zip');
    const attemptId = vi.mocked(clientModule.tauriInvoke).mock.calls[0][1]?.attemptId;
    expect(attemptId).toEqual(expect.any(Number));
    await installer.cancelDownload('acme/app');
    expect(captured).toEqual([{ cmd: 'cancel_download', args: { appId: 'acme/app', attemptId } }]);
    finish();
    await pending;
    expect(await installer.cancelDownload('acme/app')).toBe(false);
    expect(captured).toHaveLength(1);
  });

  it('keeps concurrent apps and a later retry separate while the first cancellation receipt is delayed', async () => {
    const commands = new Map<string, { id: unknown; finish: () => void }>();
    const clicks: unknown[] = [];
    let releaseClick!: () => void;
    vi.spyOn(clientModule, 'tauriInvoke').mockImplementation(async (cmd, args = {}) => {
      const app = String(args.appId).toLowerCase();
      if (cmd === 'cancel_download') {
        clicks.push([app, args.attemptId]);
        if (clicks.length === 1) await new Promise<void>(r => { releaseClick = r; });
        return true as never;
      }
      return new Promise<never>(r => commands.set(app, {
        id: args.attemptId, finish: () => r(undefined as never),
      }));
    });
    const a = installer.downloadAsset('acme/A'), b = installer.downloadAsset('acme/B');
    const first = commands.get('acme/a')!, other = commands.get('acme/b')!;
    const pendingClick = installer.cancelDownload('ACME/a');
    first.finish(); await a;
    const retry = installer.downloadAsset('acme/a'), next = commands.get('acme/a')!;
    await installer.cancelDownload('acme/b');
    releaseClick(); await pendingClick;
    await installer.cancelDownload('acme/a');
    expect(new Set([first.id, other.id, next.id]).size).toBe(3);
    expect(clicks).toEqual([['acme/a', first.id], ['acme/b', other.id], ['acme/a', next.id]]);
    other.finish(); next.finish(); await Promise.all([b, retry]);
  });

  it('opens a leftover by its scan ticket and candidate id without a path', async () => {
    await installer.openLeftoverDirectory('scan-ticket', 7);
    expect(captured).toEqual([{ cmd: 'open_leftover_directory', args: { token: 'scan-ticket', id: 7 } }]);
  });

  it('sends the chosen placement and never submits a target path to delete', async () => {
    await installer.installApp('acme/tool', { assetName: 'tool.zip', customInstallDir: '/bin', allowUnverified: false, mode: 'install', placement: 'shared' });
    expect(captured[0]).toMatchObject({ cmd: 'install_app', args: { placement: 'shared', customInstallDir: '/bin' } });
    await installer.uninstallApp('acme/tool', 'bound', false);
    await installer.cleanLeftovers('scan', [3]);
    await installer.applyAction('backup');
    expect(captured.slice(1)).toEqual([
      { cmd: 'uninstall_app', args: { appId: 'acme/tool', token: 'bound', purge: false } },
      { cmd: 'clean_leftovers', args: { token: 'scan', selected: [3] } },
      { cmd: 'apply_action', args: { token: 'backup' } },
    ]);
  });

  it('sends the one-shot binding independently of asset approval', async () => {
    await installer.installApp('acme/tool', { allowUnverified: false, mode: 'update', bindingToken: 'bind' });
    expect(captured[0]).toMatchObject({
      cmd: 'install_app', args: { appId: 'acme/tool', bindingToken: 'bind', approval: null, allowUnverified: false },
    });
  });

  it('delivers only current attempt events across concurrent apps, reordered retries, and retired commands', async () => {
    const delivered = vi.fn();
    const finish = new Map<string, () => void>();
    const attempts = new Map<string, number>();
    let transport!: (event: tauriEvents.Event<DownloadProgressPayload>) => void;
    const listen = vi.mocked(tauriEvents.listen).mockImplementationOnce(async (_event, callback) => {
      transport = callback as typeof transport;
      return () => {};
    });
    vi.spyOn(clientModule, 'tauriInvoke').mockImplementation((cmd, args = {}) => {
      if (cmd !== 'download_asset') throw new Error(cmd);
      const id = String(args.appId);
      attempts.set(id, Number(args.attemptId));
      return new Promise<never>((resolve) => finish.set(id, () => resolve(undefined as never)));
    });
    const stop = await installer.onDownloadProgress(delivered);
    expect(listen).toHaveBeenCalledWith('yezi://download-progress', expect.any(Function));
    const send = (id: string, attempt: number | undefined, state: DownloadProgressPayload['state']) => transport({
      event: 'yezi://download-progress', id: 1,
      payload: { task_id: id, attempt_id: attempt, state, downloaded_bytes: 0, total_bytes: 0, speed_bytes_per_sec: 0 },
    });
    send('acme/a', undefined, 'tampered');
    const a = installer.downloadAsset('acme/a');
    const b = installer.downloadAsset('acme/b');
    const old = attempts.get('acme/a');
    const bId = attempts.get('acme/b');
    send('acme/a', bId, 'tampered'); // right attempt number, wrong app
    send('acme/a', old, 'verifying');
    finish.get('acme/a')!(); await a;
    send('acme/a', old, 'tampered'); // after receipt
    const retry = installer.downloadAsset('acme/a');
    const fresh = attempts.get('acme/a');
    expect(fresh).not.toBe(old);
    send('acme/a', old, 'tampered');
    send('acme/b', bId, 'cancelled');
    send('acme/a', fresh, 'verifying');
    send('acme/a', fresh, 'tampered');
    send('acme/a', fresh, 'tampered');
    finish.get('acme/a')!(); finish.get('acme/b')!();
    await Promise.all([retry, b]);
    send('acme/b', bId, 'verified');
    expect(delivered.mock.calls.map(([frame]) => [frame.task_id, frame.attempt_id, frame.state])).toEqual([
      ['acme/a', old, 'verifying'], ['acme/b', bId, 'cancelled'], ['acme/a', fresh, 'verifying'],
      ['acme/a', fresh, 'tampered'], ['acme/a', fresh, 'tampered'],
    ]);
    stop();
  });

  it('resynchronizes dropped frames from real IPC without reviving old attempts or overruling live frames', async () => {
    let transport!: (event: tauriEvents.Event<DownloadProgressPayload>) => void;
    vi.mocked(tauriEvents.listen).mockImplementationOnce(async (_label, callback) => {
      transport = callback as typeof transport;
      return () => {};
    });
    const finish = new Map<string, () => void>();
    const attempts = new Map<string, number>();
    let answer!: (value: DownloadProgressPayload[]) => void;
    vi.mocked(clientModule.tauriInvoke).mockImplementation((cmd, args = {}) => {
      if (cmd === 'download_progress_snapshot') {
        captured.push({ cmd, args });
        return new Promise<never>((resolve) => { answer = (value) => resolve(value as never); });
      }
      const id = String(args.appId);
      attempts.set(id, Number(args.attemptId));
      return new Promise<never>((resolve) => finish.set(id, () => resolve(undefined as never)));
    });
    const a = installer.downloadAsset('acme/a');
    const b = installer.downloadAsset('acme/b');
    const c = installer.downloadAsset('acme/c');
    const delivered = vi.fn();
    const stop = await installer.onDownloadProgress(delivered);
    const frame = (task_id: string, state: DownloadProgressPayload['state'], attempt_id = attempts.get(task_id)) =>
      ({ task_id, attempt_id, state, downloaded_bytes: 100, total_bytes: 100, speed_bytes_per_sec: 0 });
    transport({ event: 'yezi://download-progress', id: 1, payload: frame('acme/a', 'installing') });
    finish.get('acme/c')!(); await c;
    answer([
      frame('acme/a', 'verifying'), frame('acme/b', 'tampered'),
      frame('acme/b', 'cancelled', attempts.get('acme/a')), frame('acme/c', 'verifying'),
    ]);
    await Promise.resolve();
    expect(captured).toEqual([{ cmd: 'download_progress_snapshot', args: {} }]);
    expect(delivered.mock.calls.map(([p]) => [p.task_id, p.state])).toEqual([
      ['acme/a', 'installing'], ['acme/b', 'tampered'],
    ]);
    finish.get('acme/a')!(); finish.get('acme/b')!(); await Promise.all([a, b]);
    stop();
  });

  it('still consumes the current event if the snapshot IPC fails', async () => {
    let transport!: (event: tauriEvents.Event<DownloadProgressPayload>) => void;
    vi.mocked(tauriEvents.listen).mockImplementationOnce(async (_label, callback) => {
      transport = callback as typeof transport;
      return () => {};
    });
    let attempt: number | undefined;
    let finish!: () => void;
    vi.mocked(clientModule.tauriInvoke).mockImplementation((cmd, args = {}) => {
      if (cmd === 'download_progress_snapshot') return Promise.reject(new Error('old host'));
      attempt = Number(args.attemptId);
      return new Promise<never>((resolve) => { finish = () => resolve(undefined as never); });
    });
    const command = installer.downloadAsset('acme/a');
    const delivered = vi.fn();
    const stop = await installer.onDownloadProgress(delivered);
    const payload: DownloadProgressPayload = {
      task_id: 'acme/a', attempt_id: attempt, state: 'downloading',
      downloaded_bytes: 8, total_bytes: 0, speed_bytes_per_sec: 1,
    };
    transport({ event: 'yezi://download-progress', id: 1, payload });
    expect(delivered).toHaveBeenCalledExactlyOnceWith(payload);
    stop();
    transport({ event: 'yezi://download-progress', id: 2, payload });
    expect(delivered).toHaveBeenCalledTimes(1);
    finish(); await command;
  });

  it('安装确认仅另传单项凭据，自动选择器与目录不变', async () => {
    const approval = 'a'.repeat(64);
    await installer.installApp('acme/a', { customInstallDir: '/target', allowUnverified: false, mode: 'update' });
    await installer.installApp('acme/a', { customInstallDir: '/target', allowUnverified: true, mode: 'update', approval });
    const args = { appId: 'acme/a', assetName: null, customInstallDir: '/target', mode: 'update', attemptId: expect.any(Number) };
    expect(captured[0].args.attemptId).not.toBe(captured[1].args.attemptId);
    expect(captured).toEqual([
      { cmd: 'install_app', args: { ...args, allowUnverified: false, approval: null } },
      { cmd: 'install_app', args: { ...args, allowUnverified: true, approval } },
    ]);
  });

  it('retains one structured package reason through the actual install client', async () => {
    const dto = {
      kind: 'package_command', stage: 'system_handoff', operation: 'update',
      reason_code: 'authorization_or_start', tool: 'dpkg', exit_code: 127,
      diagnostic: 'system refused authorization to start the package tool',
      message: 'dpkg (exit 127): system refused authorization to start the package tool',
    };
    vi.mocked(clientModule.tauriInvoke).mockRejectedValueOnce(dto);
    const error = await installer.installApp('acme/editor', { allowUnverified: false, mode: 'update' }).catch((e) => e);
    expect(error).toBeInstanceOf(Error);
    expect(installer.packageCommandReport(error)).toMatchObject(dto);
    expect(installer.installErrorMessage(error, 'Missing digest')).toBe(dto.message);
    expect(installer.cancellationStage(error)).toBeUndefined();
    expect(installer.readInstallApproval(error)).toBeUndefined();
  });

  it('extracts safe names and private approval metadata at the install IPC boundary', async () => {
    const token = 'a'.repeat(64);
    for (const assetFileName of ['selected-工具-x64.zip', 'unsafe/path.zip', 'bad\u202ename.zip', undefined]) {
      const field = assetFileName === undefined ? '' : `\ninstall-asset:${JSON.stringify(assetFileName)}`;
      const wire = `${installer.UNVERIFIED_ASSET_MARKER} ignored${field}\ninstall-approval:${token}`;
      vi.spyOn(clientModule, 'tauriInvoke').mockRejectedValueOnce(wire);
      const error = await installer.installApp('acme/a').catch((err: unknown) => err);
      expect(error).toBeInstanceOf(Error);
      expect(String(error)).not.toContain(token);
      expect(JSON.stringify(error)).not.toContain(token);
      expect(installer.installErrorMessage(error, 'No checksum')).toBe('No checksum');
      expect(String(error)).not.toContain(installer.UNVERIFIED_ASSET_MARKER);
      expect(installer.readInstallApproval(error)).toEqual(
        assetFileName === 'selected-工具-x64.zip' ? { assetFileName, token } : undefined,
      );
    }
  });

  it('分类/最新入库 allowedIds 原样透传（含空数组），省略时不带键；matched_ids 透出', async () => {
    vi.spyOn(clientModule, 'tauriInvoke').mockImplementation(async (cmd: string, args = {}) => {
      captured.push({ cmd, args: { ...(args as Record<string, unknown>) } });
      return { items: [], total: 0, has_more: false, matched_ids: ['a/b'] } as never;
    });
    const cat = await catalog.getCategoryApps('dev', 1, 20, ['a/b', 'c/d']);
    await catalog.getCategoryApps('dev', 1, 20, []);
    await catalog.getCategoryApps('dev', 1, 20);
    const latest = await catalog.getLatestCatalogApps(7, 1, 20, []);
    await catalog.getLatestCatalogApps(7, 1, 20);

    expect(captured.map((c) => c.args.allowedIds)).toEqual([
      ['a/b', 'c/d'],
      [],
      undefined,
      [],
      undefined,
    ]);
    expect('allowedIds' in captured[2].args).toBe(false);
    expect('allowedIds' in captured[4].args).toBe(false);
    expect(cat.matched_ids).toEqual(['a/b']);
    expect(latest.matched_ids).toEqual(['a/b']);
  });

  it('backup import preserves the command, JSON argument, and partial receipt', async () => {
    const json = JSON.stringify(fixture.backup);
    const invoke = vi.spyOn(clientModule, 'tauriInvoke').mockResolvedValue(fixture.partial_result);
    await expect(settings.importUserData(json)).resolves.toEqual(fixture.partial_result);
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith('import_user_data', { json });
  });

  function expectAllCamel() {
    expect(captured.length).toBeGreaterThan(0);
    for (const { cmd, args } of captured) {
      for (const key of Object.keys(args ?? {})) {
        expect(key, `${cmd} arg "${key}"`).toMatch(CAMEL);
        expect(key.includes('_'), `${cmd} arg "${key}"`).toBe(false);
      }
    }
  }

  it('catalog 包装器一律 camelCase', async () => {
    const swallow = async (p: Promise<unknown>): Promise<void> => {
      try {
        await p;
      } catch {
        // 参数已捕获，业务回退/抛错不影响命名断言
      }
    };
    await swallow(catalog.searchApps('q', 10, 0));
    await swallow(catalog.searchAppsOnline('q', 'sid-1', 1, 20, true));
    await swallow(catalog.enrichTrendRepos([{ owner: 'o', repo: 'r' }], true, 'daily'));
    await swallow(catalog.getAppDetails('o/r', true));
    await swallow(catalog.prepareReadme('# Readme', 'o', 'r', 'github.com', true));
    await swallow(
      catalog.getSimilarApps({
        appId: 'o/r',
        name: 'App',
        owner: 'o',
        category: 'dev',
        description: 'desc',
        descriptionEn: 'desc en',
        limit: 4,
      }),
    );
    await swallow(catalog.buildCollectionDeepLink({ title: 'A', note: '', appIds: ['o/r'] }));
    await swallow(catalog.resolveCollectionApps(['o/r']));
    await swallow(catalog.getCachedAppDetailsBatch(['o/r']));
    await swallow(catalog.getConfirmedIconsBatch(['o/r']));
    await swallow(catalog.getRepoCardsBatch(['o/r']));
    await swallow(catalog.getSearchListCache('q|1|20'));
    await swallow(catalog.saveSearchListCache('q|1|20', 'q', '{}', true));
    await swallow(catalog.getPlatformsLite('o/r', true));
    await swallow(catalog.getReadmeVariants('o/r'));
    await swallow(catalog.getReadmeVariants('o/r', true));
    await swallow(catalog.fetchOrCacheAssetUrl('https://example.com/x.png', 'o/r'));
    await swallow(catalog.getCategoryApps('dev', 1, 20));
    await swallow(catalog.getLatestCatalogApps(30, 1, 20));
    await swallow(catalog.getLatestCatalogApps({ minDays: 7, maxDays: 30 }, 1, 20));
    await swallow(catalog.getLatestCatalogApps({ recentReleases: true }, 1, 20));
    await swallow(catalog.getCategoryApps('dev', 1, 20, ['o/r']));
    await swallow(catalog.getLatestCatalogApps(30, 1, 20, []));
    await swallow(catalog.importMatchedApps([]));
    await swallow(catalog.recordSearchQuery('q'));
    await swallow(catalog.removeSearchQuery('q'));
    await swallow(catalog.recordAppView('o/r'));
    await swallow(catalog.dismissFeatured('dev', 'category', 'o/r'));
    await swallow(catalog.syncCatalog(true));
    await swallow(catalog.consumeStartupCatalogSynced());
    await swallow(catalog.getOrFetchIcon('o/r', 'https://example.com/x.png'));
    await swallow(catalog.cycleAppIcon('o/r'));
    await swallow(catalog.restoreOrFetchIconCycle('o/r'));
    await swallow(catalog.listCustomApps(true));
    await swallow(catalog.moveInToDraft({ id: 'o/r' } as never));
    await swallow(catalog.draftFromRepo('o/r'));
    await swallow(catalog.saveCustomApp({ id: 'o/r' } as never));
    await swallow(catalog.saveCustomApp({ id: 'o/r' } as never, { edit: 'version' }));
    await swallow(catalog.deleteCustomApp('o/r', 'version'));
    await swallow(catalog.markCustomSubmitted('o/r', 'https://example.com/pr'));
    await swallow(catalog.collectLocalApp('o/r'));
    await swallow(catalog.revertCollectedApp('o/r'));
    await swallow(catalog.withdrawSubmitted('o/r'));
    await swallow(catalog.getCustomAppPrUrl('o/r'));
    await swallow(catalog.getCustomAppPrPayload('o/r'));
    await swallow(catalog.getLicenseAllowlist());
    // 无参调用亦覆盖（空 args 无 key 即通过）
    await swallow(catalog.getSearchHistory());

    expectAllCamel();

    const byCmd = new Map(captured.map((c) => [c.cmd, c.args]));
    const collectCalls = captured.filter((c) => c.cmd === 'collect_local_app').map((c) => c.args);
    expect(byCmd.get('search_apps_online')).toMatchObject({
      searchId: 'sid-1',
      perPage: 20,
      forceRefresh: true,
    });
    expect(byCmd.get('enrich_trend_repos')).toMatchObject({ forceRefresh: true, board: 'daily' });
    expect(byCmd.get('get_platforms_lite')).toMatchObject({ forceRefresh: true });
    expect(byCmd.get('get_category_apps')).toMatchObject({ perPage: 20 });
    expect(byCmd.get('list_custom_apps')).toMatchObject({ includeArchived: true });
    expect(byCmd.get('mark_submitted')).toMatchObject({ prUrl: 'https://example.com/pr' });
    expect(byCmd.get('collect_local_app')).toMatchObject({ id: 'o/r' });
    expect(byCmd.get('resolve_collection_apps')).toEqual({ appIds: ['o/r'] });
    expect(byCmd.get('revert_collected_to_draft')).toMatchObject({ id: 'o/r' });
    expect(byCmd.get('withdraw_submitted')).toMatchObject({ id: 'o/r' });
    expect(collectCalls).toHaveLength(1);
    for (const args of collectCalls) {
      expect(args).toEqual({ id: 'o/r' });
    }
  });

  it('installer/social/settings 包装器一律 camelCase', async () => {
    const swallow = async (p: Promise<unknown>): Promise<void> => {
      try {
        await p;
      } catch {
        // 同上
      }
    };
    await swallow(installer.installApp('o/r', { assetName: 'a.zip', customInstallDir: '/tmp' }));
    await swallow(installer.downloadAsset('o/r', 'a.zip'));
    await swallow(installer.cancelDownload('o/r'));
    await swallow(installer.showFileInFolder('/tmp'));
    await swallow(installer.openFolder('/tmp'));
    await swallow(installer.uninstallApp('o/r', 'atlas', true));
    await swallow(installer.uninstallHistory(0, 20));
    await swallow(installer.rescanLeftovers('record'));
    await swallow(installer.previewFileConsent('o/r', 'bind_file'));
    await swallow(installer.previewAction('backup', 'restore'));
    await swallow(installer.previewUninstall('o/r'));
    await swallow(installer.applyAction('ticket'));
    await swallow(installer.revokeReview('ticket'));
    await swallow(installer.toolOptions('o/r'));
    await swallow(installer.launchTerminal('o/r', '/tmp'));
    await swallow(installer.previewInstallDir('o/r', 'shared', '/tmp',
      { name: 'tool.zip', kind: 'portable_zip', os: 'all' }));
    await swallow(installer.cleanLeftovers('token', [0]));
    await swallow(installer.openLeftoverDirectory('token', 0));
    await swallow(installer.unmanageApp('o/r'));
    await swallow(installer.launchApp('o/r'));
    await swallow(installer.probeAppVersion('o/r'));
    await swallow(installer.setAppVersion('o/r', '1.0.0'));
    await swallow(installer.checkForUpdates(true));
    await swallow(installer.setAppSkipVersion('o/r', 'v1'));
    await swallow(installer.setAppFrozen('o/r', true));
    await swallow(installer.setAppHidden('o/r', true));
    await swallow(installer.selectFolder('/tmp', 't'));
    await swallow(social.addFavorite('o/r'));
    await swallow(social.toggleFavorite('o/r'));
    await swallow(social.getDeveloperProfile('dev'));
    await swallow(social.listGithubStarred('user', 2, 20, true));
    await swallow(social.getStarredFeedCache('user'));
    await swallow(social.saveStarredFeedCache('user', 'user', '{}'));
    await swallow(social.watchApp('o/r'));
    await swallow(social.unwatchApp('o/r'));
    await swallow(social.getWatchNotifications());
    await swallow(social.checkWatchedUpdates(true));
    await swallow(social.dismissWatchNotification('o/r', 'v1'));
    await swallow(social.getDismissedWatchNotifications());
    await swallow(social.restoreWatchNotification('o/r'));
    await swallow(social.oauthDevicePoll('code'));
    await swallow(social.starApp('o/r'));
    await swallow(social.unstarApp('o/r'));
    await swallow(social.fetchStarredStatus('o/r'));
    await swallow(social.checkGithubFollowing('dev', true));
    await swallow(social.followGithubUser('dev', true));
    await swallow(social.unfollowGithubUser('dev', true));
    await swallow(settings.switchMirror('m'));
    await swallow(settings.testProxy('http://proxy'));
    await swallow(catalog.getTrendBoard('weekly', { language: 'rust', category: 'dev', forceRefresh: true }));
    await swallow(settings.getRuntimeConfig());
    await swallow(settings.saveSetting('k', 'v'));
    await swallow(settings.listCustomScanDirs());
    await swallow(settings.saveCustomScanDirs(['D:\\Tools'], []));
    await swallow(settings.handleDeepLink('yezi://x'));
    await swallow(settings.importUserData('{}'));
    await swallow(settings.exportBackupTo('backup.json'));
    await swallow(settings.uiPrefsGet('ui.filter.platforms'));
    await swallow(settings.uiPrefsSet('ui.filter.platforms', '[]', true));
    await swallow(settings.listHostQuotas());
    await swallow(catalog.validateCustomDraft({ ...fixture.backup.custom_apps[0].item, install_dirs: [], search_subdirs: [], publishers: [], identifiers: {} }, true));
    await swallow(settings.openUrl('https://example.com/'));

    expectAllCamel();
    expect(captured).toContainEqual({ cmd: 'add_favorite', args: { appId: 'o/r' } });
  });

  it('广场 5 个包装器请求键全部 camelCase，可选游标缺省时不带键', async () => {
    const swallow = async (p: Promise<unknown>): Promise<void> => {
      try {
        await p;
      } catch {
        // 参数已捕获，回包形状不影响命名断言
      }
    };
    await launchpad.getLaunchpadFeed(true);
    await launchpad.syncLaunchpadDiscussions(true);
    await swallow(launchpad.getLaunchpadDiscussion('o/r', 7));
    await swallow(launchpad.getLaunchpadDiscussion('o/r', 7, 'Y3Vy', true));
    await swallow(
      launchpad.addLaunchpadComment({
        discussionRepo: 'o/r',
        discussionNumber: 7,
        discussionId: 'D_1',
        body: 'hi',
        replyToId: 'DC_1',
      }),
    );
    await swallow(
      launchpad.toggleLaunchpadUpvote({
        discussionRepo: 'o/r',
        discussionNumber: 7,
        subjectId: 'D_1',
        currentlyUpvoted: false,
      }),
    );
    await swallow(
      launchpad.toggleLaunchpadCommentUpvote({
        discussionRepo: 'o/r',
        discussionNumber: 7,
        commentId: 'DC_1',
        currentlyUpvoted: true,
      }),
    );
    await swallow(
      launchpad.toggleLaunchpadReaction({
        discussionRepo: 'o/r',
        discussionNumber: 7,
        subjectId: 'DC_1',
        content: 'THUMBS_UP',
        currentlyReacted: false,
      }),
    );
    await swallow(launchpad.preflightLaunchpadSubmission('o/r'));
    await swallow(launchpad.preflightLaunchpadSubmission('o/r', 'https://example.com/icon.png'));

    const form = { ...issue.form, category: 'ops', launchTier: 'spotlight-14d' } as const;
    await swallow(launchpad.validateLaunchpadInvites(form.discordInviteUrl, form.qqGroupUrl));
    await swallow(launchpad.buildLaunchpadIssueUrl(issue.baseIssueUrl, form, {
      ok: issue.target.ok,
      canonical_id: issue.target.canonicalId,
      forge: issue.target.forge,
      expires_at: issue.target.expiresAt,
      forge_host: issue.target.forgeHost,
      owner: issue.target.owner,
      repo: issue.target.repo,
      resolved_icon_url: issue.target.resolvedIconUrl,
    }));

    expect(captured.map((c) => c.cmd)).toEqual([
      'get_launchpad_feed',
      'sync_launchpad_discussions',
      'get_launchpad_discussion',
      'get_launchpad_discussion',
      'add_launchpad_comment',
      'toggle_launchpad_upvote',
      'toggle_launchpad_comment_upvote',
      'toggle_launchpad_reaction',
      'preflight_launchpad_submission',
      'preflight_launchpad_submission',
      'validate_launchpad_invites',
      'build_launchpad_issue_url',
    ]);
    expect(captured[0].args).toEqual({ forceRefresh: true });
    expect(captured[1].args).toEqual({ forceRefresh: true });
    expect(captured[2].args).toEqual({ discussionRepo: 'o/r', discussionNumber: 7, forceRefresh: false });
    expect(captured[3].args).toMatchObject({ cursor: 'Y3Vy', forceRefresh: true });
    expect(captured[4].args).toMatchObject({ discussionId: 'D_1', body: 'hi', replyToId: 'DC_1' });
    expect(captured[5].args).toMatchObject({ subjectId: 'D_1', currentlyUpvoted: false });
    expect(captured[6].args).toEqual({ discussionRepo: 'o/r', discussionNumber: 7, commentId: 'DC_1', currentlyUpvoted: true });
    expect(captured[7].args).toEqual({
      discussionRepo: 'o/r',
      discussionNumber: 7,
      subjectId: 'DC_1',
      content: 'THUMBS_UP',
      currentlyReacted: false,
    });
    expect(captured[8].args).toEqual({ repoUrl: 'o/r' });
    expect(captured[9].args).toEqual({ repoUrl: 'o/r', customIconUrl: 'https://example.com/icon.png' });
    expect(captured[10].args).toEqual({ discordInviteUrl: form.discordInviteUrl, qqGroupUrl: form.qqGroupUrl });
    expect(captured[11].args).toEqual({ baseIssueUrl: issue.baseIssueUrl, form: issue.form, target: issue.target });
    expectAllCamel();
  });

  it('iconStore 预热经 catalog.getOrFetchIcon（无字面量 cmd 直调）', async () => {
    const fs = await import('node:fs');
    const path = await import('node:path');
    const { fileURLToPath } = await import('node:url');
    const here = path.dirname(fileURLToPath(import.meta.url));
    const text = fs.readFileSync(path.resolve(here, '../iconStore.ts'), 'utf8');
    expect(text).toContain('getOrFetchIcon');
    expect(text).not.toMatch(/tauriInvoke\s*<\s*string\s*>\s*\(\s*['"]get_or_fetch_icon['"]/);
  });
});
