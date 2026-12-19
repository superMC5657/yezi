import { useEffect, useState, useSyncExternalStore } from 'react';
import { useTranslation } from 'react-i18next';
import type { QuotaStore } from '../app/hooks/useHostQuotas';
import type { HostQuota } from '../services/api/settings';

const NO_QUOTAS: readonly HostQuota[] = [];
const emptyQuotas = () => NO_QUOTAS;
const emptyQuotaSubscription = () => () => {};

export function HostQuotaRows({ store }: { store?: QuotaStore }) {
  const { t } = useTranslation();
  const rows = useSyncExternalStore(store?.subscribe ?? emptyQuotaSubscription, store?.getSnapshot ?? emptyQuotas);
  const [now, setNow] = useState(() => Date.now());
  const hasReset = rows.some((row) => row.rate_limit_reset !== null);
  useEffect(() => {
    if (!hasReset) return;
    setNow(Date.now());
    const tick = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(tick);
  }, [hasReset]);
  const visible = rows.filter((row) => row.rate_limit_remaining !== null && row.rate_limit_limit !== null);
  if (visible.length === 0) return null;
  return (
    <div className="settings-row" aria-label={t('settings.quota_title')}>
      <div className="settings-row-info">
        <span className="settings-row-label">{t('settings.quota_title')}</span>
        {visible.map(({ host, rate_limit_remaining: remaining, rate_limit_limit: limit, rate_limit_reset: reset }) => {
          const minutes = reset === null ? null : Math.max(0, Math.floor((reset * 1000 - now) / 60_000));
          const countdown = minutes === null ? '' : ` · ${minutes <= 1
            ? t('settings.quota_reset_soon') : t('settings.quota_reset_in', { minutes })}`;
          return (
            <div key={host} className="settings-row-desc">
              {host}: {t('settings.quota_remaining', { remaining, limit })}{countdown}
            </div>
          );
        })}
      </div>
    </div>
  );
}
