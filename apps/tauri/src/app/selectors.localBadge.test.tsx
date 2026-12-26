/** 测试本地收录徽标在 selectors 全链路中的标注与蓝标优先行为。 */
import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, render } from '@testing-library/react';
import {
  annotateEnrichMirrorCataloged,
  annotateIsCataloged,
  annotateLocalSource,
  annotateOnlineCataloged,
  buildCatalogIdSet,
  hasIdAliasMatch,
  isCollectedStatus,
  isLocalLibraryStatus,
  mergeLocalLookups,
  resolveBareRowLocalBadgeVariant,
  restampLocalMarks,
  rowAliasKeys,
  selectMergedCatalogApps,
} from './selectors';
import { resolveVerifiedBadgeVariant } from '../components/VerifiedBadge';
import { AppCard } from '../components/AppCard';
import type { AppSummary } from '../types';

afterEach(() => cleanup());

function app(id: string, extra: Partial<AppSummary> = {}): AppSummary {
  return {
    id,
    name: id,
    owner: id.split('/')[0] ?? 'o',
    repo: id.split('/')[1] ?? 'r',
    icon: '',
    icon_bg: '',
    description: 'd',
    stars: 0,
    forks: 0,
    license: 'MIT',
    latest_version: 'v1',
    category: 'dev',
    category_name: 'dev',
    is_verified: false,
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: ['windows'],
    ...extra,
  } as AppSummary;
}

describe('本地橘黄 selectors 搬运', () => {
  it('annotateIsCataloged：命中本地且未验证即叠加 local（蓝优先不动）', () => {
    const catalogIds = buildCatalogIdSet([app('o/remote')]);
    const local = [{ ...app('o/local'), source: 'local', status: 'collected' } as AppSummary];
    const row = app('o/local');
    const out = annotateIsCataloged(row, catalogIds, local);
    expect(out.is_cataloged).toBe(true);
    expect((out as { source?: unknown }).source).toBe('local');
    expect((out as { status?: unknown }).status).toBe('collected');
    expect(resolveVerifiedBadgeVariant(out as never)).toBe('local');
    // 原对象不改写
    expect((row as { source?: unknown }).source).toBeUndefined();
  });

  it('蓝标优先：自身已验证不叠加本地', () => {
    const catalogIds = buildCatalogIdSet([app('o/remote')]);
    const local = [{ ...app('o/a'), source: 'local', status: 'collected' } as AppSummary];
    const row = app('o/a', { is_verified: true });
    const out = annotateIsCataloged(row, catalogIds, local);
    expect((out as { source?: unknown }).source).toBeUndefined();
    expect(resolveVerifiedBadgeVariant(out as never)).toBe('verified');
  });

  it('custom 草稿行不被本地覆盖', () => {
    const catalogIds = new Set<string>();
    const local = [{ ...app('o/a'), source: 'local', status: 'collected' } as AppSummary];
    const row = { ...app('o/a'), source: 'custom' } as AppSummary;
    const out = annotateIsCataloged(row, catalogIds, local);
    expect((out as { source?: unknown }).source).toBe('custom');
  });

  it('annotateOnlineCataloged：目录数组自带本地行即 inferred 叠加', () => {
    const remote = [app('o/remote', { is_verified: true })];
    const localRow = { ...app('o/local'), source: 'local', status: 'collected' } as AppSummary;
    const merged = selectMergedCatalogApps(remote, [{ item: { id: 'o/local', owner: 'o', repo: 'local', platforms: ['windows'] }, status: 'collected', archived: false } as never], true);
    // merged 应含本地且远端优先（远程在前）
    expect(merged[0]?.id).toBe('o/remote');
    expect(merged.some((m) => (m as { source?: unknown }).source === 'local')).toBe(true);
    const online = [app('o/local'), app('o/other')];
    const out = annotateOnlineCataloged(online, [...merged, localRow]);
    const hit = out.find((r) => r.id === 'o/local')!;
    expect((hit as { source?: unknown }).source).toBe('local');
    expect(resolveVerifiedBadgeVariant(hit as never)).toBe('local');
    const miss = out.find((r) => r.id === 'o/other')!;
    expect((miss as { source?: unknown }).source).toBeUndefined();
    expect(miss.is_cataloged).toBe(false);
  });

  it('annotateEnrichMirrorCataloged：同 id 叠加 local（key 与 id 双通道）', () => {
    const catalog = [app('o/remote')];
    const local = [{ ...app('acme/atlas'), source: 'local', status: 'local_collected' } as AppSummary];
    const mirror = {
      'acme/atlas': app('acme/atlas'),
      'other/app': app('other/app'),
    };
    const out = annotateEnrichMirrorCataloged(mirror, catalog, local);
    expect((out['acme/atlas'] as { source?: unknown }).source).toBe('local');
    expect(resolveVerifiedBadgeVariant(out['acme/atlas'] as never)).toBe('local');
    expect((out['other/app'] as { source?: unknown }).source).toBeUndefined();
  });

  it('AppCard 在线段同形行：source=local 即显橘黄 local 徽标（复用 verified-badge-local）', () => {
    const row = {
      ...app('o/local'),
      source: 'local',
      status: 'collected',
      is_cataloged: true,
    } as AppSummary;
    const { container } = render(
      <AppCard
        app={row}
        isInstalled={false}
        isManaged={false}
        platformLoading={false}
        onOpenDetail={() => {}}
        onQuickInstall={() => {}}
      />,
    );
    expect(container.querySelector('.verified-badge-local')).toBeTruthy();
    // 蓝优先：verified 行仍蓝，不显黄
    const { container: blue } = render(
      <AppCard
        app={app('o/remote', { is_verified: true })}
        isInstalled={false}
        isManaged={false}
        platformLoading={false}
        onOpenDetail={() => {}}
        onQuickInstall={() => {}}
      />,
    );
    expect(blue.querySelector('.verified-badge-local')).toBeNull();
    expect(blue.querySelector('.verified-badge')).toBeTruthy();
  });
});

