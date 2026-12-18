import type { QuotaStore } from '../../../app/hooks/useHostQuotas';
import React from 'react';
import { useTranslation } from 'react-i18next';
import {
  RotateCcw,
  Zap,
  ChevronUp,
  ChevronDown,
  RefreshCw,
} from 'lucide-react';
import { HostQuotaRows } from '../../../components/HostQuotaRows';
import { OAuthAccountCard } from '../../../components/OAuthAccountCard';
import { InlineNotice } from '../../../components/InlineNotice';
import type { OAuthUser } from '../../../types';
import type { useCatalogEditor } from '../useCatalogEditor';

export interface ProxyTestResult {
  tone: 'success' | 'warning' | 'error';
  text: string;
}

const PROXY_TONE_COLOR: Record<ProxyTestResult['tone'], string> = {
  success: 'var(--status-success)',
  warning: 'var(--status-warning)',
  error: 'var(--status-danger)',
};

interface NetworkDataSectionProps {
  oauthUser?: OAuthUser | null;
  hostQuotas?: QuotaStore;
  proxyInput: string;
  proxySaved: boolean;
  savingProxy: boolean;
  setProxyInput: (val: string) => void;
  isTestingProxy: boolean;
  proxyTestResult: ProxyTestResult | null;
  proxyError: string | null;
  handleTestProxy: () => void;
  handleSaveProxy: () => void;
  catalog: ReturnType<typeof useCatalogEditor>;
}

