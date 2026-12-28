import type { LaunchpadEntry } from '../types';

/** 广场页内筛选；置顶与新品流用同一份条件。 */
export interface LaunchpadFilter {
  /** 以空白分隔的多个词须全部命中。 */
  query: string;
  /** 标准分类键；空串表示全部分类。 */
  category: string;
}

export const EMPTY_LAUNCHPAD_FILTER: LaunchpadFilter = { query: '', category: '' };

export function isLaunchpadFilterActive(filter: LaunchpadFilter): boolean {
  return filter.category !== '' || filter.query.trim() !== '';
}

export function matchesLaunchpadFilter(entry: LaunchpadEntry, filter: LaunchpadFilter): boolean {
  const app = entry.summary;
  if (filter.category && app.category !== filter.category) return false;
  const words = filter.query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return true;
  const text = [
    app.name, app.owner, app.repo, app.description, app.description_en,
    entry.maker_note, entry.maker_note_en, entry.maker.login,
  ].join('\n').toLowerCase();
  return words.every((word) => text.includes(word));
}
