import { isResolvedLocalAssetUrl } from '../../services/localAssetUrl';
import { useCallback, useEffect, useRef, useState } from 'react';
import type { AppDetail, AppDetailViewModel, AppSummary, ReadmeVariant } from '../../types';
import { tauriApi } from '../../services/api';
import { normalizeId } from '../../services/normalizeId';
import { admitIconCycleResult, admitIconHit, getBufferedIcon } from '../../services/iconStore';
import { clearReadmeVariantsCache } from '../../services/readmeVariantsCache';
import type { CatalogListsStore } from './useCatalogLists';
import { annotateIsCataloged, buildCatalogIdSet, prepareRecentViews, selectCatalogBase } from '../selectors';
import { DEFAULT_ICON_BG, DEFAULT_ICON_SENTINEL } from '../../styles/tokens';
import { arePlatformsEqual, buildAppRepoUrl, isAppCataloged, resolveExternalHomepageUrl } from '../../utils/appHelper';
import { findInSearchListCache, patchSearchListCacheRows } from '../../services/search/searchListCache';
import { hydrateRecentViewsMask, unmaskRecentViewApp } from '../../services/recentViewsMask';
import {
  healSummaryPlaceholders,
  isPlaceholderDescription,
  upsertRepoCardFromDetail,
} from '../../services/repoEnrichCache';

interface UseDetailCacheSyncParams {
  catalogLists: Pick<
    CatalogListsStore,
    | 'appsRef'
    | 'fullCatalogAppsRef'
    | 'onlineAppsRef'
    | 'recentsRef'
    | 'recentReads'
    | 'setRecentlyViewedApps'
    | 'patchAllLists'
    | 'patchIcons'
    | 'findById'
  >;
  selectedApp: AppDetailViewModel | null;
  setSelectedApp: React.Dispatch<React.SetStateAction<AppDetailViewModel | null>>;
  setPlatformResolvedOtherIds: React.Dispatch<React.SetStateAction<Set<string>>>;
  /** 本地收录合并行（含 source='local'/status，供详情 Header 黄标判定；不改排序/去重）。 */
  localApps?: readonly AppSummary[];
}

/** 过滤占位/空白简介，仅返回实质文本。 */
function pickRealDescription(v: unknown): string | undefined {
  if (typeof v !== 'string') return undefined;
  const t = v.trim();
  if (t === '' || isPlaceholderDescription(t)) return undefined;
  return v;
}

function nonBlankString(v: unknown): string | undefined {
  return typeof v === 'string' && v.trim() !== '' ? v : undefined;
}

/** 共享富卡池中该仓库的实质简介与主页（占位与空白不计）。 */
function readPooledText(
  ref: { id?: string; owner?: string; repo?: string },
  extraKeys: readonly string[],
): { description?: string; description_en?: string; homepage?: string } {
  const probe = healSummaryPlaceholders(
    { id: ref.id, owner: ref.owner, repo: ref.repo, description: '', description_en: '', homepage: '' },
    { extraKeys },
  );
  return {
    description: nonBlankString(probe.description),
    description_en: nonBlankString(probe.description_en),
    homepage: nonBlankString(probe.homepage),
  };
}

function isConcreteLicense(v: unknown): v is string {
  if (typeof v !== 'string') return false;
  const lower = v.trim().toLowerCase();
  return lower !== '' && lower !== '...' && lower !== 'unknown' && lower !== 'opensource';
}

function areReadmeVariantsEqual(
  a?: readonly ReadmeVariant[] | null,
  b?: readonly ReadmeVariant[] | null,
): boolean {
  const listA = a ?? [];
  const listB = b ?? [];
  if (listA.length !== listB.length) return false;
  for (let i = 0; i < listA.length; i += 1) {
    if (
      listA[i].lang !== listB[i].lang ||
      listA[i].path !== listB[i].path ||
      listA[i].markdown !== listB[i].markdown
    ) {
      return false;
    }
  }
  return true;
}

/** 选取收录库行：远端目录优先，本地收录在远端缺席时补位。 */
function findCuratedEntry(
  idClean: string,
  fullCatalogApps: readonly AppSummary[] | undefined,
  apps: readonly AppSummary[],
  localApps: readonly AppSummary[] | undefined,
): AppSummary | undefined {
  const matches = (a: AppSummary) => a.id.toLowerCase() === idClean;
  return fullCatalogApps?.find(matches) ?? apps.find(matches) ?? localApps?.find(matches);
}

export const DETAIL_CACHE_INVALIDATE_EVENT = 'yezi:detail-cache-invalidate';

