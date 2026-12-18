import type { LaunchpadEntry, LaunchpadSortMode } from '../../types';

const DAY_MS = 86_400_000;

export function parseLaunchpadTimestamp(raw: string): number | null {
  const value = raw.trim();
  const parts = /^(\d{4})-(\d{2})-(\d{2})(?:[Tt ](\d{2}):(\d{2})(?::(\d{2})(?:\.(\d+))?)?(?:([Zz])|([+-])(\d{2}):?(\d{2}))?)?$/.exec(value);
  if (!parts) return null;
  const [, year, month, day, hour, minute, second, fraction, , sign, zoneHours, zoneMinutes] = parts;
  const y = Number(year);
  const m = Number(month);
  const d = Number(day);
  const days = [31, y % 4 === 0 && (y % 100 !== 0 || y % 400 === 0) ? 29 : 28,
    31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
  if (m < 1 || m > 12 || d < 1 || d > days[m - 1]) return null;
  const h = Number(hour ?? 0);
  const min = Number(minute ?? 0);
  const sec = Number(second ?? 0);
  if (h > 24 || min > 59 || sec > 59 || (h === 24 && (min !== 0 || sec !== 0 || /[1-9]/.test(fraction ?? '')))) return null;
  if (Number(zoneHours ?? 0) > 23 || Number(zoneMinutes ?? 0) > 59) return null;
  const clock = `${hour ?? '00'}:${minute ?? '00'}:${second ?? '00'}.${(fraction ?? '').padEnd(3, '0').slice(0, 3)}`;
  const zone = sign ? `${sign}${zoneHours}:${zoneMinutes}` : 'Z';
  const result = Date.parse(`${year}-${month}-${day}T${clock}${zone}`);
  return Number.isFinite(result) ? result : null;
}

function compareId(left: string[], right: string[]): number {
  for (let i = 0; i < Math.min(left.length, right.length); i++) {
    const delta = left[i].codePointAt(0)! - right[i].codePointAt(0)!;
    if (delta !== 0) return delta;
  }
  return left.length - right.length;
}

/** 按首发时间衰减的推荐热度分（结合社区互动、7 日涨星与总星数）。 */
function launchpadHotScore(entry: LaunchpadEntry, launched: number, nowMs: number): number {
  const ageDays = Math.max(0, (nowMs - launched) / DAY_MS);
  const numerator =
    10 +
    3 * Math.log1p(Math.max(0, entry.discussion_upvotes)) +
    2.5 * Math.log1p(Math.max(0, entry.discussion_comments_count ?? 0)) +
    2 * Math.log1p(Math.max(0, entry.stars_7d_delta)) +
    0.5 * Math.log1p(Math.max(0, entry.summary.stars));
  return numerator / Math.pow(1 + ageDays / 7, 1.2);
}

function discussionHeat(entry: LaunchpadEntry): number {
  return (entry.discussion_comments_count ?? 0) * 2 + entry.discussion_upvotes;
}

/** 三档确定性排序（不改变集合大小）。 */
export function sortLaunchpadItems(
  items: readonly LaunchpadEntry[],
  mode: LaunchpadSortMode,
  nowMs: number = Date.now(),
): LaunchpadEntry[] {
  const rows = items.map(entry => {
    const launched = parseLaunchpadTimestamp(entry.launched_at) ?? 0;
    const id = Array.from(entry.summary.id.trim().replace(/[A-Z]/g, ch => ch.toLowerCase()));
    const score = mode === 'latest' ? entry.summary.stars
      : mode === 'discussions' ? discussionHeat(entry)
      : launchpadHotScore(entry, launched, nowMs);
    return { entry, id, launched, score };
  });
  return rows.sort((a, b) => {
    const byLaunch = b.launched - a.launched;
    const byScore = b.score - a.score;
    return (mode === 'latest' ? byLaunch || byScore : byScore || byLaunch)
      || compareId(a.id, b.id);
  }).map(row => row.entry);
}
