import type { FetchError } from './discover';
import { currentLanguage, t } from './i18n';

/** Why a page could not be updated. Searches and boards name their own limits. */
export const fetchReason: Record<FetchError, () => string> = {
  network: () => t('网络不可用', 'Network unavailable'),
  timeout: () => t('读取超时', 'The request timed out'),
  'rate-limited': () => t('请求过于频繁，请稍后重试', 'Too many requests. Try again later'),
  unavailable: () => t('托管源暂时无法返回内容', 'The host could not return the content'),
};

/** Time of a cached list, in the user's time zone. */
export function formatCheckedAt(seconds: number) {
  return new Date(seconds * 1000).toLocaleString(currentLanguage(), {
    month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit',
  });
}
