import type {
  LaunchpadEntry,
  LaunchpadPreflightResult,
  LaunchpadTier,
  OAuthUser,
} from '../types';
import { parseLaunchpadCoord, projectUrl } from '../services/normalizeId';
import { getLaunchpadDiscussionsRepo } from '../config/projectConfig';

export type LaunchpadTarget = Pick<LaunchpadPreflightResult,
  'ok' | 'canonical_id' | 'forge' | 'expires_at' | 'owner' | 'repo' | 'forge_host' | 'resolved_icon_url'>;

export function checkedProjectUrl(input: string, target: LaunchpadTarget): string | null {
  const coord = parseLaunchpadCoord(input);
  if (target.ok !== true || !Number.isSafeInteger(target.expires_at) || target.expires_at <= Date.now() / 1000 ||
      !coord || coord.id !== target.canonical_id || coord.forge !== target.forge ||
      coord.forge_host !== target.forge_host?.toLowerCase() ||
      coord.owner.toLowerCase() !== target.owner?.toLowerCase() ||
      coord.repo.toLowerCase() !== target.repo?.toLowerCase()) return null;
  const url = projectUrl({ ...coord, owner: target.owner, repo: target.repo });
  return parseLaunchpadCoord(url)?.id === coord.id ? url : null;
}

export const MAKER_NOTE_MAX_LENGTH = 140;

export const LAUNCHPAD_CATEGORIES = [
  'dev',
  'system',
  'network',
  'media',
  'security',
  'graphics',
  'office',
  'reading',
  'ops',
  'games',
] as const;

export type LaunchpadCategoryKey = (typeof LAUNCHPAD_CATEGORIES)[number];

const CATEGORY_ZH_NAMES: Readonly<Record<LaunchpadCategoryKey, string>> = {
  dev: '开发编程',
  system: '系统实用',
  network: '网络工具',
  media: '影音播放',
  security: '安全加密',
  graphics: '图形创作',
  office: '办公协同',
  reading: '阅读学习',
  ops: '运维部署',
  games: '休闲游戏',
};

/** 仅供即时反馈和卡片预览；提交时原始值交由核心校验。 */
interface MakerNoteValidation {
  ok: boolean;
  sanitized: string;
  length: number;
  hasNewline: boolean;
  error: 'empty' | 'newline' | 'too_long' | null;
}

function unicodeLength(text: string): number {
  return [...text].length;
}

/** 单行折叠清洗：去除换行并折叠连续空白。 */
function sanitizeMakerNote(raw: string): string {
  return String(raw ?? '')
    .replace(/[\r\n]+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

function validateMakerNoteCore(
  raw: string | undefined,
  required: boolean,
): MakerNoteValidation {
  const source = String(raw ?? '');
  const hasNewline = /[\r\n]/.test(source);
  const sanitized = sanitizeMakerNote(source);
  const length = unicodeLength(source.trim());
  let error: MakerNoteValidation['error'] = null;
  if (hasNewline) error = 'newline';
  else if (required && length === 0) error = 'empty';
  else if (length > MAKER_NOTE_MAX_LENGTH) error = 'too_long';
  return { ok: error === null, sanitized, length, hasNewline, error };
}

/** 校验中文自荐语（禁止换行，去除前后空白后 1..=140 Unicode 字符）。 */
export function validateMakerNote(raw: string): MakerNoteValidation {
  return validateMakerNoteCore(raw, true);
}

/** 校验可选英文自荐语（空串合法；非空禁止换行且 ≤ 140 字符）。 */
export function validateMakerNoteEn(raw: string | undefined): {
  ok: boolean;
  sanitized: string;
  length: number;
  hasNewline: boolean;
  error: 'newline' | 'too_long' | null;
} {
  const res = validateMakerNoteCore(raw, false);
  return {
    ...res,
    error: res.error === 'empty' ? null : res.error,
  };
}

/** 校验可选自定义图标直链（空串合法；非空仅接受无空白 `https://` URL）。 */
export function validateCustomIconUrl(raw: string | undefined): {
  ok: boolean;
  clean: string;
  error: 'invalid_https' | null;
} {
  const clean = String(raw ?? '').trim();
  if (!clean) return { ok: true, clean: '', error: null };
  if (!/^https:\/\/\S+$/i.test(clean) || /\s/.test(clean)) {
    return { ok: false, clean, error: 'invalid_https' };
  }
  return { ok: true, clean, error: null };
}

export interface LaunchpadSubmitFormInput {
  repoUrl: string;
  appName: string;
  category: LaunchpadCategoryKey;
  makerNote: string;
  makerNoteEn?: string;
  launchTier: LaunchpadTier;
  customIconUrl?: string;
  discordInviteUrl?: string;
  qqGroupUrl?: string;
}

/** 将预检结果与当前表单状态实时组装为用于 `<LaunchpadCard>` 所见即所得预览的 `LaunchpadEntry`。 */
export function buildPreviewLaunchpadEntry(
  form: LaunchpadSubmitFormInput,
  preflight: LaunchpadPreflightResult | null,
  oauthUser?: OAuthUser | null,
): LaunchpadEntry {
  const owner = preflight?.owner || oauthUser?.login || 'maker';
  const repo = preflight?.repo || 'open-app';
  const id = preflight?.canonical_id || `${owner}/${repo}`.toLowerCase();
  const name = form.appName.trim() || preflight?.repo_name || repo;
  const customIcon = validateCustomIconUrl(form.customIconUrl);
  const icon = preflight
    ? preflight.resolved_icon_url
    : customIcon.ok && customIcon.clean
      ? customIcon.clean
      : '';
  const pinned = form.launchTier !== 'free';

  return {
    summary: {
      id,
      name,
      owner,
      repo,
      icon,
      icon_bg: '',
      description: preflight?.description || '',
      stars: preflight?.stars ?? 0,
      forks: preflight?.forks ?? 0,
      license: preflight?.license || 'MIT',
      latest_version: preflight?.latest_version || 'v0.1.0',
      category: form.category,
      category_name: CATEGORY_ZH_NAMES[form.category] ?? form.category,
      is_verified: false,
      is_cataloged: preflight?.already_in_catalog ?? false,
      forge: preflight?.forge || 'github',
      forge_host: preflight?.forge_host || 'github.com',
      homepage: preflight?.homepage ?? null,
      platforms: preflight?.platforms ?? [],
    },
    maker_note: sanitizeMakerNote(form.makerNote),
    maker_note_en: sanitizeMakerNote(form.makerNoteEn ?? '') || null,
    maker: {
      login: owner,
      name: null,
      avatar_url: preflight?.maker_avatar_url || oauthUser?.avatar_url || '',
      html_url: `https://${preflight?.forge_host || 'github.com'}/${owner}`,
    },
    launched_at: new Date().toISOString(),
    latest_release_at: null,
    stars_7d_delta: 0,
    discussion_repo: getLaunchpadDiscussionsRepo(),
    discussion_number: 0,
    discussion_node_id: null,
    discussion_url: '',
    discussion_comments_count: null,
    discussion_upvotes: 0,
    is_pinned: pinned,
    pin_until: null,
    pin_tier: pinned ? 'sponsor' : null,
    viewer_has_starred: false,
    viewer_has_upvoted: false,
  };
}
