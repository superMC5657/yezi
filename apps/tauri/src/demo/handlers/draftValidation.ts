// Offline Demo-only policy. Desktop editing delegates validation to Core.
import type { DraftItem } from '../../services/custom';
import type { LicenseAllowlistResult } from '../../services/api/catalog';
import type { PendingDraftErrors } from '../../views/pending/draftModel';
import { OFFICIAL_CATEGORIES, type OfficialCategory } from '../../utils/appHelper';

const specialLicenses = new Map<string, string>([
  ['MITNC', 'MITNC-1.0'], ['LICENSEREF-MITNC-1.0', 'MITNC-1.0'],
  ['LICENSEREF-NO-CLAUDE', 'NO-CLAUDE'],
  ['APACHE-2.0-NC', 'APACHE-2.0-NO-CLAUDE'], ['LICENSEREF-APACHE-2.0-NC', 'APACHE-2.0-NO-CLAUDE'],
]);

export function noClaudeId(raw: string): string | undefined {
  const id = raw.trim().toUpperCase();
  return specialLicenses.get(id) ?? (/^(?:MITNC-1\.0|(?:(?:APACHE-2\.0|A?GPL-3\.0|GPL-2\.0|BSD)-)?NO-CLAUDE)$/.test(id) ? id : undefined);
}

/** 对齐 yezi_model::normalize_license_token。完整名称仅接受原有空格。 */
export function normalizeLicense(raw: string): string {
  const id = raw.trim().toUpperCase();
  const special = noClaudeId(id);
  if (special) return special;
  if (['JABBER OPEN SOURCE LICENSE', 'LOS ALAMOS NATIONAL LABS BSD-3 VARIANT',
    'MITRE COLLABORATIVE VIRTUAL WORKSPACE LICENSE'].includes(id)) return id;
  let s = id.replace(/[ _]/g, '-');
  if (noClaudeId(s)) return id;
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
export function isAllowedLicense(license: string, allowlist: LicenseAllowlistInput): boolean {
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
  item: Pick<DraftItem, "id" | "owner" | "repo" | "release_repo" | "name" | "description" | "category" | "homepage" | "license">,
  mode: PendingValidateMode = 'submit',
  gate?: LicenseAllowlistInput,
): PendingDraftErrors {
  const errors: PendingDraftErrors = {};
  if (item.release_repo !== undefined && (typeof item.release_repo !== 'string' ||
      !/^[a-z0-9](?:[a-z0-9-]{0,37}[a-z0-9])?\/(?!\.{1,2}$)[a-z0-9._-]{1,100}$/i.test(item.release_repo))) {
    errors.release_repo = 'release_repo_invalid';
  }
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
    if (enabled && !isAllowedLicense(license, gate)) {
      errors.license = 'license_osi';
    }
  }
  return errors;
}