export const NetworkDataSection: React.FC<NetworkDataSectionProps> = ({
  oauthUser,
  hostQuotas,
  proxyInput,
  proxySaved,
  savingProxy,
  setProxyInput,
  isTestingProxy,
  proxyTestResult,
  proxyError,
  handleTestProxy,
  handleSaveProxy,
  catalog,
}) => {
  const { t } = useTranslation();
  const { expanded, sync, pending } = catalog;

  return (
    <>
      <div id="settings-account">
        <OAuthAccountCard oauthUser={oauthUser} />
        <HostQuotaRows store={hostQuotas} />
      </div>

      <div className="settings-row">
        <div className="settings-row-info">
          <div style={{ display: 'flex', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
            <span style={{ fontWeight: 510 }}>{t('settings.proxy_title')}</span>
            {proxyTestResult && (
              <span
                style={{
                  fontSize: 'var(--font-sm)',
                  fontWeight: 510,
                  color: PROXY_TONE_COLOR[proxyTestResult.tone],
                  display: 'flex',
                  alignItems: 'center',
                  gap: '6px',
                  whiteSpace: 'nowrap',
                }}
              >
                <span className={`status-dot status-dot-${proxyTestResult.tone}`} />
                <span>{proxyTestResult.text}</span>
              </span>
            )}
            {proxySaved && (
              <InlineNotice tone="success" role="status" dataTestId="proxy-saved">
                {t('settings.proxy_saved')}
              </InlineNotice>
            )}
            {proxyError && (
              <InlineNotice tone="error" role="alert" dataTestId="proxy-error">
                {proxyError}
              </InlineNotice>
            )}
          </div>
        </div>

        <div className="settings-input-group" style={{ maxWidth: '460px' }}>
          <input
            type="text"
            className="settings-input"
            value={proxyInput}
            disabled={savingProxy}
            onChange={(e) => setProxyInput(e.target.value)}
            placeholder={t('settings.proxy_placeholder')}
          />
          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={handleTestProxy}
            disabled={isTestingProxy}
          >
            {isTestingProxy ? <RotateCcw size={13} strokeWidth={1.5} className="icon-spin" /> : <Zap size={13} strokeWidth={1.5} />}
            <span>{isTestingProxy ? t('settings.testing_speed') : t('settings.test_speed')}</span>
          </button>
          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={handleSaveProxy}
            disabled={savingProxy}
          >
            <span>{t('settings.save_proxy')}</span>
          </button>
        </div>
      </div>

      <div className="settings-row" style={{ flexDirection: 'column', alignItems: 'stretch', gap: '8px' }}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '8px' }}>
          <div className="settings-row-info">
            <span style={{ fontWeight: 510 }}>{t('settings.catalog_sync_title')}</span>
          </div>
          <div style={{ display: 'flex', gap: '8px', alignItems: 'center' }}>
            <button
              type="button"
              className="btn-fluent btn-fill btn-compact"
              aria-expanded={expanded}
              onClick={() => catalog.setExpanded(!expanded)}
            >
              {expanded ? <ChevronUp size={13} strokeWidth={1.5} /> : <ChevronDown size={13} strokeWidth={1.5} />}
              <span>{expanded ? t('common.collapse') : t('common.expand')}</span>
            </button>
            <button
              type="button"
              className="btn-fluent btn-fill btn-compact"
              onClick={() => void sync.run()}
              disabled={pending}
            >
              {sync.pending === 'syncing' ? <RotateCcw size={13} strokeWidth={1.5} className="icon-spin" /> : <RefreshCw size={13} strokeWidth={1.5} />}
              <span>{sync.pending === 'syncing' ? t('settings.catalog_syncing') : t('settings.catalog_sync_now')}</span>
            </button>
          </div>
        </div>

        {expanded && (catalog.corrupt ? (
          <InlineNotice
            tone="error"
            role="alert"
            action={
              <button type="button" className="btn-fluent btn-fill btn-compact" disabled={pending} onClick={catalog.recover}>
                {t('settings.catalog_recover')}
              </button>
            }
          >
            {t('settings.catalog_corrupt')}
          </InlineNotice>
        ) : !catalog.readable ? (
          <InlineNotice tone="error" role="alert">{t('settings.catalog_load_failed')}</InlineNotice>
        ) : (
          <>
            {catalog.rows.length === 0 && <span>{t('settings.catalog_empty')}</span>}
            {catalog.rows.map(({ id, value }, index) => (
              <div key={id} className="settings-input-group" style={{ maxWidth: 'none' }}>
                <input
                  type="text"
                  className="settings-input"
                  disabled={pending}
                  value={value}
                  aria-label={t('settings.catalog_address', { index: index + 1 })}
                  onChange={(e) => catalog.change(id, e.target.value)}
                  placeholder="https://.../catalog.json"
                  spellCheck={false}
                />
                <button
                  type="button"
                  className="btn-fluent btn-fill btn-compact"
                  aria-label={t('settings.catalog_remove_source', { index: index + 1 })}
                  disabled={pending}
                  onClick={() => catalog.remove(id)}
                >
                  {t('settings.catalog_remove')}
                </button>
              </div>
            ))}
            {catalog.invalid && (
              <InlineNotice tone="error" role="alert">{t(catalog.invalid)}</InlineNotice>
            )}
            {catalog.confirming && (
              <InlineNotice tone="warning" role="status">{t('settings.catalog_warn_custom')}</InlineNotice>
            )}
            <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: '8px' }}>
              <button type="button" className="btn-fluent btn-fill btn-compact" disabled={pending} onClick={catalog.add}>
                {t('settings.catalog_add_source')}
              </button>
              <button
                type="button"
                className={catalog.confirming ? 'btn-fluent btn-danger btn-tinted btn-compact' : 'btn-fluent btn-fill btn-compact'}
                disabled={pending || !catalog.dirty || !!catalog.invalid}
                onClick={catalog.save}
              >
                {sync.pending === 'saving' ? t('settings.catalog_saving')
                  : catalog.confirming ? t('settings.catalog_confirm_save') : t('settings.catalog_save_btn')}
              </button>
              <button
                type="button"
                className="btn-fluent btn-fill btn-compact"
                disabled={pending || !catalog.canCancel}
                onClick={catalog.cancel}
              >
                {t('common.cancel')}
              </button>
            </div>
          </>
        ))}

        {sync.feedback && (
          <InlineNotice
            tone={sync.feedback.tone}
            role={sync.feedback.tone === 'error' ? 'alert' : 'status'}
          >
            {sync.feedback.text}
          </InlineNotice>
        )}
      </div>
    </>
  );
};