describe('冷启黄标补标（首刷 null→就绪 + id 归一）', () => {
  it('首刷 custom 空即无标，收录就绪后远端同仓行叠黄（不改排序，蓝优先不动）', () => {
    const remote = [
      app('openchamber/openchamber', { owner: 'openchamber', repo: 'openchamber' }),
      app('openchamber/cc-switch', { owner: 'openchamber', repo: 'cc-switch' }),
    ];
    // 首刷：customApps null→[]，合并即原数组透传，无标
    const first = selectMergedCatalogApps(remote, [], true);
    expect(first).toBe(remote);
    expect(first.some((m) => (m as { source?: unknown }).source === 'local')).toBe(false);
    // 就绪：openchamber 与 cc-switch 均已在远端目录中，原地叠加本地收录标记
    const collected = [
      { ...app('openchamber/openchamber', { owner: 'openchamber', repo: 'openchamber' }), source: 'local', status: 'collected' } as AppSummary,
      { ...app('openchamber/cc-switch', { owner: 'openchamber', repo: 'cc-switch' }), source: 'local', status: 'collected' } as AppSummary,
    ];
    const merged = selectMergedCatalogApps(remote, collected, true);
    // 顺序不动：远端在前，补位在后（cc-switch 远端已存在则原位叠标，无新增）
    expect(merged.map((m) => m.id)).toEqual(['openchamber/openchamber', 'openchamber/cc-switch']);
    const open = merged.find((r) => r.id === 'openchamber/openchamber')!;
    expect((open as { source?: unknown }).source).toBe('local');
    expect(resolveVerifiedBadgeVariant(open as never)).toBe('local');
    const cc = merged.find((r) => r.id === 'openchamber/cc-switch')!;
    expect((cc as { source?: unknown }).source).toBe('local');
  });

  it('大小写/owner-repo 归一：远端大写 + 本地小写仍命中', () => {
    const catalogIds = buildCatalogIdSet([app('o/remote')]);
    const local = [
      { ...app('OpenChamber/OpenChamber', { owner: 'OpenChamber', repo: 'OpenChamber' }), source: 'local', status: 'collected' } as AppSummary,
    ];
    const row = app('openchamber/openchamber', { owner: 'openchamber', repo: 'openchamber' });
    const out = annotateIsCataloged(row, catalogIds, local);
    expect((out as { source?: unknown }).source).toBe('local');
    expect(resolveVerifiedBadgeVariant(out as never)).toBe('local');
  });

  it('前后缀漂移：github.com 前缀 id 与 owner/repo 短 id 互命中', () => {
    expect(rowAliasKeys({ id: 'github.com/openchamber/openchamber', owner: 'openchamber', repo: 'openchamber' })).toContain(
      'openchamber/openchamber',
    );
    const catalogIds = buildCatalogIdSet([app('o/remote')]);
    const local = [
      { ...app('openchamber/openchamber'), source: 'local', status: 'collected' } as AppSummary,
    ];
    const row = app('github.com/openchamber/openchamber', { owner: 'openchamber', repo: 'openchamber' });
    const out = annotateIsCataloged(row, catalogIds, local);
    expect((out as { source?: unknown }).source).toBe('local');
  });

  it('已验证远端同仓不叠黄（蓝优先），显式 lookup 经 mergeLocalLookups 复用', () => {
    const remote = [app('o/a', { is_verified: true })];
    const collected = [{ ...app('o/a'), source: 'local', status: 'collected' } as AppSummary];
    const merged = selectMergedCatalogApps(remote, collected, true);
    expect((merged[0] as { source?: unknown }).source).toBeUndefined();
    expect(resolveVerifiedBadgeVariant(merged[0] as never)).toBe('verified');
    // 在线段：目录无本地行时显式 collected 仍命中（远端已存在同仓场景）
    const online = [app('o/a')];
    const out = annotateOnlineCataloged(online, remote, collected);
    // 未验证在线行应叠黄
    expect((out[0] as { source?: unknown }).source).toBe('local');
    // mergeLocalLookups 复用：显式 + 推断合并，不改排序
    const lookup = mergeLocalLookups([], collected);
    expect(Array.isArray(lookup)).toBe(true);
  });
});

