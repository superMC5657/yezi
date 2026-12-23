const DAY_MS = 86_400_000;

/** 日期或时间戳距今的整天数（未来时间记为 0）；无法解析时返回 null。`YYYY-MM-DD` 按 UTC 零点计。 */
export function daysSince(value: string | undefined, nowMs: number = Date.now()): number | null {
  const t = value ? Date.parse(value) : NaN;
  if (!Number.isFinite(t)) return null;
  return Math.max(0, Math.floor((nowMs - t) / DAY_MS));
}
