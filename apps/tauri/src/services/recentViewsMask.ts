import type { AppSummary } from '../types';
import { createUiPreference, readLegacyPreference } from './uiPreferences';
import { isTauri } from './api/client';

const RECENT_VIEWS_MASK_KEY = 'yezi_recent_views_mask';

interface RecentViewsMaskState {
  clearedAtSec: number;
  /** 遮罩生效期间在前端被重新点开的应用及其毫秒时间戳（用于 30s DB 防抖窗口内立即重现并置顶）。 */
  reopenedAt: Record<string, number>;
}

const EMPTY_MASK: RecentViewsMaskState = { clearedAtSec: 0, reopenedAt: {} };

function normalizeAppId(id: string): string {
  return id.trim().toLowerCase();
}

function parseRecentViewsMask(raw: string | null): RecentViewsMaskState {
  try {
    if (!raw) return EMPTY_MASK;
    const parsed = JSON.parse(raw) as (Partial<RecentViewsMaskState> & { reopenedIds?: unknown }) | null;
    if (!parsed || typeof parsed !== 'object') return EMPTY_MASK;
    const clearedAtSec =
      typeof parsed.clearedAtSec === 'number' && Number.isFinite(parsed.clearedAtSec) && parsed.clearedAtSec > 0
        ? Math.floor(parsed.clearedAtSec)
        : 0;
    const reopenedAt: Record<string, number> = {};
    if (parsed.reopenedAt && typeof parsed.reopenedAt === 'object' && !Array.isArray(parsed.reopenedAt)) {
      for (const [k, v] of Object.entries(parsed.reopenedAt)) {
        const key = normalizeAppId(k);
        if (key && typeof v === 'number' && Number.isFinite(v) && v > 0) {
          reopenedAt[key] = v;
        }
      }
    } else if (Array.isArray(parsed.reopenedIds)) {
      // 兼容早期数组格式
      const fallbackTs = clearedAtSec > 0 ? clearedAtSec * 1000 + 1 : 1;
      for (const entry of parsed.reopenedIds) {
        if (typeof entry === 'string') {
          const key = normalizeAppId(entry);
          if (key) reopenedAt[key] = fallbackTs;
        }
      }
    }
    return { clearedAtSec, reopenedAt };
  } catch {
    return EMPTY_MASK;
  }
}

const recentViewsPreference = createUiPreference(
  'ui.recent.views_mask', RECENT_VIEWS_MASK_KEY, () => {
    const mask = parseRecentViewsMask(readLegacyPreference(RECENT_VIEWS_MASK_KEY));
    return mask === EMPTY_MASK ? null : JSON.stringify(mask);
  },
);

const pendingReopens = new Map<string, number>();

function maskReady(): boolean {
  return !isTauri || recentViewsPreference.hasSnapshot();
}

export async function hydrateRecentViewsMask(): Promise<void> {
  // 本次会话已主动清空时，不能再用较旧的持久记录覆盖新遮罩。
  if (!maskReady()) await recentViewsPreference.hydrate();
  if (!maskReady() || !pendingReopens.size) return;
  const mask = loadRecentViewsMask();
  if (mask.clearedAtSec > 0) {
    saveRecentViewsMask({
      ...mask, reopenedAt: { ...mask.reopenedAt, ...Object.fromEntries(pendingReopens) },
    });
  }
  pendingReopens.clear();
}

export function loadRecentViewsMask(): RecentViewsMaskState {
  return parseRecentViewsMask(recentViewsPreference.read());
}

function saveRecentViewsMask(state: RecentViewsMaskState): void {
  recentViewsPreference.write(JSON.stringify(state));
}

/** 清空最近浏览展示：仅记录前端遮罩水位，保留后端 `view_history` 供画像使用。 */
export function maskRecentViews(items: readonly AppSummary[] = [], nowSec = Math.floor(Date.now() / 1000)): void {
  pendingReopens.clear();
  let maxViewedAt = 0;
  for (const item of items) {
    if (typeof item.viewed_at === 'number' && Number.isFinite(item.viewed_at) && item.viewed_at > maxViewedAt) {
      maxViewedAt = Math.floor(item.viewed_at);
    }
  }
  const clearedAtSec = Math.max(Math.floor(nowSec), maxViewedAt, 1);
  saveRecentViewsMask({ clearedAtSec, reopenedAt: {} });
}

/**
 * 在清空遮罩生效期间重新点开某应用时解除对该应用的遮罩，并记录前端打开时间以保持置顶。
 */
export function unmaskRecentViewApp(appId: string, nowMs = Date.now()): void {
  const cleanId = normalizeAppId(appId);
  if (!cleanId) return;
  if (!maskReady()) {
    pendingReopens.set(cleanId, nowMs);
    return;
  }
  const current = loadRecentViewsMask();
  if (current.clearedAtSec <= 0) return;
  saveRecentViewsMask({
    clearedAtSec: current.clearedAtSec,
    reopenedAt: { ...current.reopenedAt, [cleanId]: nowMs },
  });
}

/** 过滤被前端清空遮罩的条目；遮罩期内重开的条目按重开时间置顶（绕过 30s DB 防抖）。 */
export function filterMaskedRecentViews<T extends AppSummary>(items: readonly T[]): T[] {
  // 桌面偏好尚未读到或读取失败时，旧的本地缓存不能证明历史从未被清空。
  if (!maskReady()) return [];
  const mask = loadRecentViewsMask();
  if (mask.clearedAtSec <= 0) return [...items];

  const indexed: Array<{ item: T; order: number; sortMs: number }> = [];
  let hasReopened = false;
  items.forEach((item, idx) => {
    const id = normalizeAppId(item.id);
    const reopenedMs = id ? mask.reopenedAt[id] : undefined;
    const viewedMs = typeof item.viewed_at === 'number' && Number.isFinite(item.viewed_at) ? item.viewed_at * 1000 : 0;
    const isAfterClear = typeof item.viewed_at === 'number' && item.viewed_at > mask.clearedAtSec;
    if (reopenedMs !== undefined) {
      hasReopened = true;
      indexed.push({ item, order: idx, sortMs: Math.max(viewedMs, reopenedMs) });
    } else if (isAfterClear) {
      indexed.push({ item, order: idx, sortMs: viewedMs });
    }
  });

  if (hasReopened && indexed.length > 1) {
    indexed.sort((a, b) => b.sortMs - a.sortMs || a.order - b.order);
  }
  return indexed.map((entry) => entry.item);
}
