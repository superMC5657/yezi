/** 收录草稿表单编辑器：字段与文本态缓冲（别名 CSV / 平台 CSV / 多平台标识符）、归一与双档校验。 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { TFunction } from 'i18next';
import { itemToWire, type DraftItem } from '../../services/custom';
import { tauriApi } from '../../services/api';
import { scrollBehavior } from '../../lib/motion';
import {
  PENDING_EMPTY_DRAFT,
  canonicalDraftId,
  parseIdentifiersText,
  splitCsv,
  stringifyIdentifiers,
  type PendingDraftErrors,
} from './draftModel';

type PendingTextField = 'aliases' | 'platforms' | 'identifiers';

interface TextBuffers {
  aliases: string;
  platforms: string;
  identifiers: string;
}

function normalizedFormId(item: DraftItem): string {
  return item.owner.trim() && item.repo.trim()
    ? canonicalDraftId(item.owner, item.repo)
    : item.id.trim();
}

/** 归一草稿表单与文本态字段（id 由非空 owner/repo 自动按小写派生，否则保留已有 id）。 */
function normalizeFormItem(f: DraftItem, text: TextBuffers): DraftItem {
  const owner = f.owner.trim();
  const repo = f.repo.trim();
  const category = f.category.trim();
  return {
    ...f,
    id: normalizedFormId(f),
    name: f.name.trim(),
    owner,
    repo,
    description: f.description.trim(),
    description_en: f.description_en.trim(),
    category,
    category_name: f.category_name.trim() || category,
    license: f.license.trim(),
    homepage: f.homepage.trim(),
    icon: f.icon.trim(),
    icon_bg: f.icon_bg.trim(),
    default_version: f.default_version.trim() || 'v0.1.0',
    aliases: splitCsv(text.aliases),
    platforms: splitCsv(text.platforms.toLowerCase()),
    identifiers: parseIdentifiersText(text.identifiers),
  };
}

/** 首错定位顺序（与表单字段顺序一致）。 */
const ERROR_FOCUS_ORDER: Array<keyof PendingDraftErrors> = [
  'owner',
  'repo',
  'id',
  'name',
  'description',
  'category',
  'license',
  'homepage',
];

/** 滚动到首个错误的内联槽位并聚焦其输入框。 */
function focusFirstError(errors: PendingDraftErrors, current: () => boolean): void {
  const first = ERROR_FOCUS_ORDER.find((k) => errors[k]);
  if (!first) return;
  window.setTimeout(() => {
    if (!current()) return;
    const el = document.querySelector(`[data-testid="pending-error-${first}"]`);
    if (!el) return;
    try {
      (el as HTMLElement).scrollIntoView?.({ behavior: scrollBehavior(), block: 'center' });
    } catch {
      /* jsdom 无滚动实现时忽略 */
    }
    const box = (el as HTMLElement).closest('label, div');
    const input = box?.querySelector('input, textarea') as HTMLElement | null;
    try {
      input?.focus?.();
    } catch {
      /* 忽略 */
    }
  }, 0);
}

const LIVE_VALIDATION_DELAY_MS = 160;

type ValidationResult =
  | { status: 'valid' | 'invalid'; item: DraftItem }
  | { status: 'unavailable' | 'stale' };

async function fieldsFromCore(item: DraftItem, strict: boolean): Promise<PendingDraftErrors> {
  const issues = await tauriApi.validateCustomDraft(itemToWire(item), strict);
  return Object.fromEntries(issues.map(({ field, code }) => [field, code]));
}

export function usePendingDraftEditor(t: TFunction, active: boolean) {
  const revision = useRef(0);
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  // 区分换表单/仓库与同一草稿内的继续编辑。
  const identity = useRef({ generation: 0, id: '' });
  const invalidate = useCallback(() => {
    revision.current += 1;
    identity.current = { generation: identity.current.generation + 1, id: '' };
  }, []);
  const [form, setForm] = useState<DraftItem>(PENDING_EMPTY_DRAFT);
  const [text, setText] = useState<TextBuffers>({ aliases: '', platforms: 'windows', identifiers: '' });
  const [formErrors, setFormErrors] = useState<PendingDraftErrors>({});

  const [liveSubmitErrors, setLiveSubmitErrors] = useState<PendingDraftErrors>({});
  const normalized = useMemo(() => normalizeFormItem(form, text), [form, text]);

  useEffect(() => {
    if (!active) return;
    const stamp = revision.current;
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void fieldsFromCore(normalized, true).then((errors) => {
        if (!cancelled && mounted.current && stamp === revision.current) setLiveSubmitErrors(errors);
      }).catch(() => {}); // Only a deliberate validation action reports transport failure.
    }, LIVE_VALIDATION_DELAY_MS);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [active, normalized]);

  const loadIntoForm = useCallback((item: DraftItem) => {
    invalidate();
    identity.current.id = normalizedFormId(item);
    setForm({ ...item });
    setText({
      aliases: item.aliases.join(', '),
      platforms: item.platforms.join(', '),
      identifiers: stringifyIdentifiers(item.identifiers),
    });
    setFormErrors({});
    setLiveSubmitErrors({});
  }, [invalidate]);

  const setField = <K extends keyof DraftItem>(key: K, value: DraftItem[K]) => {
    revision.current += 1;
    const next = { ...form, [key]: value };
    if (key === 'owner' || key === 'repo') {
      const owner = key === 'owner' ? String(value) : form.owner;
      const repo = key === 'repo' ? String(value) : form.repo;
      next.id = owner.trim() && repo.trim() ? canonicalDraftId(owner, repo) : '';
    }
    if (key === 'category') {
      const cat = String(value);
      if (cat) next.category_name = t(`categories.cat_${cat}_name`, { defaultValue: cat });
    }
    identity.current.id = normalizedFormId(next);
    setForm(next);
    setFormErrors({});
    setLiveSubmitErrors({});
  };

  const setTextField = (key: PendingTextField, value: string) => {
    revision.current += 1;
    const next = { ...text, [key]: value };
    setText(next);
    setFormErrors({});
    setLiveSubmitErrors({});
  };

  const validateForAction = async (strict: boolean): Promise<ValidationResult> => {
    const stamp = revision.current;
    const current = () => mounted.current && stamp === revision.current;
    try {
      const errors = await fieldsFromCore(normalized, strict);
      if (!current()) return { status: 'stale' };
      setFormErrors(errors);
      if (Object.keys(errors).length > 0) {
        focusFirstError(errors, current);
        return { item: normalized, status: 'invalid' };
      }
      return { item: normalized, status: 'valid' };
    } catch {
      return { status: current() ? 'unavailable' : 'stale' };
    }
  };

  const clearErrors = useCallback(() => setFormErrors({}), []);

  const previewPlatforms = useMemo(() => splitCsv(text.platforms.toLowerCase()), [text.platforms]);
  const expectedId = form.owner.trim() && form.repo.trim() ? canonicalDraftId(form.owner, form.repo) : '';

  return {
    revision,
    identity,
    invalidate,
    form,
    aliasesText: text.aliases,
    platformsText: text.platforms,
    identifiersText: text.identifiers,
    formErrors,
    liveSubmitErrors,
    hasSubmitErrors: Object.keys(liveSubmitErrors).length > 0,
    hasLicenseSubmitError: Boolean(liveSubmitErrors.license),
    previewPlatforms,
    expectedId,
    loadIntoForm,
    setField,
    setTextField,
    validateForAction,
    clearErrors,
  };
}
