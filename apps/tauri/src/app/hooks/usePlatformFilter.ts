/**
 * 设备平台过滤（`Bi-dimensional Filter` 的平台维）状态域：
 * 全局平台勾选（localStorage 持久化）、已确认 other 集与列表平台懒回填、搜索世代，
 * 以及各视图上报的侧栏平台分布槽位与侧栏最终计数决议。
 */
import { useMemo, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { ViewType } from '../../types';
import {
  PLATFORM_FILTER_STORAGE_KEY,
  PLATFORM_IDS,
  parseSelectedPlatforms,
  togglePlatformSet,
  type PlatformId,
} from '../../lib/platformFilter';
import type { PlatformCounts } from '../selectors';
import type { CatalogListsStore } from './useCatalogLists';
import { usePlatformBackfill } from './usePlatformBackfill';
import { createUiPreference, readLegacyPreference } from '../../services/uiPreferences';

const platformPreference = createUiPreference('ui.filter.platforms', PLATFORM_FILTER_STORAGE_KEY, () => {
  const raw = readLegacyPreference(PLATFORM_FILTER_STORAGE_KEY);
  try {
    if (raw !== null && Array.isArray(JSON.parse(raw))) return JSON.stringify([...parseSelectedPlatforms(raw)]);
  } catch { /* Invalid legacy values are not migrated. */ }
  return null;
});

/** 只统计自身内容的视图：未上报前侧栏沿用上次稳定计数，上报 null 即清槽（回落全库口径）。 */
const VIEW_SCOPED_PLATFORM_VIEWS: ReadonlySet<ViewType> = new Set<ViewType>([
  'trends',
  'launchpad',
  'latest',
  'pending',
  'installed',
  'favorites',
]);

type ViewPlatformCountSlots = Partial<Record<ViewType, PlatformCounts | null>>;
type ReportViewPlatformCounts = (view: ViewType, counts: PlatformCounts | null) => void;

/**
 * 视图级平台分布槽位：各视图按自身 view 键上报；分类大厅离开即清槽（再进停在大厅时回落全库）。
 */
export function useViewPlatformCountSlots(currentView: ViewType) {
  const [viewPlatformCounts, setSlots] = useState<ViewPlatformCountSlots>({});
  const reportViewPlatformCounts = useCallback<ReportViewPlatformCounts>((view, counts) => {
    setSlots((prev) => {
      if (counts === null) {
        if (VIEW_SCOPED_PLATFORM_VIEWS.has(view)) {
          if (!(view in prev)) return prev;
          const next = { ...prev };
          delete next[view];
          return next;
        }
        if (prev[view] === null) return prev;
        return { ...prev, [view]: null };
      }
      if (prev[view] === counts) return prev;
      return { ...prev, [view]: counts };
    });
  }, []);

  const prevViewRef = useRef(currentView);
  useLayoutEffect(() => {
    const left = prevViewRef.current;
    prevViewRef.current = currentView;
    if (left !== currentView && left === 'categories') {
      setSlots((prev) => {
        if (!('categories' in prev)) return prev;
        const next = { ...prev };
        delete next.categories;
        return next;
      });
    }
  }, [currentView]);

  return { viewPlatformCounts, reportViewPlatformCounts };
}

/**
 * 侧栏平台计数决议：当前视图上报值 >（全库作用域或显式回退 null 时：home 搜索态分布 > 全库分布）
 * > 上次稳定计数（异步视图首次上报前不闪空）。
 */
export function useSidebarPlatformCounts({
  currentView,
  viewPlatformCounts,
  searchCounts,
  catalogCounts,
}: {
  currentView: ViewType;
  viewPlatformCounts: ViewPlatformCountSlots;
  /** home 搜索态分布；非 home 搜索态为 null。 */
  searchCounts: PlatformCounts | null;
  /** 全库分布（侧栏默认口径）。 */
  catalogCounts: PlatformCounts;
}): PlatformCounts | undefined {
  const reported = viewPlatformCounts[currentView];
  const resolved: PlatformCounts | undefined =
    reported !== undefined
      ? reported ?? searchCounts ?? catalogCounts
      : VIEW_SCOPED_PLATFORM_VIEWS.has(currentView)
        ? undefined
        : searchCounts ?? catalogCounts;
  const lastStableRef = useRef<PlatformCounts | undefined>(undefined);
  if (resolved !== undefined) lastStableRef.current = resolved;
  return resolved ?? lastStableRef.current;
}

interface UsePlatformFilterParams {
  currentView: ViewType;
  catalogLists: Parameters<typeof usePlatformBackfill>[0]['catalogLists'] & Pick<CatalogListsStore, 'apps'>;
}

export function usePlatformFilter({ currentView, catalogLists }: UsePlatformFilterParams) {
  const [selectedPlatforms, setSelectedPlatforms] = useState<Set<PlatformId>>(
    () => parseSelectedPlatforms(platformPreference.read()),
  );
  const selectedRef = useRef(selectedPlatforms);
  const edited = useRef(false);
  useEffect(() => {
    let active = true;
    void platformPreference.hydrate().then(() => {
      if (active && !edited.current && platformPreference.isReady()) {
        const next = parseSelectedPlatforms(platformPreference.read());
        if ([...next].join(',') !== [...selectedRef.current].join(',')) {
          selectedRef.current = next;
          setSelectedPlatforms(next);
        }
      }
    });
    return () => { active = false; };
  }, []);
  const persistPlatforms = useCallback((next: Set<PlatformId>) => {
    edited.current = true;
    selectedRef.current = next;
    platformPreference.write(JSON.stringify([...next]));
    setSelectedPlatforms(next);
  }, []);
  const togglePlatform = useCallback((id: PlatformId) => {
    persistPlatforms(togglePlatformSet(selectedRef.current, id));
  }, [persistPlatforms]);
  const resetPlatformFilter = useCallback(() => {
    persistPlatforms(new Set<PlatformId>(PLATFORM_IDS));
  }, [persistPlatforms]);

  // 搜索世代：搜索链路每次发起自增，平台回填据此丢弃过期批次。
  const searchSeqRef = useRef(0);
  const { platformResolvedOtherIds, setPlatformResolvedOtherIds, confirmPlatformOtherIds, lazyBackfillPlatforms } = usePlatformBackfill({ catalogLists, searchSeqRef });

  const { viewPlatformCounts, reportViewPlatformCounts } = useViewPlatformCountSlots(currentView);

  return useMemo(() => ({
    selectedPlatforms,
    togglePlatform,
    resetPlatformFilter,
    searchSeqRef,
    platformResolvedOtherIds,
    setPlatformResolvedOtherIds,
    confirmPlatformOtherIds,
    lazyBackfillPlatforms,
    viewPlatformCounts,
    reportViewPlatformCounts,
  }), [
    selectedPlatforms, togglePlatform, resetPlatformFilter, searchSeqRef, platformResolvedOtherIds,
    setPlatformResolvedOtherIds, confirmPlatformOtherIds, lazyBackfillPlatforms, viewPlatformCounts,
    reportViewPlatformCounts,
  ]);
}
