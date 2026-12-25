/** 收录草稿领域纯函数与类型：负责表单归一与分组判定。 */
import type { TFunction } from 'i18next';
import {
  type DraftEntry,
  type DraftItem,
} from '../../services/custom';
import { isCollectedStatus } from '../../app/selectors';
import type { DraftValidationField } from '../../services/api/catalog';

/** 草稿领域形状（唯一定义见 `services/custom.ts`）。 */
export type PendingDraftItem = DraftItem;

/** 视图条目 = 草稿领域形状（唯一定义见 `services/custom.ts`）。 */
export type CustomDraftEntry = DraftEntry;

/** 收录页四个互斥顶层 Tab：草稿 / 待提交 / 已提交 / 已归档。 */
export type PendingGroupId = 'draft' | 'to_submit' | 'submitted' | 'archived';

/** Tab 渲染顺序，也是首次进入时智能默认落点的优先顺序。 */
export const PENDING_GROUP_ORDER: readonly PendingGroupId[] = ['draft', 'to_submit', 'submitted', 'archived'];

/** 收录态判定唯一口径收敛于 selectors。 */
export const isPendingCollectedStatus = isCollectedStatus;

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

export type PendingDraftErrors = Partial<Record<DraftValidationField | 'identifiers', string>>;

export function splitCsv(v: string): string[] {
  return v.split(',').map((s) => s.trim()).filter(Boolean);
}

/** 每行 `platform=exe1, exe2`。有未完成的行就不生成部分结果。 */
export function parseIdentifiersText(text: string): Record<string, string[]> | null {
  const out: Record<string, string[]> = Object.create(null);
  for (const line of text.split('\n')) {
    const t = line.trim();
    if (!t) continue;
    const eq = t.indexOf('=');
    if (eq < 0) return null;
    const key = t.slice(0, eq).trim().toLowerCase();
    const values = splitCsv(t.slice(eq + 1));
    if (!key || !values.length) return null;
    const programs = out[key] ??= [];
    for (const value of values) programs.push(value);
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

/** 校验错误码 → 当前语言文案（缺键回退错误码本身）。 */
export function errorText(t: TFunction, code: string): string {
  return t(`pending.errors.${code}`, code);
}
