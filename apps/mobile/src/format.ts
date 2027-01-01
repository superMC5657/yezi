import { currentLanguage } from './i18n';

/** Same short form as the desktop trend cards: 1000 and above become `1.0k`. */
export function formatStars(count: number) {
  return count >= 1000 ? (count / 1000).toFixed(1) + 'k' : String(count);
}

/** Time of a cached list, in the user's time zone. */
export function formatCheckedAt(seconds: number) {
  return new Date(seconds * 1000).toLocaleString(currentLanguage(), {
    month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit',
  });
}
