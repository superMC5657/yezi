import { currentLanguage } from './i18n';

/** Time of a cached list, in the user's time zone. */
export function formatCheckedAt(seconds: number) {
  return new Date(seconds * 1000).toLocaleString(currentLanguage(), {
    month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit',
  });
}
