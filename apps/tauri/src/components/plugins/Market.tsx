import { useState } from 'react';
import { Ban, CircleAlert, CloudOff, RefreshCw, ShieldCheck } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { pluginAction, type MarketInfo } from '../../services/api/plugins';

const errors = {
  identity: 'conflict', unsupported_api: 'missing_api', unsupported_capability: 'missing_capability',
  unsupported: 'market_unsupported', incompatible: 'market_incompatible', unreviewed: 'market_unreviewed',
  expired: 'market_read_only', download: 'market_unavailable', signature: 'market_signature', history: 'market_history',
  delisted: 'market_delisted', revoked: 'market_revoked',
} as const;

export function marketError(error: string, operation: boolean) {
  if (error === 'delisted') return 'market_withdrawn';
  if (operation) {
    if (error === 'timeout' || error === 'download') return 'market_download_error';
    if (['integrity', 'invalid_package', 'limit'].includes(error)) return 'market_failure';
    if (error === 'expired') return 'expired';
  } else if (!['revoked', 'unreviewed', 'signature', 'history', 'incompatible'].includes(error)) {
    return;
  }
  if (Object.prototype.hasOwnProperty.call(errors, error)) return errors[error as keyof typeof errors];
}

export function MarketReason({ reason, version }: { reason: string; version?: string }) {
  const { t } = useTranslation();
  const Icon = reason === 'revoked' ? Ban : CircleAlert;
  const key = Object.prototype.hasOwnProperty.call(errors, reason) ? errors[reason as keyof typeof errors] : 'market_invalid';
  return <span className={'plugin-market-reason' + (reason === 'delisted' ? '' : ' plugin-paused')}>
    <Icon size={14} aria-hidden />{version && `v${version} · `}{t(`plugins.${key}`)}
  </span>;
}

export function MarketStatus({ market, busy, reload }: { market: MarketInfo; busy: boolean; reload: () => void }) {
  const { t, i18n } = useTranslation();
  const [pending, setPending] = useState(false);
  const [failed, setFailed] = useState(false);
  const { state, verified_at: at, refreshing } = market;
  if (state === 'unconfigured') return null;
  const refresh = async () => {
    setPending(true);
    setFailed(false);
    try {
      await pluginAction({ action: 'refresh_market' });
    } catch {
      setFailed(true);
    } finally {
      reload();
      setPending(false);
    }
  };
  const loading = pending || refreshing;
  const offline = state === 'offline' || state === 'expired' || state === 'cached';
  const Icon = offline ? CloudOff : state === 'verified' ? ShieldCheck : CircleAlert;
  const details = market.error === 'signature' ? 'market_signature'
    : market.error && !['download', 'timeout'].includes(market.error) ? 'market_refresh_failed' : null;
  return <div className="plugin-market">
    <div className="plugin-market-meta" role="status">
      <span className="plugin-market-state">
        <Icon size={14} strokeWidth={1.7} aria-hidden />
        {loading ? t('plugins.market_refreshing') : t(`plugins.market_${state}`)}
        {!!at && <time dateTime={new Date(at * 1000).toISOString()}>{new Intl.DateTimeFormat(i18n.language,
          { year: 'numeric', month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' }).format(at * 1000)}</time>}
      </span>
      {offline && <span>{t('plugins.market_offline_note')}</span>}
      {offline && at && <span>{t('plugins.market_readonly')}</span>}
      {!loading && state !== 'history' && (details || failed && !market.error) &&
        <span className="plugin-paused">{t(`plugins.${details ?? 'market_refresh_failed'}`)}</span>}
    </div>
    {state !== 'history' && <button type="button" className="btn-fluent btn-ghost btn-compact"
      disabled={busy || loading} onClick={refresh}>
      <RefreshCw className={loading ? 'icon-spin' : ''} aria-hidden />{t('plugins.market_refresh')}
    </button>}
  </div>;
}

export function Transfers({ market, cancel }: { market: MarketInfo; cancel: (request: string) => void }) {
  const { t } = useTranslation();
  return <>{Object.entries(market.downloads).map(([id, d]) => <div className="plugin-transfer" key={d.request}>
    <div className="plugin-transfer-info">
      <span>{t('plugins.market_download')} · {id}</span>
      <progress max={d.total} value={d.received} aria-label={t('plugins.market_download')} />
    </div>
    <span>{Math.floor(100 * d.received / d.total)}%</span>
    <button type="button" className="btn-fluent btn-secondary btn-compact" onClick={() => cancel(d.request)}>
      {t('plugins.market_cancel')}
    </button>
  </div>)}</>;
}
