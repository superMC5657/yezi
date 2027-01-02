import * as zh from '../../../assets/locales/zh-CN.json';
import * as en from '../../../assets/locales/en-US.json';
import { getAppDescription } from '../../tauri/src/utils/appHelper';
import { formatPlatformLabels } from '../../tauri/src/lib/platformFilter';
import type { CatalogRow } from './commands';

export type Language = 'zh-CN' | 'en-US';
let language: Language = 'zh-CN';

// A single WebView renders both the page and its overlays. Resolve text on
// render, including messages kept across navigation or delayed IPC receipts.
export function setLanguage(next: Language) {
  language = next;
  if (document.documentElement.lang !== next) document.documentElement.lang = next;
}

export function t(zh: string, en: string): string {
  return language === 'en-US' ? en : zh;
}

export const currentLanguage = () => language;

/** Fills the `{{name}}` slots shared with the desktop locale files. */
export function fill(text: string, values: Record<string, string | number>) {
  return text.replace(/\{\{(\w+)\}\}/g, (slot, name) => name in values ? String(values[name]) : slot);
}

function dictionary({ common, settings, categories, nav, latest, titlebar, installed, app, detail, install_confirm, search, trends, readme, featured }: typeof zh | typeof en) {
  return { common, settings, categories, nav, groups: nav.groups, items: nav.items, latest, titlebar,
    installed, app, detail, install_confirm, search, trends, readme, featured,
    similar: detail.similar, document: detail.readme };
}

const dictionaries = { 'zh-CN': dictionary(zh), 'en-US': dictionary(en) };

type Dictionary = typeof dictionaries[Language];
type TextKey<T> = { [K in keyof T]: T[K] extends string ? K : never }[keyof T];

export function shared<G extends keyof Dictionary>(group: G, key: TextKey<Dictionary[G]>): string {
  return dictionaries[language][group][key] as string;
}

export function platformLabel(platform: string) {
  return platform.toLowerCase() === 'other' ? shared('nav', 'platforms_other') : formatPlatformLabels([platform]);
}

export function description(app: CatalogRow, detail?: Pick<CatalogRow, 'description' | 'description_en'>) {
  return getAppDescription({
    description: detail?.description || app.description || app.id,
    description_en: detail?.description_en || app.description_en,
  }, language);
}