/** 通知详情内存缓存按应用 ID 驱逐旧快照，防止检查更新或安装后弹窗仍展示过期版本。 */
export function invalidateDetailMemoryCache(ids: readonly string[], options?: { reload: boolean }): void {
  if (typeof window === 'undefined') return;
  const deduped = Array.from(new Set(ids.map((s) => s.trim()).filter(Boolean)));
  if (deduped.length === 0) return;
  window.dispatchEvent(new CustomEvent(DETAIL_CACHE_INVALIDATE_EVENT, { detail: { ids: deduped, ...options } }));
}

const DETAIL_SNAPSHOT_LIMIT = 48;
const DETAIL_ALIAS_LIMIT = 4;
const DETAIL_INFLIGHT_LIMIT = 48;

/** One full payload per canonical repo; bounded aliases back-reference only the key. */
class DetailMemoryCache {
  private entries = new Map<string, { detail: AppDetail; aliases: Set<string> }>();
  private aliases = new Map<string, string>();

  get size() { return this.entries.size; }

  private keyFor(id: string): string {
    const raw = id.trim().toLowerCase();
    const canonical = normalizeId(raw);
    if (this.entries.has(canonical)) return canonical;
    return this.aliases.get(raw) ?? canonical;
  }

  has(id: string) { return this.entries.has(this.keyFor(id)); }

  get(id: string): AppDetail | undefined {
    const key = this.keyFor(id);
    const entry = this.entries.get(key);
    if (!entry) return;
    this.entries.delete(key);
    this.entries.set(key, entry);
    return entry.detail;
  }

  set(id: string, detail: AppDetail) {
    const key = normalizeId(detail.id) || normalizeId(id);
    if (!key) return;
    const aliases = this.entries.get(key)?.aliases ?? new Set<string>();
    const rememberAlias = (value: string) => {
      const alias = value.trim().toLowerCase();
      if (!alias || normalizeId(alias) === key) return;
      aliases.delete(alias);
      aliases.add(alias);
      this.aliases.set(alias, key);
      if (aliases.size > DETAIL_ALIAS_LIMIT) {
        const oldest = aliases.values().next().value!;
        aliases.delete(oldest);
        if (this.aliases.get(oldest) === key) this.aliases.delete(oldest);
      }
    };
    rememberAlias(id);
    // Legacy github.com/owner/repo is local to GitHub; assigning bare GitHub
    // aliases to an external forge could shadow a different repository.
    if (!key.includes(':') && key.includes('/')) rememberAlias(`github.com/${key}`);
    this.entries.delete(key);
    this.entries.set(key, { detail, aliases });
    if (this.entries.size > DETAIL_SNAPSHOT_LIMIT) this.delete(this.entries.keys().next().value!);
  }

  delete(id: string) {
    const key = this.keyFor(id);
    const entry = this.entries.get(key);
    if (!entry) return;
    for (const alias of entry.aliases) {
      if (this.aliases.get(alias) === key) this.aliases.delete(alias);
    }
    this.entries.delete(key);
  }

  clear() {
    this.entries.clear();
    this.aliases.clear();
  }
}

