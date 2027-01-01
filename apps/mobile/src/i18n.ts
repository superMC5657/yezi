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

const dictionaries = {
  'zh-CN': {
    common: zh.common, settings: zh.settings, categories: zh.categories, nav: zh.nav,
    groups: zh.nav.groups, items: zh.nav.items, latest: zh.latest, titlebar: zh.titlebar,
    installed: zh.installed, app: zh.app, detail: zh.detail, install_confirm: zh.install_confirm,
  },
  'en-US': {
    common: en.common, settings: en.settings, categories: en.categories, nav: en.nav,
    groups: en.nav.groups, items: en.nav.items, latest: en.latest, titlebar: en.titlebar,
    installed: en.installed, app: en.app, detail: en.detail, install_confirm: en.install_confirm,
  },
};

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