describe('裸行本地徽标与后端预盖章透传', () => {
  it('resolveBareRowLocalBadgeVariant：命中本地即 local，未命中/已验证即 null', () => {
    const local = [
      { ...app('acme/atlas'), source: 'local', status: 'collected', is_cataloged: true } as AppSummary,
    ];
    expect(
      resolveBareRowLocalBadgeVariant({ id: 'acme/atlas', owner: 'acme', repo: 'atlas' }, local),
    ).toBe('local');
    // 大小写/owner-repo 漂移仍命中
    expect(
      resolveBareRowLocalBadgeVariant({ id: 'ACME/Atlas', owner: 'ACME', repo: 'Atlas' }, local),
    ).toBe('local');
    expect(
      resolveBareRowLocalBadgeVariant({ id: 'other/app', owner: 'other', repo: 'app' }, local),
    ).toBeNull();
    // 蓝优先：已验证行不返回橘黄
    expect(
      resolveBareRowLocalBadgeVariant(
        { id: 'acme/atlas', owner: 'acme', repo: 'atlas', is_verified: true },
        local,
      ),
    ).toBeNull();
  });

  it('annotateLocalSource：未命中原引用透传，命中补 source/status 且幂等', () => {
    const local = [
      { ...app('acme/atlas'), source: 'local', status: 'collected', is_cataloged: true } as AppSummary,
    ];
    const miss = app('other/app');
    expect(annotateLocalSource(miss, local)).toBe(miss);

    const hit = app('acme/atlas');
    const marked = annotateLocalSource(hit, local);
    expect(marked.source).toBe('local');
    expect(marked.status).toBe('collected');
    expect(marked.is_cataloged).toBe(true);
    // 幂等：已标记行原引用返回
    expect(annotateLocalSource(marked, local)).toBe(marked);
    // 蓝优先：已验证行不叠加
    const verified = app('acme/atlas', { is_verified: true });
    expect(annotateLocalSource(verified, local)).toBe(verified);
  });

  it('陈旧本地标注（本地收录已退回）：is_cataloged/source/status 一并纠正', () => {
    // 后端旧投影或缓存行残留 source=local，当前目录已无本地收录：黄标不得继续。
    const stale = {
      ...app('o/gone'),
      source: 'local',
      status: 'collected',
      is_cataloged: true,
    } as AppSummary;
    const out = annotateIsCataloged(stale, new Set<string>(), []);
    expect(out.is_cataloged).toBe(false);
    expect(out.source).toBeUndefined();
    expect(out.status).toBeUndefined();
    expect(resolveVerifiedBadgeVariant(out as never)).toBeNull();
    // 远端目录仍收录时改回 remote 并保留已收录语义。
    const remoteOut = annotateIsCataloged(stale, buildCatalogIdSet([app('o/gone')]), []);
    expect(remoteOut.is_cataloged).toBe(true);
    expect(remoteOut.source).toBe('remote');
    expect(remoteOut.status).toBeUndefined();
  });

  it('后端已盖章行（source/status/is_cataloged 齐备）经标注原引用透传', () => {
    const stamped = {
      ...app('o/local'),
      source: 'local',
      status: 'collected',
      is_cataloged: true,
    } as AppSummary;
    const out = annotateIsCataloged(stamped, new Set<string>(), [stamped]);
    expect(out).toBe(stamped);
    // 合并视图同样不改写已盖章行引用
    const merged = selectMergedCatalogApps([app('o/remote')], [stamped], true);
    expect(merged.find((r) => r.id === 'o/local')).toBe(stamped);
  });
});

