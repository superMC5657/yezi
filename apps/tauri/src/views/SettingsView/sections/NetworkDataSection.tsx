import type { QuotaStore } from '../../../app/hooks/useHostQuotas';
import React from 'react';
import { useTranslation } from 'react-i18next';
import { RotateCcw, Zap, RefreshCw, Trash2 } from 'lucide-react';
import { HostQuotaRows } from '../../../components/HostQuotaRows';
import { OAuthAccountCard } from '../../../components/OAuthAccountCard';
import { InlineNotice } from '../../../components/InlineNotice';
import { SettingsDisclosure, SettingsIconButton, SettingsRow } from '../../../components/SettingsRow';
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
  /** 输入内容与已保存的镜像不同时才显示保存按钮。 */
  proxyDirty: boolean;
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
  proxyDirty,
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

      <SettingsRow
        title={t('settings.proxy_title')}
        hint={t('settings.proxy_hint')}
        status={(proxyTestResult || proxySaved || proxyError) && (
          <>
            {proxyTestResult && (
              <span className="settings-row-note" style={{ color: PROXY_TONE_COLOR[proxyTestResult.tone] }}>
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
          </>
        )}
      >
        <div className="settings-field">
          <input
            type="text"
            className="settings-input"
            aria-label={t('settings.proxy_title')}
            value={proxyInput}
            disabled={savingProxy}
            onChange={(e) => setProxyInput(e.target.value)}
            placeholder={t('settings.proxy_placeholder')}
            spellCheck={false}
          />
          {proxyDirty && (
            <button
              type="button"
              className="btn-fluent btn-ghost btn-compact"
              onClick={handleSaveProxy}
              disabled={savingProxy}
            >
              {t('settings.save_proxy')}
            </button>
          )}
          <SettingsIconButton
            label={isTestingProxy ? t('settings.testing_speed') : t('settings.test_speed')}
            onClick={handleTestProxy}
            disabled={isTestingProxy}
          >
            {isTestingProxy ? <RotateCcw strokeWidth={1.5} className="icon-spin" /> : <Zap strokeWidth={1.5} />}
          </SettingsIconButton>
        </div>
      </SettingsRow>

      <SettingsRow
        title={t('settings.catalog_sync_title')}
        status={sync.feedback && (
          <InlineNotice
            tone={sync.feedback.tone}
            role={sync.feedback.tone === 'error' ? 'alert' : 'status'}
          >
            {sync.feedback.text}
          </InlineNotice>
        )}
        details={expanded && (catalog.corrupt ? (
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
            {catalog.rows.length === 0 && <span className="settings-row-note">{t('settings.catalog_empty')}</span>}
            {catalog.rows.map(({ id, value }, index) => (
              <div key={id} className="settings-field">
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
                <SettingsIconButton
                  label={t('settings.catalog_remove_source', { index: index + 1 })}
                  title={t('settings.catalog_remove')}
                  disabled={pending}
                  onClick={() => catalog.remove(id)}
                >
                  <Trash2 strokeWidth={1.5} />
                </SettingsIconButton>
              </div>
            ))}
            {catalog.invalid && (
              <InlineNotice tone="error" role="alert">{t(catalog.invalid)}</InlineNotice>
            )}
            {catalog.confirming && (
              <InlineNotice tone="warning" role="status">{t('settings.catalog_warn_custom')}</InlineNotice>
            )}
            <div className="settings-row-actions">
              <button type="button" className="btn-fluent btn-fill btn-compact" disabled={pending} onClick={catalog.add}>
                {t('settings.catalog_add_source')}
              </button>
              {(catalog.dirty || catalog.canCancel) && (
                <>
                  <button
                    type="button"
                    className="btn-fluent btn-fill btn-compact"
                    disabled={pending || !catalog.canCancel}
                    onClick={catalog.cancel}
                  >
                    {t('common.cancel')}
                  </button>
                  <button
                    type="button"
                    className={catalog.confirming ? 'btn-fluent btn-danger btn-tinted btn-compact' : 'btn-fluent btn-primary btn-compact'}
                    disabled={pending || !catalog.dirty || !!catalog.invalid}
                    onClick={catalog.save}
                  >
                    {sync.pending === 'saving' ? t('settings.catalog_saving')
                      : catalog.confirming ? t('settings.catalog_confirm_save') : t('settings.catalog_save_btn')}
                  </button>
                </>
              )}
            </div>
          </>
        ))}
      >
        <SettingsIconButton
          label={sync.pending === 'syncing' ? t('settings.catalog_syncing') : t('settings.catalog_sync_now')}
          onClick={() => void sync.run()}
          disabled={pending}
        >
          {sync.pending === 'syncing'
            ? <RotateCcw strokeWidth={1.5} className="icon-spin" />
            : <RefreshCw strokeWidth={1.5} />}
        </SettingsIconButton>
        <SettingsDisclosure open={expanded} onToggle={() => catalog.setExpanded(!expanded)} />
      </SettingsRow>
    </>
  );
};
