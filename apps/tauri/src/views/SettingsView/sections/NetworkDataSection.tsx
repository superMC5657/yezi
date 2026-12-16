import React from 'react';
import { useTranslation } from 'react-i18next';
import {
  RotateCcw,
  Zap,
  ChevronUp,
  ChevronDown,
  RefreshCw,
} from 'lucide-react';
import { OAuthAccountCard } from '../../../components/OAuthAccountCard';
import { InlineNotice } from '../../../components/InlineNotice';
import type { FeedbackEntry } from '../../../components/useFeedbackState';

export type CatalogSyncFeedback = FeedbackEntry;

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
  proxyInput: string;
  proxySaved: boolean;
  savingProxy: boolean;
  setProxyInput: (val: string) => void;
  isTestingProxy: boolean;
  proxyTestResult: ProxyTestResult | null;
  proxyError: string | null;
  handleTestProxy: () => void;
  handleSaveProxy: () => void;
  catalogSourceUrl: string;
  setCatalogSourceUrl: (url: string) => void;
  isSyncingCatalog: boolean;
  syncFeedback: CatalogSyncFeedback | null;
  showAdvancedSource: boolean;
  setShowAdvancedSource: (show: boolean) => void;
  isCatalogSourceConfirming: boolean;
  setIsCatalogSourceConfirming: (confirming: boolean) => void;
  handleSyncCatalog: () => void;
  handleSaveCatalogSource: () => void;
}

export const NetworkDataSection: React.FC<NetworkDataSectionProps> = ({
  proxyInput,
  proxySaved,
  savingProxy,
  setProxyInput,
  isTestingProxy,
  proxyTestResult,
  proxyError,
  handleTestProxy,
  handleSaveProxy,
  catalogSourceUrl,
  setCatalogSourceUrl,
  isSyncingCatalog,
  syncFeedback,
  showAdvancedSource,
  setShowAdvancedSource,
  isCatalogSourceConfirming,
  setIsCatalogSourceConfirming,
  handleSyncCatalog,
  handleSaveCatalogSource,
}) => {
  const { t } = useTranslation();

  return (
    <>
      <div id="settings-account">
        <OAuthAccountCard />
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
              onClick={() => setShowAdvancedSource(!showAdvancedSource)}
            >
              {showAdvancedSource ? <ChevronUp size={13} strokeWidth={1.5} /> : <ChevronDown size={13} strokeWidth={1.5} />}
              <span>{showAdvancedSource ? t('common.collapse') : t('common.expand')}</span>
            </button>
            <button
              type="button"
              className="btn-fluent btn-fill btn-compact"
              onClick={handleSyncCatalog}
              disabled={isSyncingCatalog}
            >
              {isSyncingCatalog ? <RotateCcw size={13} strokeWidth={1.5} className="icon-spin" /> : <RefreshCw size={13} strokeWidth={1.5} />}
              <span>{isSyncingCatalog ? t('settings.catalog_syncing') : t('settings.catalog_sync_now')}</span>
            </button>
          </div>
        </div>

        {showAdvancedSource && (
          <div
            style={{
              display: 'flex',
              gap: '8px',
              alignItems: 'center',
            }}
          >
            <input
              type="text"
              className="settings-input"
              value={catalogSourceUrl}
              onChange={(e) => {
                setCatalogSourceUrl(e.target.value);
                setIsCatalogSourceConfirming(false);
              }}
              placeholder="https://.../catalog.json"
            />
            {isCatalogSourceConfirming ? (
              <>
                <button
                  type="button"
                  className="btn-fluent btn-danger btn-tinted btn-compact"
                  onClick={handleSaveCatalogSource}
                >
                  <span>{t('settings.catalog_confirm_switch')}</span>
                </button>
                <button
                  type="button"
                  className="btn-fluent btn-fill btn-compact"
                  onClick={() => setIsCatalogSourceConfirming(false)}
                >
                  <span>{t('common.cancel')}</span>
                </button>
              </>
            ) : (
              <button
                type="button"
                className="btn-fluent btn-fill btn-compact"
                onClick={handleSaveCatalogSource}
              >
                <span>{t('settings.catalog_save_btn')}</span>
              </button>
            )}
          </div>
        )}
        {isCatalogSourceConfirming && (
          <InlineNotice tone="warning" role="status">
            {t('settings.catalog_warn_custom')}
          </InlineNotice>
        )}

        {syncFeedback && (
          <InlineNotice
            tone={syncFeedback.tone}
            role={syncFeedback.tone === 'error' ? 'alert' : 'status'}
          >
            {syncFeedback.text}
          </InlineNotice>
        )}
      </div>
    </>
  );
};
