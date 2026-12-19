import i18n, { type Resource, type ResourceLanguage } from 'i18next';
import { initReactI18next } from 'react-i18next';

const languages = ['zh-CN', 'en-US'] as const;
type SupportedLanguage = (typeof languages)[number];

const localeImports = {
  'zh-CN': () => import('../../../assets/locales/zh-CN.json'),
  'en-US': () => import('../../../assets/locales/en-US.json'),
};

export function getSystemLanguage(): SupportedLanguage {
  return typeof navigator !== 'undefined' && navigator.language.toLowerCase().startsWith('en')
    ? 'en-US'
    : 'zh-CN';
}

export function resolveLanguage(value?: string): SupportedLanguage {
  return value === 'zh-CN' || value === 'en-US' ? value : getSystemLanguage();
}

/** Settings are usually local and fast; a blocked IPC must not hold the entire shell blank. */
export async function chooseStartupLanguage(settings: Promise<Record<string, string>>): Promise<SupportedLanguage> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const deadline = new Promise<SupportedLanguage>(resolve => {
    timer = setTimeout(() => resolve(getSystemLanguage()), 350);
  });
  try {
    return await Promise.race([
      settings.then(snapshot => resolveLanguage(snapshot.language), () => getSystemLanguage()),
      deadline,
    ]);
  } finally {
    clearTimeout(timer);
  }
}

const localeLoads = new Map<SupportedLanguage, Promise<ResourceLanguage>>();
function loadLocale(language: SupportedLanguage): Promise<ResourceLanguage> {
  const existing = localeLoads.get(language);
  if (existing) return existing;
  const pending = localeImports[language]().then(module => module.default).catch(error => {
    localeLoads.delete(language);
    throw error;
  });
  localeLoads.set(language, pending);
  return pending;
}

function setDocumentLanguage(language: string) {
  if (typeof document !== 'undefined') document.documentElement.lang = language;
}

/** Start before rendering the App. Tests supply both dictionaries explicitly, without a suspense turn. */
export async function initializeI18n(language: SupportedLanguage, resources?: Resource) {
  if (!resources) {
    resources = { [language]: { translation: await loadLocale(language) } };
  }
  await i18n.use(initReactI18next).init({
    resources,
    lng: language,
    fallbackLng: 'zh-CN',
    supportedLngs: [...languages],
    interpolation: { escapeValue: false },
  });
  setDocumentLanguage(i18n.language);
  i18n.off('languageChanged', setDocumentLanguage);
  i18n.on('languageChanged', setDocumentLanguage);
}

let languageRevision = 0;

/** Only the latest request can activate a dictionary, including when an older chunk downloads late. */
export async function changeUiLanguage(value: string) {
  const language = resolveLanguage(value);
  const revision = ++languageRevision;
  if (!i18n.hasResourceBundle(language, 'translation')) {
    const translation = await loadLocale(language);
    if (revision !== languageRevision) return;
    i18n.addResourceBundle(language, 'translation', translation);
  }
  if (revision === languageRevision && i18n.language !== language) {
    await i18n.changeLanguage(language);
  }
}

export default i18n;
