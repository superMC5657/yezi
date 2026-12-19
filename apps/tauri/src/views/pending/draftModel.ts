/** 收录草稿领域纯函数与类型：负责表单归一与分组判定。 */
import type { TFunction } from 'i18next';
import type { AppSummary } from '../../types';
import {
  itemToSummary,
  type DraftEntry,
  type DraftItem,
  type DraftStatus,
} from '../../services/custom';
import { isCollectedStatus } from '../../app/selectors';
import type { DraftValidationField } from '../../services/api/catalog';

/** 草稿领域形状（唯一定义见 `services/custom.ts`）。 */
export type PendingDraftItem = DraftItem;

/** 草稿状态（`local_collected` 与 `collected` 同义）。 */
type PendingDraftStatus = DraftStatus;

/** 视图条目 = 草稿领域形状（唯一定义见 `services/custom.ts`）。 */
export type CustomDraftEntry = DraftEntry;

/** 收录页四个互斥顶层 Tab：草稿 / 待提交 / 已提交 / 已归档。 */
export type PendingGroupId = 'draft' | 'to_submit' | 'submitted' | 'archived';

/** Tab 渲染顺序，也是首次进入时智能默认落点的优先顺序。 */
export const PENDING_GROUP_ORDER: readonly PendingGroupId[] = ['draft', 'to_submit', 'submitted', 'archived'];

/** 收录态判定唯一口径收敛于 selectors。 */
export const isPendingCollectedStatus = isCollectedStatus;

/** 转正归档的预览显示蓝标，原始条目保留本地收录状态。 */
export function pendingDraftToAppSummary(
  item: PendingDraftItem,
  status: PendingDraftStatus,
  archived?: boolean,
): AppSummary & { status: string; archived?: boolean } {
  const summary = itemToSummary(item, status, archived);
  return archived ? { ...summary, is_verified: true } : summary;
}

/** 按当前语言选择收录草稿简介（主语言为空时回退另一语言，均为空返回空串）。 */
export function resolvePendingDraftDescription(
  item: Pick<PendingDraftItem, 'description' | 'description_en'>,
  language?: string,
): string {
  const zh = item.description.trim();
  const en = item.description_en.trim();
  const isEn = typeof language === 'string' && language.toLowerCase().startsWith('en');
  if (isEn) return en || zh;
  return zh || en;
}

export const PENDING_EMPTY_DRAFT: PendingDraftItem = {
  id: '',
  name: '',
  owner: '',
  repo: '',
  icon: '',
  icon_bg: '',
  description: '',
  description_en: '',
  category: 'dev',
  category_name: '',
  aliases: [],
  default_version: 'v0.1.0',
  license: 'MIT',
  homepage: '',
  install_dirs: [],
  search_subdirs: [],
  publishers: [],
  platforms: ['windows'],
  identifiers: {},
};

/** 由 owner/repo 推导 canonical id（小写 owner/repo）。 */
export function canonicalDraftId(owner: string, repo: string): string {
  return `${owner.trim().toLowerCase()}/${repo.trim().toLowerCase()}`;
}

export type PendingDraftErrors = Partial<Record<DraftValidationField, string>>;

export function splitCsv(v: string): string[] {
  return v.split(',').map((s) => s.trim()).filter(Boolean);
}

/** identifiers 文本形态：每行 `platform=exe1, exe2`。 */
export function parseIdentifiersText(text: string): Record<string, string[]> {
  const out: Record<string, string[]> = {};
  for (const line of text.split('\n')) {
    const t = line.trim();
    if (!t) continue;
    const eq = t.indexOf('=');
    if (eq < 0) continue;
    const key = t.slice(0, eq).trim().toLowerCase();
    if (!key) continue;
    out[key] = splitCsv(t.slice(eq + 1));
  }
  return out;
}

export function stringifyIdentifiers(ids: Record<string, string[]>): string {
  return Object.entries(ids).map(([k, v]) => `${k}=${v.join(', ')}`).join('\n');
}

export function entryGroup(e: CustomDraftEntry): PendingGroupId {
  // 归档优先（权威已交给远端）；submitted 单列；收录系归待提交；其余（draft/未知）归草稿。
  if (e.archived) return 'archived';
  if (e.status === 'submitted') return 'submitted';
  if (isPendingCollectedStatus(e.status)) return 'to_submit';
  return 'draft';
}

/** submitted（已提交）判定：已归档行恒视为只读归档，不视为待合入 submitted。 */
export function isSubmittedEntry(e: CustomDraftEntry): boolean {
  return !e.archived && e.status === 'submitted';
}

/** 校验错误码 → 当前语言文案（缺键回退错误码本身）。 */
export function errorText(t: TFunction, code: string): string {
  return t(`pending.errors.${code}`, code);
}