describe('库内成员（提交 Issue 不退出本地库）', () => {
  it('isLocalLibraryStatus：collected 系与 submitted 在库，draft 不在库；门禁口径不扩大', () => {
    expect(isLocalLibraryStatus('collected')).toBe(true);
    expect(isLocalLibraryStatus('local_collected')).toBe(true);
    expect(isLocalLibraryStatus('submitted')).toBe(true);
    expect(isLocalLibraryStatus('draft')).toBe(false);
    expect(isLocalLibraryStatus(undefined)).toBe(false);
    // 可提 Issue / 可退回的门禁口径不算 submitted
    expect(isCollectedStatus('submitted')).toBe(false);
  });

  it('submitted 进入合并目录并显黄（提交后仍可搜可装）', () => {
    const merged = selectMergedCatalogApps(
      [],
      [
        {
          item: { id: 'o/sub', owner: 'o', repo: 'sub', platforms: ['windows'] },
          status: 'submitted',
          archived: false,
        } as never,
      ],
      true,
    );
    expect(merged).toHaveLength(1);
    expect(merged[0]?.source).toBe('local');
    expect(merged[0]?.status).toBe('submitted');
    expect(resolveVerifiedBadgeVariant(merged[0] as never)).toBe('local');
  });

  it('submitted 命中在线行即叠黄；draft 仍不叠', () => {
    const local = [{ ...app('o/sub'), source: 'local', status: 'submitted' } as AppSummary];
    const hit = annotateIsCataloged(app('o/sub'), new Set<string>(), local);
    expect(hit.source).toBe('local');
    expect(hit.status).toBe('submitted');
    expect(resolveVerifiedBadgeVariant(hit as never)).toBe('local');
    const draftOnly = [{ ...app('o/draft'), source: 'custom', status: 'draft' } as AppSummary];
    const draftOut = annotateIsCataloged(app('o/draft'), new Set<string>(), draftOnly);
    expect(draftOut.source).toBeUndefined();
    expect(resolveVerifiedBadgeVariant(draftOut as never)).toBeNull();
  });

  it('归档行仍不参与合并（权威交还远端）', () => {
    const merged = selectMergedCatalogApps(
      [],
      [
        {
          item: { id: 'o/gone', owner: 'o', repo: 'gone', platforms: ['windows'] },
          status: 'submitted',
          archived: true,
        } as never,
      ],
      true,
    );
    expect(merged).toHaveLength(0);
  });

  it('搜索态按词过滤：不相关的本地收录行不追加，匹配的行正常命中', () => {
    const custom = [
      {
        item: { id: 'pingdotgg/t3code', name: 't3code', owner: 'pingdotgg', repo: 't3code', description: '一站式协同调度', platforms: ['windows'] },
        status: 'collected',
        archived: false,
      } as never,
      {
        item: { id: 'yetone/magpie', name: 'magpie', owner: 'yetone', repo: 'magpie', description: '智能体', platforms: ['windows'] },
        status: 'collected',
        archived: false,
      } as never,
    ];

    // 搜索 "xxxx"（本地远端均未命中）：不相关的 custom 行不应被盲目追加
    const miss = selectMergedCatalogApps([], custom, true, 'xxxx');
    expect(miss).toHaveLength(0);

    // 搜索 "t3"：匹配到 t3code，magpie 被过滤
    const hit = selectMergedCatalogApps([], custom, true, 't3');
    expect(hit).toHaveLength(1);
    expect(hit[0]?.id).toBe('pingdotgg/t3code');

    // 搜索 "智能体"：匹配到 description
    const hitDesc = selectMergedCatalogApps([], custom, true, '智能体');
    expect(hitDesc).toHaveLength(1);
    expect(hitDesc[0]?.id).toBe('yetone/magpie');

    // 非搜索态（空词或 undefined）：全量本地收录行正常追加
    const browse = selectMergedCatalogApps([], custom, true, '');
    expect(browse).toHaveLength(2);
  });
});