/** 管理详情内存快照、后台 ETag 条件探查及卡片列表/趋势富卡同步。 */
export function useDetailCacheSync({
  catalogLists,
  selectedApp,
  setSelectedApp,
  setPlatformResolvedOtherIds,
  localApps,
}: UseDetailCacheSyncParams) {
  const {
    appsRef,
    fullCatalogAppsRef,
    onlineAppsRef,
    recentsRef,
    recentReads,
    setRecentlyViewedApps,
    patchAllLists,
    patchIcons,
    findById,
  } = catalogLists;
  const [appDetailMemoryCache] = useState(() => ({ current: new DetailMemoryCache() }));
  const activeDetailIdRef = useRef<string | null>(null);
  const detailReqSeqRef = useRef(0);
  const detailReqSeqByIdRef = useRef<Map<string, number>>(new Map());
  const readmeRefreshSeqRef = useRef(0);
  const selectedAppRef = useRef<AppDetailViewModel | null>(null);
  selectedAppRef.current = selectedApp;
  const localAppsRef = useRef<readonly AppSummary[] | undefined>(localApps);
  localAppsRef.current = localApps;

  // 收录库或 OAuth 登录态变更时清空详情内存快照，避免展示过期收录字段或登出/401 后残留私有仓库详情；
  // 发现新版本或安装/更新完成时按应用 ID 精准驱逐内存快照。
  useEffect(() => {
    if (typeof window === 'undefined') return;
    const clearCache = () => {
      appDetailMemoryCache.current.clear();
      clearReadmeVariantsCache();
    };
    const handleInvalidate = (evt: Event) => {
      const detail = (evt as CustomEvent<{ ids?: unknown }>).detail;
      if (!Array.isArray(detail?.ids)) return;
      for (const id of detail.ids) {
        if (typeof id === 'string' && id.trim()) {
          const cached = appDetailMemoryCache.current.get(id);
          appDetailMemoryCache.current.delete(id);
          clearReadmeVariantsCache(id);
          if (cached && normalizeId(cached.id) !== normalizeId(id)) clearReadmeVariantsCache(cached.id);
        }
      }
    };
    window.addEventListener('yezi:custom-apps-changed', clearCache);
    window.addEventListener('yezi:catalog-synced', clearCache);
    window.addEventListener('yezi:oauth-changed', clearCache);
    window.addEventListener(DETAIL_CACHE_INVALIDATE_EVENT, handleInvalidate);
    return () => {
      window.removeEventListener('yezi:custom-apps-changed', clearCache);
      window.removeEventListener('yezi:catalog-synced', clearCache);
      window.removeEventListener('yezi:oauth-changed', clearCache);
      window.removeEventListener(DETAIL_CACHE_INVALIDATE_EVENT, handleInvalidate);
    };
  }, [appDetailMemoryCache]);

  // 按当前目录与本地收录集合标注 `is_cataloged` 与本地标记
  const annotateEntry = useCallback(
    <T extends AppSummary>(row: T): T => {
      const baseCatalog = selectCatalogBase(fullCatalogAppsRef?.current, appsRef.current);
      return annotateIsCataloged(row, buildCatalogIdSet(baseCatalog), localApps);
    },
    [appsRef, fullCatalogAppsRef, localApps],
  );

  const loadRecentViews = useCallback(async () => {
    const seq = ++recentReads.started;
    try {
      const [recents] = await Promise.all([tauriApi.getRecentlyViewedApps(), hydrateRecentViewsMask()]);
      if (seq < recentReads.applied) return;
      const rows = prepareRecentViews(recents, fullCatalogAppsRef?.current, appsRef.current, localAppsRef.current);
      recentReads.applied = seq;
      setRecentlyViewedApps(rows);
    } catch {
      // 忽略错误
    }
  }, [setRecentlyViewedApps, appsRef, fullCatalogAppsRef, recentReads]);

  // 同步详情快照缓存与各卡片列表（字段无变化时保留原引用，避免全网格重渲染）
  const patchDetailMemoryAndLists = useCallback((
    idClean: string,
    rawDetail: AppDetail,
    isBackgroundSilent = false,
    readmeRefreshSeq?: number,
  ) => {
    const detail = annotateEntry(rawDetail);
    // 用共享富卡池非占位简介兜底，避免占位文案进入内存快照
    const pooled = readPooledText(detail, [idClean]);
    const enrichDesc = pooled.description;
    const enrichDescEn = pooled.description_en;
    const detailDescIsPlaceholder = isPlaceholderDescription(detail.description);
    const detailDescEnIsPlaceholder =
      typeof detail.description_en === 'string' && isPlaceholderDescription(detail.description_en);

    // 内存快照存治愈值：占位即用富卡非占位兜底，无富卡即存 ''（渲染侧走现有空逻辑，不存占位文案）。
    const detailForCache: AppDetail =
      detailDescIsPlaceholder || detailDescEnIsPlaceholder
        ? {
            ...detail,
            description: detailDescIsPlaceholder ? (enrichDesc ?? '') : detail.description,
            description_en: detailDescEnIsPlaceholder ? (enrichDescEn ?? '') : detail.description_en,
          }
        : detail;
    const prevMem = appDetailMemoryCache.current.get(idClean);
    const isSelectedTarget =
      activeDetailIdRef.current?.toLowerCase() === detail.id.toLowerCase() ||
      activeDetailIdRef.current?.toLowerCase() === idClean;
    const prevSelectedForTarget =
      isSelectedTarget &&
      selectedAppRef.current &&
      (selectedAppRef.current.id.toLowerCase() === detail.id.toLowerCase() ||
        selectedAppRef.current.id.toLowerCase() === idClean)
        ? selectedAppRef.current
        : undefined;
    const prevSnapshot = prevSelectedForTarget ?? prevMem;
    const prevSnapshotLoading =
      prevSnapshot && 'isLoading' in prevSnapshot ? Boolean(prevSnapshot.isLoading) : false;
    const hasNoIncomingVariants = !detail.readme_variants || detail.readme_variants.length === 0;
    const readmeOrVersionChanged = Boolean(
      prevSnapshot &&
        !prevSnapshotLoading &&
        (prevSnapshot.readme_markdown !== detail.readme_markdown ||
          !areReadmeVariantsEqual(prevSnapshot.readme_variants, detail.readme_variants) ||
          prevSnapshot.latest_version !== detail.latest_version),
    );
    if (
      !detail.is_stale &&
      (readmeRefreshSeq !== undefined || readmeOrVersionChanged) &&
      hasNoIncomingVariants
    ) {
      clearReadmeVariantsCache(idClean);
      if (detail.id.toLowerCase() !== idClean) {
        clearReadmeVariantsCache(detail.id);
      }
    }
    const effectiveReadmeRefreshSeq =
      readmeRefreshSeq !== undefined
        ? readmeRefreshSeq
        : isBackgroundSilent &&
            !detail.is_stale &&
            prevSelectedForTarget &&
            !prevSelectedForTarget.isLoading &&
            prevSelectedForTarget.readme_markdown !== '' &&
            hasNoIncomingVariants &&
            (prevSelectedForTarget.readme_markdown !== detail.readme_markdown ||
              prevSelectedForTarget.latest_version !== detail.latest_version)
          ? ++readmeRefreshSeqRef.current
          : undefined;

    appDetailMemoryCache.current.set(idClean, detailForCache);

    if (isSelectedTarget) {
      setSelectedApp((prev) => {
        let nextDesc = detail.description;
        let nextDescEn = detail.description_en;
        if (detailDescIsPlaceholder) {
          nextDesc = enrichDesc ?? pickRealDescription(prev?.description) ?? '';
        }
        if (detailDescEnIsPlaceholder) {
          nextDescEn = enrichDescEn ?? pickRealDescription(prev?.description_en) ?? '';
        }
        // 详情无主页时保留首帧已展示的主页（来自列表行/富卡，后端未必可见），避免入口闪现后消失
        const nextHomepage = nonBlankString(detail.homepage) ?? nonBlankString(prev?.homepage) ?? detail.homepage ?? null;
        const nextRefreshSeq = effectiveReadmeRefreshSeq ?? prev?.readmeRefreshSeq;
        const healed: AppDetailViewModel = {
          ...detail,
          description: nextDesc,
          description_en: nextDescEn,
          homepage: nextHomepage,
          isLoading: false,
          isRefreshing: false,
          ...(nextRefreshSeq !== undefined ? { readmeRefreshSeq: nextRefreshSeq } : null),
        };
        if (!prev) return healed;
        if (
          !isBackgroundSilent ||
          prev.name !== detail.name ||
          prev.latest_version !== detail.latest_version ||
          JSON.stringify(prev.release) !== JSON.stringify(detail.release) ||
          JSON.stringify(prev.release_target) !== JSON.stringify(detail.release_target) ||
          prev.releases.length !== detail.releases.length ||
          prev.stars !== detail.stars ||
          prev.license !== detail.license ||
          prev.category !== detail.category ||
          prev.icon !== detail.icon ||
          prev.description !== nextDesc ||
          (prev.description_en ?? undefined) !== (nextDescEn ?? undefined) ||
          (prev.homepage ?? null) !== nextHomepage ||
          !arePlatformsEqual(prev.platforms, detail.platforms) ||
          prev.readme_markdown !== detail.readme_markdown ||
          !areReadmeVariantsEqual(prev.readme_variants, detail.readme_variants) ||
          prev.changelog !== detail.changelog ||
          (prev.is_stale ?? false) !== (detail.is_stale ?? false) ||
          detailDescIsPlaceholder ||
          detailDescEnIsPlaceholder
        ) {
          return healed;
        }
        return prev;
      });
    }

    const rawDetailIcon = typeof detail.icon === 'string' ? detail.icon.trim() : '';
    // data: URL 仅用于即时展示，不写回列表或持久化缓存
    const patchedIcon =
      rawDetailIcon !== '' && !isResolvedLocalAssetUrl(rawDetailIcon) ? rawDetailIcon : undefined;
    // stale 离线详情不具权威性，不触发平台确认或治愈
    const isStaleDetail = Boolean(detail.is_stale);
    const detailPlatforms = !isStaleDetail && detail.platforms && detail.platforms.length > 0 ? detail.platforms : undefined;

    // 非 stale 详情合入共享富卡池，并经 subscribeRepoCardHeals 扇出至趋势镜像等订阅方
    const heal = isStaleDetail
      ? null
      : upsertRepoCardFromDetail(detail, { prevLookup: findById, aliases: [idClean] });

    const patchSummary = (app: AppSummary): AppSummary => {
      const isTarget =
        app.id.toLowerCase() === idClean ||
        (detail.id && app.id.toLowerCase() === detail.id.toLowerCase());
      if (!isTarget || (isStaleDetail && app.source === 'local')) return app;
      const version = isStaleDetail ? app.latest_version : detail.latest_version;
      const date = isStaleDetail ? app.released_at : detail.release ? detail.release.date ?? undefined : detail.released_at;
      const nextIcon = patchedIcon ? patchedIcon : app.icon;
      const platforms = detailPlatforms ?? (app.is_stale || !isAppCataloged(app) ? heal?.summary.platforms : undefined);
      const nextPlatforms = platforms && !arePlatformsEqual(app.platforms, platforms) ? platforms : app.platforms;
      // 占位简介优先用富卡非占位值替换，否则保留列表现有值
      const nextDescription = isPlaceholderDescription(detail.description)
        ? (enrichDesc ?? app.description)
        : detail.description;
      const nextDescriptionEnRaw = detail.description_en;
      const nextDescriptionEn =
        typeof nextDescriptionEnRaw === 'string' && isPlaceholderDescription(nextDescriptionEnRaw)
          ? (enrichDescEn ?? app.description_en)
          : nextDescriptionEnRaw;
      // 详情无主页时保留列表行已有主页，供下次内存命中治愈首帧
      const nextHomepage = nonBlankString(detail.homepage) ?? app.homepage;
      // 未收录(false) 恒写透，已收录(true) 仅纠正已有显式位以减少目录行重绘；本地行同步 source/status
      const nextCataloged = (detail as unknown as { is_cataloged?: unknown }).is_cataloged;
      const rowCataloged = (app as unknown as { is_cataloged?: unknown }).is_cataloged;
      const shouldSyncCataloged =
        typeof nextCataloged === 'boolean' &&
        (nextCataloged === false || typeof rowCataloged === 'boolean') &&
        rowCataloged !== nextCataloged;
      const detailSource = (detail as unknown as { source?: unknown }).source;
      const detailStatus = (detail as unknown as { status?: unknown }).status;
      const rowSource = (app as unknown as { source?: unknown }).source;
      const shouldSyncLocal =
        detailSource === 'local' &&
        rowSource !== 'local' &&
        rowSource !== 'custom' &&
        app.is_verified !== true;
      const wantStatus = typeof detailStatus === 'string' && detailStatus ? detailStatus : 'collected';
      if (
        app.stars === detail.stars &&
        app.forks === detail.forks &&
        app.latest_version === version && app.released_at === date &&
        app.icon === nextIcon &&
        app.platforms === nextPlatforms &&
        app.description === nextDescription &&
        (app.description_en ?? undefined) === (nextDescriptionEn ?? undefined) &&
        app.license === detail.license &&
        app.category === detail.category &&
        app.category_name === detail.category_name &&
        app.is_verified === detail.is_verified &&
        (app.homepage ?? null) === (nextHomepage ?? null) &&
        app.name === detail.name &&
        !shouldSyncCataloged &&
        !shouldSyncLocal
      ) {
        return app;
      }
      return {
        ...app,
        stars: detail.stars,
        forks: detail.forks,
        latest_version: version, released_at: date,
        icon: nextIcon,
        platforms: nextPlatforms,
        description: nextDescription,
        description_en: nextDescriptionEn,
        license: detail.license,
        category: detail.category,
        category_name: detail.category_name,
        is_verified: detail.is_verified,
        homepage: nextHomepage,
        name: detail.name,
        ...(shouldSyncCataloged ? { is_cataloged: nextCataloged } : null),
        ...(shouldSyncLocal ? { source: 'local', status: wantStatus, is_cataloged: true } : null),
      };
    };

    const patchList = (prev: AppSummary[]): AppSummary[] => {
      let changed = false;
      const next = prev.map((app) => {
        const patched = patchSummary(app);
        if (patched !== app) changed = true;
        return patched;
      });
      return changed ? next : prev;
    };
    // 图标写口唯一经店内 `admitIconHit`（经 catalogLists.patchIcons 写透全部列表 + 文件预热 + M1 缓冲）。
    patchAllLists(patchList);
    // 搜索列表 M1 缓存全字段写透：翻页/重搜回访时立即呈现详情更新后的最新数据
    patchSearchListCacheRows(patchList);
    const resolvedConcrete = Boolean(detailPlatforms || (heal?.platforms && heal.platforms.length > 0));
    const resolvedConfirmedEmpty = !isStaleDetail && !resolvedConcrete;
    // 详情已取回仍为空（非 stale）：记为已确认 other，徽标/统计/过滤一次落定
    if (resolvedConfirmedEmpty) {
      const keys = new Set<string>([idClean, detail.id.toLowerCase()]);
      setPlatformResolvedOtherIds((prev) => {
        let changed = false;
        const next = new Set(prev);
        for (const k of keys) {
          if (!next.has(k)) {
            next.add(k);
            changed = true;
          }
        }
        return changed ? next : prev;
      });
    }
    // 详情或池内已有真实平台：解除已确认 other
    if (resolvedConcrete) {
      const healKeys = new Set<string>([idClean, detail.id.toLowerCase(), ...(heal?.keys ?? [])]);
      setPlatformResolvedOtherIds((prev) => {
        if (![...healKeys].some((k) => prev.has(k))) return prev;
        const next = new Set(prev);
        for (const k of healKeys) next.delete(k);
        return next;
      });
    }

    if (patchedIcon) {
      admitIconHit({ id: idClean, icon: patchedIcon, patch: patchIcons });
    } else {
      // 已有缓冲图标或列表远端实图时跳过重复 IPC（详情 Header 会自行触发轮换加载）
      const bufferedHit = getBufferedIcon(idClean);
      if (typeof bufferedHit === 'string' && bufferedHit.trim() !== '') {
        return;
      }
      const cardIcon = findById(idClean)?.icon;
      if (
        typeof cardIcon === 'string' &&
        (cardIcon.trim().startsWith('http://') || cardIcon.trim().startsWith('https://'))
      ) {
        return;
      }
      // 列表回填仅使用可持久化的远端 URL 与 L5 徽标，data: 即时态由详情 Header 自行展示
      void tauriApi
        .restoreOrFetchIconCycle(idClean)
        .then((cycle) => {
          admitIconCycleResult(idClean, cycle, { patch: patchIcons });
        })
        .catch(() => {
          // 取不到轮换图标则保持占位，不阻塞
        });
    }
  }, [annotateEntry, appDetailMemoryCache, findById, patchAllLists, patchIcons, setPlatformResolvedOtherIds, setSelectedApp]);

  // 打开应用详情弹窗（命中内存快照时零延迟展示并后台条件探查）
  const handleOpenDetail = useCallback(async (id: string, forceRefresh = false, recordView = true) => {
    const idClean = id.trim().toLowerCase();
    activeDetailIdRef.current = id;
    const reqSeq = ++detailReqSeqRef.current;
    const requestKey = normalizeId(idClean);
    const inflight = detailReqSeqByIdRef.current;
    inflight.delete(requestKey);
    inflight.set(requestKey, reqSeq);
    if (inflight.size > DETAIL_INFLIGHT_LIMIT) inflight.delete(inflight.keys().next().value!);
    const isCurrent = () => inflight.get(requestKey) === reqSeq;
    const finish = () => { if (isCurrent()) inflight.delete(requestKey); };

    const curatedCatalogHit = findCuratedEntry(
      idClean, fullCatalogAppsRef?.current, appsRef.current, localAppsRef.current,
    );
    if (!forceRefresh) {
      const cached = appDetailMemoryCache.current.get(idClean);
      const releaseChanged = cached && curatedCatalogHit?.source === 'local' &&
        (cached.released_at !== curatedCatalogHit.released_at ||
          (curatedCatalogHit.released_at && cached.latest_version !== curatedCatalogHit.latest_version));
      if (releaseChanged) appDetailMemoryCache.current.delete(idClean);
      if (cached && !releaseChanged) {
        // 缓存简介/主页仍为占位或空白时，以共享富卡池实质值先行治愈
        let cachedForShow = healSummaryPlaceholders(cached, { extraKeys: [idClean] });
        // 收录库行优先；未收录再回退在线/最近/搜缓存
        const catalogHit =
          curatedCatalogHit ??
          onlineAppsRef.current.find((a) => a.id.toLowerCase() === idClean) ??
          recentsRef.current.find((a) => a.id.toLowerCase() === idClean) ??
          findInSearchListCache(idClean);
        if (curatedCatalogHit && nonBlankString(curatedCatalogHit.name) && cachedForShow.name !== curatedCatalogHit.name) {
          cachedForShow = { ...cachedForShow, name: curatedCatalogHit.name };
        }
        if (
          catalogHit?.description &&
          catalogHit.description.trim() !== '' &&
          !isPlaceholderDescription(catalogHit.description) &&
          cachedForShow.description !== catalogHit.description
        ) {
          cachedForShow = { ...cachedForShow, description: catalogHit.description };
        }
        if (
          catalogHit?.description_en &&
          catalogHit.description_en.trim() !== '' &&
          !isPlaceholderDescription(catalogHit.description_en) &&
          cachedForShow.description_en !== catalogHit.description_en
        ) {
          cachedForShow = { ...cachedForShow, description_en: catalogHit.description_en };
        }
        const curatedExternalHomepage = curatedCatalogHit
          ? resolveExternalHomepageUrl(curatedCatalogHit.homepage, buildAppRepoUrl(curatedCatalogHit))
          : null;
        if (curatedExternalHomepage && cachedForShow.homepage !== curatedExternalHomepage) {
          cachedForShow = { ...cachedForShow, homepage: curatedExternalHomepage };
        } else {
          const catalogHomepage = nonBlankString(catalogHit?.homepage);
          if (!nonBlankString(cachedForShow.homepage) && catalogHomepage) {
            cachedForShow = { ...cachedForShow, homepage: catalogHomepage };
          }
        }
        if (catalogHit?.icon && catalogHit.icon.trim() !== '' && cachedForShow.icon !== catalogHit.icon) {
          cachedForShow = { ...cachedForShow, icon: catalogHit.icon };
        }
        if (catalogHit?.icon_bg && catalogHit.icon_bg.trim() !== '' && cachedForShow.icon_bg !== catalogHit.icon_bg) {
          cachedForShow = { ...cachedForShow, icon_bg: catalogHit.icon_bg };
        }
        if (catalogHit?.category && cachedForShow.category !== catalogHit.category) {
          cachedForShow = {
            ...cachedForShow,
            category: catalogHit.category,
            category_name: catalogHit.category_name ?? cachedForShow.category_name,
          };
        }
        if (curatedCatalogHit && isConcreteLicense(curatedCatalogHit.license) && cachedForShow.license !== curatedCatalogHit.license) {
          cachedForShow = { ...cachedForShow, license: curatedCatalogHit.license };
        }
        if (curatedCatalogHit) {
          if (cachedForShow.is_verified !== curatedCatalogHit.is_verified) {
            cachedForShow = { ...cachedForShow, is_verified: curatedCatalogHit.is_verified };
          }
          if (curatedCatalogHit.added_at !== undefined && cachedForShow.added_at !== curatedCatalogHit.added_at) {
            cachedForShow = { ...cachedForShow, added_at: curatedCatalogHit.added_at };
          }
          if (!cachedForShow.release && cachedForShow.latest_version === curatedCatalogHit.latest_version && cachedForShow.released_at !== curatedCatalogHit.released_at) {
            cachedForShow = { ...cachedForShow, released_at: curatedCatalogHit.released_at };
          }
        }
        if (
          curatedCatalogHit?.platforms &&
          curatedCatalogHit.platforms.length > 0 &&
          !arePlatformsEqual(cachedForShow.platforms, curatedCatalogHit.platforms)
        ) {
          cachedForShow = { ...cachedForShow, platforms: [...curatedCatalogHit.platforms] };
        }
        appDetailMemoryCache.current.set(idClean, cachedForShow);

        // 先以 0ms 瞬间展示内存快照，避免骨架屏闪烁
        // 内存快照按当前目录重标注收录位（目录后到即纠正旧快照缺位，fail-closed）。
        setSelectedApp({
          ...annotateEntry(cachedForShow),
          isLoading: false,
          isRefreshing: false,
          loadError: undefined,
        });
        // recordAppView 本地写保留（DB/local）；后台 ETag 条件探查自动跟进（缓存优先，命中 short-circuit）。
        if (recordView) {
          unmaskRecentViewApp(id);
          tauriApi.recordAppView(id).then(loadRecentViews).catch(() => {});
        }

        // 后台静默发起 ETag 条件探查：版本未变（304）后端毫秒级短路，版本变化则静默平滑更新
        tauriApi.getAppDetails(id, false).then((updatedDetail) => {
          if (!isCurrent()) return;
          patchDetailMemoryAndLists(idClean, updatedDetail, true);
        }).catch(() => {
          // 静默忽略后台探查异常，保留已展示的快照
        }).finally(finish);
        return;
      }
    } else {
      // 强制刷新：清理内存快照与 README 变体缓存中的旧引用，确保直接穿透（即使中途切走/关闭弹窗）
      const cached = appDetailMemoryCache.current.get(idClean);
      appDetailMemoryCache.current.delete(idClean);
      clearReadmeVariantsCache(idClean);
      if (cached && normalizeId(cached.id) !== normalizeId(idClean)) clearReadmeVariantsCache(cached.id);
      const selectedSnapshot = selectedAppRef.current;
      if (selectedSnapshot?.owner && selectedSnapshot.repo && normalizeId(selectedSnapshot.id) === requestKey) {
        clearReadmeVariantsCache(`${selectedSnapshot.owner}/${selectedSnapshot.repo}`.toLowerCase());
      }
    }

    // 内存未命中或强制刷新：先用现有卡片或富卡快照即时渲染初始态，再请求完整详情
    const existing =
      curatedCatalogHit ||
      onlineAppsRef.current.find((a) => a.id.toLowerCase() === idClean) ||
      recentsRef.current.find((a) => a.id.toLowerCase() === idClean) ||
      findInSearchListCache(idClean);

    // 取共享富卡池非占位简介与主页作为 loading 阶段的初始值
    const initialPooled = readPooledText(existing ?? { id: idClean }, [idClean]);
    const enrichInitialDesc = initialPooled.description;
    const enrichInitialDescEn = initialPooled.description_en;
    const enrichInitialHomepage = initialPooled.homepage;

    const selectedSnapshot = selectedAppRef.current;
    const initialDetail: AppDetailViewModel = selectedSnapshot && selectedSnapshot.id.toLowerCase() === idClean && forceRefresh
      ? { ...selectedSnapshot, isLoading: false, isRefreshing: true, loadError: undefined }
      : existing
      ? {
          id: existing.id,
          name: existing.name,
          description_en: pickRealDescription(existing.description_en) ?? enrichInitialDescEn ?? '',
          owner: existing.owner,
          repo: existing.repo,
          icon: existing.icon,
          icon_bg: existing.icon_bg,
          description: pickRealDescription(existing.description) ?? enrichInitialDesc ?? '',
          stars: existing.stars,
          forks: existing.forks,
          license: existing.license,
          latest_version: existing.latest_version,
          changelog: '',
          is_verified: existing.is_verified,
          readme_markdown: '',
          releases: [],
          category: existing.category,
          category_name: existing.category_name,
          forge: existing.forge,
          forge_host: existing.forge_host,
          homepage: nonBlankString(existing.homepage) ?? enrichInitialHomepage ?? null,
          platforms: existing.platforms,
          added_at: existing.added_at,
          released_at: existing.released_at,
          isLoading: true,
          isRefreshing: forceRefresh,
        }
      : {
          id,
          name: id,
          owner: id.includes('/') ? id.split('/')[0] : '',
          repo: id.includes('/') ? id.split('/')[1] : id,
          icon: DEFAULT_ICON_SENTINEL,
          icon_bg: DEFAULT_ICON_BG,
          description: enrichInitialDesc ?? '正在获取应用元数据...',
          description_en: enrichInitialDescEn,
          stars: 0,
          forks: 0,
          license: '...',
          latest_version: '...',
          changelog: '',
          is_verified: false,
          readme_markdown: '',
          releases: [],
          category: 'system',
          category_name: '应用',
          forge: 'github',
          forge_host: 'github.com',
          homepage: enrichInitialHomepage ?? null,
          platforms: [],
          isLoading: true,
          isRefreshing: forceRefresh,
        };

    // 即时打开弹窗并落盘浏览记录；recents 列表刷新延后至详情拉取之后，避免被占位快照覆盖
    setSelectedApp(
      annotateEntry(initialDetail),
    );
    if (recordView) unmaskRecentViewApp(id);
    const recorded = recordView ? tauriApi.recordAppView(id).catch(() => {}) : undefined;

    try {
      const fullDetail = await tauriApi.getAppDetails(id, forceRefresh);
      if (!isCurrent()) return;
      patchDetailMemoryAndLists(
        idClean,
        fullDetail,
        false,
        forceRefresh && !fullDetail.is_stale ? ++readmeRefreshSeqRef.current : undefined,
      );
    } catch (e) {
      if (!isCurrent() || reqSeq !== detailReqSeqRef.current) return;
      if (activeDetailIdRef.current === id) {
        setSelectedApp((prev) =>
          prev
            ? { ...prev, isLoading: false, isRefreshing: false, loadError: String(e) }
            : null
        );
      }
    } finally {
      finish();
    }
    await recorded;
    if (recordView && reqSeq === detailReqSeqRef.current) await loadRecentViews();
  }, [annotateEntry, appDetailMemoryCache, appsRef, loadRecentViews, onlineAppsRef, recentsRef, setSelectedApp, patchDetailMemoryAndLists]);

  useEffect(() => {
    let scheduled = false;
    let disposed = false;
    const reload = () => {
      if (scheduled) return;
      const active = activeDetailIdRef.current;
      const loading = active && detailReqSeqByIdRef.current.has(normalizeId(active));
      detailReqSeqByIdRef.current.clear();
      scheduled = true;
      const seq = detailReqSeqRef.current;
      queueMicrotask(() => {
        scheduled = false;
        const current = selectedAppRef.current;
        if (disposed || seq !== detailReqSeqRef.current || !active || active !== activeDetailIdRef.current) return;
        // 切换应用和同步可能发生在同一次渲染前，此时 selectedApp 仍指向上一个应用。
        if (loading || current?.release || current?.isLoading) void handleOpenDetail(active, false, false);
      });
    };
    const onReleaseChanged = (event: Event) => {
      const detail = (event as CustomEvent<{ ids?: string[]; reload?: boolean }>).detail;
      const current = selectedAppRef.current;
      if (detail?.reload && current && activeDetailIdRef.current && normalizeId(activeDetailIdRef.current) === normalizeId(current.id)
        && detail.ids?.some(id => normalizeId(id) === normalizeId(current.id))) {
        void handleOpenDetail(current.id, true, false);
      }
    };
    window.addEventListener(DETAIL_CACHE_INVALIDATE_EVENT, onReleaseChanged);
    window.addEventListener('yezi:catalog-synced', reload);
    window.addEventListener('yezi:custom-apps-changed', reload);
    return () => {
      disposed = true;
      window.removeEventListener(DETAIL_CACHE_INVALIDATE_EVENT, onReleaseChanged);
      window.removeEventListener('yezi:catalog-synced', reload);
      window.removeEventListener('yezi:custom-apps-changed', reload);
    };
  }, [handleOpenDetail]);

  return {
    appDetailMemoryCache,
    activeDetailIdRef,
    loadRecentViews,
    patchDetailMemoryAndLists,
    handleOpenDetail,
  };
}
