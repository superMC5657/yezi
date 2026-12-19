// Offline Demo-only policy. Desktop editing delegates validation to Core.
import type { DraftItem } from '../../services/custom';
import type { LicenseAllowlistResult } from '../../services/api/catalog';
import type { PendingDraftErrors } from '../../views/pending/draftModel';
import { OFFICIAL_CATEGORIES, type OfficialCategory } from '../../utils/appHelper';

/** 按后端同口径规范化开源协议字符串（空格/下划线转 `-`，尾部 `+` 转为 `-OR-LATER`）。 */
export function normalizeLicense(raw: string): string {
  let s = raw.trim().toUpperCase().replace(/[ _]/g, '-');
  if (s.endsWith('+')) {
    s = s.slice(0, -1);
    if (!s.endsWith('-OR-LATER')) s += '-OR-LATER';
  }
  return s;
}

/** 后端许可名单快照输入；`null`/`undefined` 表示尚未加载（不回退本地写死名单）。 */
export type LicenseAllowlistInput =
  | LicenseAllowlistResult
  | readonly string[]
  | Set<string>
  | null
  | undefined;

/** 判断协议是否命中许可名单（fail-closed：名单缺席一律返回 false）。 */
export function isOsiApprovedLicense(license: string, allowlist: LicenseAllowlistInput): boolean {
  const norm = normalizeLicense(license);
  if (!norm) return false;
  if (allowlist === null || allowlist === undefined) return false;
  const entries: Iterable<string> = Array.isArray(allowlist) || allowlist instanceof Set
    ? allowlist
    : (allowlist as LicenseAllowlistResult).allowed;
  for (const candidate of entries) {
    if (typeof candidate === 'string' && normalizeLicense(candidate) === norm) return true;
  }
  return false;
}

/** 由 owner/repo 推导 canonical id（小写 owner/repo）。 */
function canonicalDraftId(owner: string, repo: string): string {
  return `${owner.trim().toLowerCase()}/${repo.trim().toLowerCase()}`;
}

/** 校验档位：`draft` 仅校验身份坐标，`submit` 进行全量与许可名单校验。 */
type PendingValidateMode = 'draft' | 'submit';

/** 全字段校验草稿；`submit` 档缺少许可名单时返回 `license_gate_unavailable`。 */
export function validatePendingDraft(
  item: Pick<DraftItem, "id" | "owner" | "repo" | "name" | "description" | "category" | "homepage" | "license">,
  mode: PendingValidateMode = 'submit',
  gate?: LicenseAllowlistInput,
): PendingDraftErrors {
  const errors: PendingDraftErrors = {};
  if (!item.owner.trim() || !item.repo.trim()) {
    if (!item.owner.trim()) errors.owner = 'owner_required';
    if (!item.repo.trim()) errors.repo = 'repo_required';
  } else {
    const expected = canonicalDraftId(item.owner, item.repo);
    const actual = item.id.trim();
    if (item.owner.includes(':')) {
      errors.owner = 'forge_unsupported';
    } else if (item.repo.includes(':')) {
      errors.repo = 'forge_unsupported';
    }
    if (actual.includes(':') && !errors.owner && !errors.repo) {
      errors.id = 'forge_unsupported';
    } else if (!actual) {
      errors.id = 'id_required';
    } else if (actual !== expected || actual !== actual.toLowerCase()) {
      errors.id = 'id_mismatch';
    }
    if (item.owner.includes('/') || item.repo.includes('/')) {
      errors.owner = errors.owner ?? 'coord_slash';
    }
    // 与 Rust 同口径：坐标不可含空白（否则 id 归一后与 owner/repo 失配）。
    if (/\s/.test(item.owner) || /\s/.test(item.repo)) {
      errors.owner = errors.owner ?? 'coord_whitespace';
    }
  }
  if (mode === 'draft') return errors;
  if (!item.name.trim()) errors.name = 'name_required';
  if (!item.description.trim()) errors.description = 'description_required';
  const category = item.category.trim();
  if (!category) {
    errors.category = 'category_required';
  } else if (!OFFICIAL_CATEGORIES.includes(category as OfficialCategory)) {
    errors.category = 'category_invalid';
  }
  const homepage = item.homepage.trim();
  if (!homepage) {
    errors.homepage = 'homepage_required';
  } else if (!homepage.startsWith('http://') && !homepage.startsWith('https://')) {
    errors.homepage = 'homepage_scheme';
  }
  const license = item.license.trim();
  if (!license) {
    errors.license = 'license_required';
  } else if (gate === undefined || gate === null) {
    errors.license = 'license_gate_unavailable';
  } else {
    const enabled =
      Array.isArray(gate) || gate instanceof Set
        ? true
        : (gate as LicenseAllowlistResult).enabled !== false;
    if (enabled && !isOsiApprovedLicense(license, gate)) {
      errors.license = 'license_osi';
    }
  }
  return errors;
}
