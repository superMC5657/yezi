/** 趋势榜单详情补丁订阅（`subscribeRepoCardHeals`）与会话生命周期测试。 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  clearTrendEnrichCache,
  clearTrendsCache,
  createTrendBoardSession,
  putTrendEnrichMemory,
} from '../trends';
import { snapshotSettledRepoCards, upsertRepoCardFromDetail } from '../repoEnrichCache';
import { CMD, tauriApi } from '../api';
import * as clientModule from '../api/client';
import type { AppDetail, AppSummary } from '../../types';
import { makeEnrichedApp, makeTrendRepo } from '../../views/test-utils/trendFixture';

const REAL_DESC = 'A fast in-browser Markdown reserve editor';
const REAL_DESC_EN = 'A fast in-browser Markdown editor';
const PLACEHOLDER_DESC = 'GitHub 社区开源项目';
const PLACEHOLDER_DESC_EN = 'No description available';
const FALLBACK_BG = 'linear-gradient(135deg, #475569, #334155)';

function detailFrom(overrides: Partial<AppSummary> & { id: string }, extra: Partial<AppDetail> = {}): AppDetail {
  return {
    ...makeEnrichedApp(overrides),
    changelog: '',
    readme_markdown: '',
    releases: [],
    ...extra,
  } as AppDetail;
}

function startSessionWithRepos(
  initialEnrichedApps: Record<string, ReturnType<typeof makeEnrichedApp>>,
  repoIds: string[],
) {
  const session = createTrendBoardSession({ initialEnrichedApps });
  session.start();
  session.syncBoard({
    trendResult: {
      repos: repoIds.map((id) => makeTrendRepo({ id })),
      status: 'ok',
      stale: false,
    },
    activeBoard: 'weekly',
  });
  return session;
}

describe('详情补丁占位守卫', () => {
  afterEach(() => {
    clearTrendEnrichCache();
  });

  it('占位简介不覆盖镜像实值，其余实质变更照常覆盖', () => {
    const prev = {
      'acme/atlas': makeEnrichedApp({
        id: 'acme/atlas',
        description: REAL_DESC,
        description_en: REAL_DESC_EN,
        stars: 100,
      }),
    };
    const session = startSessionWithRepos(prev, ['acme/atlas']);
    try {
      upsertRepoCardFromDetail(
        detailFrom({
          id: 'acme/atlas',
          description: PLACEHOLDER_DESC,
          description_en: PLACEHOLDER_DESC_EN,
          stars: 200,
        }),
      );
      const next = session.getSnapshot().enrichedApps;
      expect(next).not.toBe(prev);
      expect(next['acme/atlas']?.description).toBe(REAL_DESC);
      expect(next['acme/atlas']?.description_en).toBe(REAL_DESC_EN);
      expect(next['acme/atlas']?.stars).toBe(200);
    } finally {
      session.dispose();
    }
  });

  it('真实简介正常覆盖', () => {
    const prev = {
      'acme/atlas': makeEnrichedApp({ id: 'acme/atlas', description: REAL_DESC }),
    };
    const session = startSessionWithRepos(prev, ['acme/atlas']);
    try {
      upsertRepoCardFromDetail(detailFrom({ id: 'acme/atlas', description: 'A brand new real description' }));
      expect(session.getSnapshot().enrichedApps['acme/atlas']?.description).toBe(
        'A brand new real description',
      );
    } finally {
      session.dispose();
    }
  });
});

describe('详情补丁别名与跨榜隔离', () => {
  afterEach(() => {
    clearTrendEnrichCache();
  });

  it('镜像键缺席时经行 id 别名命中并补丁', () => {
    const prev = {
      'legacy-key': makeEnrichedApp({ id: 'acme/atlas', stars: 100 }),
    };
    const session = startSessionWithRepos(prev, ['acme/atlas']);
    try {
      upsertRepoCardFromDetail(detailFrom({ id: 'acme/atlas', stars: 300 }));
      expect(session.getSnapshot().enrichedApps['legacy-key']?.stars).toBe(300);
    } finally {
      session.dispose();
    }
  });

  it('镜像与别名均未命中且不属本榜时保持原引用不变', () => {
    const prev = {
      'other/app': makeEnrichedApp({ id: 'other/app', stars: 100 }),
    };
    const session = startSessionWithRepos(prev, ['other/app']);
    try {
      const before = session.getSnapshot().enrichedApps;
      upsertRepoCardFromDetail(detailFrom({ id: 'acme/atlas', stars: 300 }));
      expect(session.getSnapshot().enrichedApps).toBe(before);
    } finally {
      session.dispose();
    }
  });

  it('stale 详情不写富卡池也不扇出', () => {
    const prev = { 'acme/atlas': makeEnrichedApp({ id: 'acme/atlas', stars: 100 }) };
    const session = startSessionWithRepos(prev, ['acme/atlas']);
    try {
      const before = session.getSnapshot().enrichedApps;
      expect(upsertRepoCardFromDetail(detailFrom({ id: 'acme/atlas', stars: 999 }, { is_stale: true }))).toBeNull();
      expect(session.getSnapshot().enrichedApps).toBe(before);
      expect(snapshotSettledRepoCards()).not.toHaveProperty('acme/atlas');
    } finally {
      session.dispose();
    }
  });
});

describe('详情补丁平台落定与预 enrich 行合成', () => {
  afterEach(() => {
    clearTrendEnrichCache();
  });

  it('空平台镜像行补齐详情平台', () => {
    const prev = { 'acme/atlas': makeEnrichedApp({ id: 'acme/atlas', platforms: [] }) };
    const session = startSessionWithRepos(prev, ['acme/atlas']);
    try {
      upsertRepoCardFromDetail(detailFrom({ id: 'acme/atlas', platforms: ['linux'] }));
      expect(session.getSnapshot().enrichedApps['acme/atlas']?.platforms).toEqual(['linux']);
      expect(snapshotSettledRepoCards()['acme/atlas']?.platforms).toEqual(['linux']);
    } finally {
      session.dispose();
    }
  });

  it('空平台详情确认 Other 同步至榜单镜像、随后具平台移除，且已有具平台行不被回退确认', () => {
    const session = startSessionWithRepos(
      { 'acme/solid': makeEnrichedApp({ id: 'acme/solid', platforms: ['windows'] }) },
      ['acme/atlas', 'acme/solid'],
    );
    try {
      upsertRepoCardFromDetail(detailFrom({ id: 'acme/atlas', platforms: [] }));
      expect(session.getSnapshot().confirmedOtherIds.has('acme/atlas')).toBe(true);

      upsertRepoCardFromDetail(detailFrom({ id: 'acme/atlas', platforms: ['linux'] }));
      expect(session.getSnapshot().confirmedOtherIds.has('acme/atlas')).toBe(false);
      expect(session.getSnapshot().enrichedApps['acme/atlas']?.platforms).toEqual(['linux']);

      upsertRepoCardFromDetail(detailFrom({ id: 'acme/solid', platforms: [] }));
      expect(session.getSnapshot().confirmedOtherIds.has('acme/solid')).toBe(false);
      expect(session.getSnapshot().enrichedApps['acme/solid']?.platforms).toEqual(['windows']);
    } finally {
      session.dispose();
    }
  });

  it('合成行剥图标通道与占位简介，平台取详情实值', () => {
    const session = startSessionWithRepos({}, ['acme/atlas']);
    try {
      upsertRepoCardFromDetail(
        detailFrom({
          id: 'acme/atlas',
          name: 'atlas',
          icon: 'https://cdn.example/icon.png',
          icon_bg: 'linear-gradient(red, blue)',
          description: PLACEHOLDER_DESC,
          description_en: PLACEHOLDER_DESC_EN,
          stars: 42,
          platforms: ['windows', 'macos'],
        }),
      );
      const row = session.getSnapshot().enrichedApps['acme/atlas'];
      expect(row).toBeDefined();
      expect(row?.name).toBe('atlas');
      expect(row?.stars).toBe(42);
      expect(row?.icon).toBe('');
      expect(row?.icon_bg).toBe(FALLBACK_BG);
      expect(row?.description).toBe('');
      expect(row?.description_en).toBe('');
      expect(row?.platforms).toEqual(['windows', 'macos']);
    } finally {
      session.dispose();
    }
  });
});

describe('createTrendBoardSession 生命周期与会话隔离', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    clearTrendsCache();
    clearTrendEnrichCache();
  });

  it('dispose() 后再次 start() 可对同一 trendResult 重跑回填与 enrich（StrictMode 安全）', async () => {
    const repoAtlas = makeTrendRepo({ id: 'acme/atlas', stars: 120 });
    const repoBeacon = makeTrendRepo({ id: 'acme/beacon', stars: 90 });
    const trendResult = { status: 'ok' as const, repos: [repoAtlas, repoBeacon], stale: false };
    const bareAtlas = makeEnrichedApp({ id: 'acme/atlas', icon: '', platforms: ['windows'] });
    const fullBeacon = makeEnrichedApp({
      id: 'acme/beacon',
      icon: 'https://cdn.example/beacon.png',
      platforms: ['linux'],
    });
    // SWR 含空图标行 `acme/atlas`（触发 DB 回填）；`acme/beacon` 未命中缓存（触发 enrich）。
    putTrendEnrichMemory({ 'acme/atlas': bareAtlas });

    const confirmSpy = vi
      .spyOn(tauriApi, 'getConfirmedIconsBatch')
      .mockResolvedValue([null]);
    const enrichSpy = vi
      .spyOn(tauriApi, 'enrichTrendRepos')
      .mockResolvedValue([fullBeacon]);

    const session = createTrendBoardSession();
    try {
      session.start();
      session.syncBoard({ trendResult, activeBoard: 'weekly' });
      session.syncEnrichment({
        trendResult,
        activeBoard: 'weekly',
        displayItems: [
          { type: 'uncataloged', repo: repoAtlas },
          { type: 'uncataloged', repo: repoBeacon },
        ],
        boardReady: true,
        consumeForceEnrich: () => false,
      });

      // StrictMode unmount 触发 dispose() 取消在飞任务后，remount 再次 start() 必须重跑同一 trendResult。
      session.dispose();
      confirmSpy.mockResolvedValueOnce(['https://cdn.example/atlas.png']);
      enrichSpy.mockResolvedValueOnce([fullBeacon]);

      session.start();
      session.syncBoard({ trendResult, activeBoard: 'weekly' });
      session.syncEnrichment({
        trendResult,
        activeBoard: 'weekly',
        displayItems: [
          { type: 'uncataloged', repo: repoAtlas },
          { type: 'uncataloged', repo: repoBeacon },
        ],
        boardReady: true,
        consumeForceEnrich: () => false,
      });

      await vi.waitFor(() => {
        expect(session.getSnapshot().enrichedApps['acme/atlas']?.icon).toBe(
          'https://cdn.example/atlas.png',
        );
        expect(session.getSnapshot().enrichedApps['acme/beacon']?.icon).toBe(
          'https://cdn.example/beacon.png',
        );
      });
      // 首轮在等待批量水合时即被 dispose 取消，不发出 enrich / 确认图标请求；重挂后完整重跑一轮。
      expect(enrichSpy).toHaveBeenCalledTimes(1);
      expect(enrichSpy).toHaveBeenCalledWith(
        [{ owner: 'acme', repo: 'beacon' }],
        false,
        'weekly',
      );
      expect(confirmSpy).toHaveBeenCalledTimes(1);
    } finally {
      session.dispose();
    }
  });

  it('会话生命周期不触碰无关后台写盘：dispose、图标与平台变更仅更新镜像', async () => {
    vi.spyOn(clientModule, 'isTauri', 'get').mockReturnValue(true);
    const invokeCalls: string[] = [];
    vi.spyOn(clientModule, 'tauriInvoke').mockImplementation(async (cmd) => {
      invokeCalls.push(cmd);
      if (cmd === CMD.getRepoCardsBatch) return [];
      return undefined;
    });
    const repoA = makeTrendRepo({ id: 'acme/alpha', stars: 10 });
    const session = createTrendBoardSession({
      initialEnrichedApps: {
        'acme/alpha': makeEnrichedApp({ id: 'acme/alpha', platforms: [] }),
      },
    });
    session.start();
    const trendResult = { status: 'ok' as const, repos: [repoA], stale: false };
    session.syncBoard({ trendResult, activeBoard: 'daily' });
    session.syncLiteVerify({
      trendResult,
      rawItems: [{ type: 'uncataloged', repo: repoA }],
      activeBoard: 'daily',
      globalConfirmed: new Set<string>(),
      fetchBatch: async ids => ids.map(id => ({ id, input_ids: [id], outcome: 'known', result: { id, platforms: ['windows'] } })),
    });
    await vi.waitFor(() => {
      expect(session.getSnapshot().enrichedApps['acme/alpha']?.platforms).toEqual(['windows']);
    });
    session.dispose();
    await new Promise((r) => setTimeout(r, 20));
    expect(
      invokeCalls.filter((c) => c !== CMD.getRepoCardsBatch && c !== CMD.getConfirmedIconsBatch),
    ).toEqual([]);
  });
});
