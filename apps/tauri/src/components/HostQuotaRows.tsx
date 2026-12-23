import { useEffect, useState, useSyncExternalStore } from 'react';
import { useTranslation } from 'react-i18next';
import { quotaKey, type QuotaStore } from '../app/hooks/useHostQuotas';
import type { HostQuota } from '../services/api/settings';
import { SettingsDisclosure, SettingsRow } from './SettingsRow';

const NO_QUOTAS: readonly HostQuota[] = [];
const emptyQuotas = () => NO_QUOTAS;
const emptyQuotaSubscription = () => () => {};

export function HostQuotaRows({ store }: { store?: QuotaStore }) {
  const { t } = useTranslation();
  const rows = useSyncExternalStore(store?.subscribe ?? emptyQuotaSubscription, store?.getSnapshot ?? emptyQuotas);
  const [open, setOpen] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  const hasReset = rows.some((row) => row.rate_limit_reset !== null);
  useEffect(() => {
    if (!open || !hasReset) return;
    setNow(Date.now());
    const tick = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(tick);
  }, [open, hasReset]);
  const visible = rows.filter((row) => row.rate_limit_remaining !== null && row.rate_limit_limit !== null);
  if (visible.length === 0) return null;
  const lines = visible.map((row) => {
    const { host, resource, rate_limit_remaining: remaining, rate_limit_limit: limit, rate_limit_reset: reset } = row;
    const label = resource === 'graphql' ? `${host} · GraphQL`
      : resource === 'search' ? `${host} · REST Search`
      : host === 'github.com' ? 'github.com · REST Core' : host;
    const minutes = reset === null ? null : Math.max(0, Math.floor((reset * 1000 - now) / 60_000));
    const countdown = minutes === null ? '' : ` · ${minutes <= 1
      ? t('settings.quota_reset_soon') : t('settings.quota_reset_in', { minutes })}`;
    return { key: quotaKey(row), label, value: t('settings.quota_remaining', { remaining, limit }) + countdown };
  });
  return (
    <SettingsRow
      title={t('settings.quota_title')}
      details={open && lines.map(({ key, label, value }) => (
        <div key={key} className="settings-row-note">{label}: {value}</div>
      ))}
    >
      <SettingsDisclosure open={open} onToggle={() => setOpen((prev) => !prev)} />
    </SettingsRow>
  );
}