describe('历史行重标（最近浏览去黄成对）', () => {
  it('空集合（最后一条收录退回/删除）清陈旧黄标；undefined 未加载原样透传', () => {
    const stale = {
      ...app('o/gone'),
      source: 'local',
      status: 'collected',
      is_cataloged: true,
    } as AppSummary;
    const rows = [stale, app('o/plain')];
    const cleared = restampLocalMarks(rows, new Set<string>(), []);
    expect(cleared[0]?.source).toBeUndefined();
    expect(cleared[0]?.status).toBeUndefined();
    expect(cleared[0]?.is_cataloged).toBe(false);
    expect(resolveVerifiedBadgeVariant(cleared[0] as never)).toBeNull();
    // 未知（customApps 未加载）不误清后端/缓存盖章
    expect(restampLocalMarks(rows, new Set<string>(), undefined)).toBe(rows);
  });

  it('命中收录补黄；已标记行原引用透传（无变化不触发多余渲染）', () => {
    const local = [{ ...app('o/kept'), source: 'local', status: 'collected' } as AppSummary];
    const marked = restampLocalMarks([app('o/kept')], new Set<string>(), local);
    expect(marked[0]?.source).toBe('local');
    expect(resolveVerifiedBadgeVariant(marked[0] as never)).toBe('local');
    expect(restampLocalMarks(marked, new Set<string>(), local)).toBe(marked);
  });

  it('非 GitHub Forge canonical id 不与同名 GitHub owner/repo 发生跨源碰撞', () => {
    expect(rowAliasKeys({ id: 'codeberg:foo/bar', owner: 'foo', repo: 'bar', forge: 'codeberg' })).toEqual([
      'codeberg:foo/bar',
    ]);
    expect(rowAliasKeys({ id: 'gitea:git.example.com/foo/bar', owner: 'foo', repo: 'bar', forge: 'gitea' })).toEqual([
      'gitea:git.example.com/foo/bar',
    ]);

    const catalogIds = buildCatalogIdSet([app('foo/bar')]);
    const repo = { owner: 'foo', repo: 'bar', forge: 'github' };
    expect(hasIdAliasMatch({ ...repo, id: 'github:github.com:8443/foo/bar' }, catalogIds)).toBe(false);
    expect(hasIdAliasMatch({ ...repo, id: 'gh:foo/bar' }, catalogIds)).toBe(true);
    const codebergRow = {
      ...app('codeberg:foo/bar', { owner: 'foo', repo: 'bar' }),
      forge: 'codeberg',
    } as AppSummary;
    const out = annotateIsCataloged(codebergRow, catalogIds, []);
    expect(out.is_cataloged).toBe(false);
    expect(hasIdAliasMatch(codebergRow, catalogIds)).toBe(false);
  });
});
