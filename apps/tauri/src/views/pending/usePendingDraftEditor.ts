/** 收录草稿表单状态：字段、文本态缓冲（别名 / 平台 / 多平台标识符）、归一与校验。 */
import { useCallback, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { itemToWire, type DraftItem } from '../../services/custom';
import { tauriApi } from '../../services/api';
import { usePendingSections } from './usePendingSections';
import {
  canonicalDraftId,
  parseIdentifiersText,
  splitCsv,
  stringifyIdentifiers,
  type PendingDraftErrors,
} from './draftModel';

type PendingTextField = 'aliases' | 'platforms' | 'identifiers';

interface DraftForm {
  item: DraftItem;
  /** 列表类字段按用户输入的原文编辑，读取时再拆分。 */
  text: Record<PendingTextField, string>;
}

function formOf(item: DraftItem): DraftForm {
  return {
    item,
    text: {
      aliases: item.aliases.join(', '),
      platforms: item.platforms.join(', '),
      identifiers: stringifyIdentifiers(item.identifiers),
    },
  };
}

/** 归一表单内容；填了仓库时由仓库推导 ID，否则保留已有 ID。 */
function normalizeForm({ item, text }: DraftForm): DraftItem {
  const owner = item.owner.trim();
  const repo = item.repo.trim();
  const category = item.category.trim();
  return {
    ...item,
    id: owner && repo ? canonicalDraftId(owner, repo) : item.id.trim(),
    name: item.name.trim(),
    owner,
    repo,
    release_repo: item.release_repo?.trim() || undefined,
    description: item.description.trim(),
    description_en: item.description_en.trim(),
    category,
    category_name: item.category_name.trim() || category,
    license: item.license.trim(),
    homepage: item.homepage.trim(),
    icon: item.icon.trim(),
    icon_bg: item.icon_bg.trim(),
    default_version: item.default_version.trim() || 'v0.1.0',
    aliases: splitCsv(text.aliases),
    platforms: splitCsv(text.platforms.toLowerCase()),
    // 导入的程序名可能自带逗号，未编辑时避免经文本格式往返。
    identifiers: text.identifiers === stringifyIdentifiers(item.identifiers)
      ? item.identifiers
      : parseIdentifiersText(text.identifiers) ?? item.identifiers,
  };
}

/** 由核心校验草稿；`strict` 为收录与提交要求，否则只检查能否保存。 */
export async function validateDraft(item: DraftItem, strict: boolean): Promise<PendingDraftErrors> {
  const issues = await tauriApi.validateCustomDraft(itemToWire(item), strict).catch((err: unknown) => {
    if (String(err).includes('release_repo')) return [{field: 'release_repo', code: 'release_repo_invalid'}];
    throw err;
  });
  return Object.fromEntries(issues.map(({ field, code }) => [field, code]));
}

export function usePendingDraftEditor(initial: DraftItem, initialErrors: PendingDraftErrors = {}) {
  const { t } = useTranslation();
  const [form, setForm] = useState(() => formOf(initial));
  // 最近一次载入或保存的内容，用来判断表单有没有改动。
  const [saved, setSaved] = useState(form);
  const [errors, setErrors] = useState(initialErrors);
  const { sections, toggleSection, revealRuntime } = usePendingSections();

  const item = useMemo(() => normalizeForm(form), [form]);
  const identifiersChanged = form.text.identifiers !== saved.text.identifiers;
  const dirty = useMemo(
    () => identifiersChanged || JSON.stringify(item) !== JSON.stringify(normalizeForm(saved)),
    [identifiersChanged, item, saved],
  );

  const setField = <K extends keyof DraftItem>(key: K, value: DraftItem[K]) => {
    setForm((current) => {
      const next = { ...current.item, [key]: value };
      if (key === 'category') {
        next.category_name = t(`categories.cat_${String(value)}_name`, { defaultValue: String(value) });
      }
      return { ...current, item: next };
    });
    // 只撤掉改过的字段上的问题；仓库两段共同决定 ID，一起撤掉。
    setErrors((current) => {
      const next = { ...current };
      const changed: string[] = key === 'owner' || key === 'repo' ? ['owner', 'repo', 'id'] : [key];
      for (const field of changed) delete next[field as keyof PendingDraftErrors];
      return next;
    });
  };

  const setTextField = (key: PendingTextField, value: string) => {
    setForm((current) => ({ ...current, text: { ...current.text, [key]: value } }));
    if (key === 'identifiers') setErrors((current) => ({ ...current, identifiers: undefined }));
  };

  /** 校验并标出问题，返回是否通过；核心不可用时抛出。 */
  const validate = async (strict: boolean): Promise<boolean> => {
    const next = await validateDraft(item, strict);
    if (identifiersChanged && !parseIdentifiersText(form.text.identifiers)) {
      next.identifiers = 'identifiers_format';
      revealRuntime();
    }
    setErrors(next);
    return Object.keys(next).length === 0;
  };

  /** 把当前内容记为已保存。 */
  const markSaved = useCallback(() => setSaved(form), [form]);

  return { values: form.item, text: form.text, item, errors, dirty, setField, setTextField, validate, markSaved, sections, toggleSection };
}

export type PendingDraftEditor = ReturnType<typeof usePendingDraftEditor>;
