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

export interface CatalogSyncFeedback {
  message: string;
  isError: boolean;
}

interface NetworkDataSectionProps {
  proxyInput: string;
  setProxyInput: (val: string) => void;
  isTestingProxy: boolean;
  proxyTestResult: {
    success: boolean;
    latency_ms: number;
    text: string;
  } | null;
  /** 保存代理失败的文案；成功不提示。 */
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
                  color: !proxyTestResult.success ? '#ef4444' : proxyTestResult.latency_ms < 400 ? '#10b981' : proxyTestResult.latency_ms < 1000 ? '#f59e0b' : '#ea580c',
                  display: 'flex',
                  alignItems: 'center',
                  gap: '6px',
                  whiteSpace: 'nowrap',
                }}
              >
                <span className={`status-dot ${!proxyTestResult.success ? 'status-dot-error' : proxyTestResult.latency_ms < 400 ? 'status-dot-success' : proxyTestResult.latency_ms < 1000 ? 'status-dot-warning' : 'status-dot-error'}`} />
                <span>{proxyTestResult.text}</span>
              </span>
            )}
            {proxyError && (
              <span
                data-testid="proxy-error"
                style={{
                  fontSize: 'var(--font-sm)',
                  color: 'var(--status-danger)',
                  fontWeight: 500,
                }}
              >
                {proxyError}
              </span>
            )}
          </div>
        </div>

        <div className="settings-input-group" style={{ maxWidth: '460px' }}>
          <input
            type="text"
            className="settings-input"
            value={proxyInput}
            onChange={(e) => setProxyInput(e.target.value)}
            placeholder={t('settings.proxy_placeholder')}
          />
          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={handleTestProxy}
            disabled={isTestingProxy}
          >
            {isTestingProxy ? <RotateCcw size={13} className="icon-spin" /> : <Zap size={13} />}
            <span>{isTestingProxy ? t('settings.testing_speed') : t('settings.test_speed')}</span>
          </button>
          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={handleSaveProxy}
          >
            <span>{t('settings.save_proxy')}</span>
          </button>
        </div>
      </div>

      <div className="settings-row" style={{ flexDirection: 'column', alignItems: 'stretch', gap: '10px' }}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '10px' }}>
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
              <span>{showAdvancedSource ? t('settings.catalog_collapse_btn') : t('settings.catalog_custom_btn')}</span>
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
          <span style={{ fontSize: 'var(--font-sm)', color: '#ef4444', fontWeight: 510 }}>
            {t('settings.catalog_warn_custom')}
          </span>
        )}

        {syncFeedback && (
          <span style={{ fontSize: 'var(--font-sm)', color: syncFeedback.isError ? '#ef4444' : '#10b981' }}>
            {syncFeedback.message}
          </span>
        )}
      </div>
    </>
  );
};
