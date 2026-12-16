import React, { useState, useEffect } from 'react';
import { Search, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import '../i18n';
import { AppSettings } from '../types';
import { tauriApi } from '../services/api';
import { ViewShell } from './ViewShell';
import { AppearanceSection } from './SettingsView/sections/AppearanceSection';
import { UpdatesRulesSection } from './SettingsView/sections/UpdatesRulesSection';
import { StorageSection } from './SettingsView/sections/StorageSection';
import { NetworkDataSection, type ProxyTestResult } from './SettingsView/sections/NetworkDataSection';
import { DataManagementSection } from './SettingsView/sections/DataManagementSection';
import { AffinityPrivacyRow } from '../components/AffinityPrivacyRow';
import { useFeedbackState } from '../components/useFeedbackState';

function mirrorSetting(input: string): string {
  const value = input.trim();
  if (!value || value === 'direct') return 'direct';
  return value.includes('://') ? value : 'https://' + value;
}

interface SettingsSectionProps {
  title: string;
  children: React.ReactNode;
}

const SettingsSection: React.FC<SettingsSectionProps> = ({ title, children }) => (
  <div className="settings-section">
    <div className="settings-section-eyebrow">
      <span>{title}</span>
    </div>
    <div className="settings-group">{children}</div>
  </div>
);

interface SettingsViewProps {
  onSelectMirror: (id: string) => Promise<void>;
  theme: 'light' | 'dark' | 'system';
  onSetTheme: (theme: 'light' | 'dark' | 'system') => void;
  settings: AppSettings;
  onUpdateSetting: <K extends keyof AppSettings>(key: K, value: AppSettings[K]) => void;
  installedCount: number;
  updateRulesCount: number;
  onOpenRules: () => void;
}

export const SettingsView: React.FC<SettingsViewProps> = ({
  onSelectMirror,
  theme,
  onSetTheme,
  settings,
  onUpdateSetting,
  installedCount,
  updateRulesCount,
  onOpenRules,
}) => {
  const { t } = useTranslation();
  const currentTheme = theme || settings.theme;
  const [proxyInput, setProxyInput] = useState<string>(() => {
    const act = settings.active_mirror;
    if (!act || act === 'direct') return '';
    return act;
  });
  const editingMirror = React.useRef(false);
  const mirrorRevision = React.useRef(0);
  const [isTestingProxy, setIsTestingProxy] = useState(false);
  const [proxyTestResult, setProxyTestResult] = useState<ProxyTestResult | null>(null);
  const [proxySaved, setProxySaved] = useState(false);
  const [savingProxy, setSavingProxy] = useState(false);
  const [proxyError, setProxyError] = useState<string | null>(null);

  const [catalogSourceUrl, setCatalogSourceUrl] = useState(
    settings.catalog_source_url || ''
  );

  useEffect(() => {
    if (settings.catalog_source_url) {
      setCatalogSourceUrl(settings.catalog_source_url);
    }
  }, [settings.catalog_source_url]);
  const [showAdvancedSource, setShowAdvancedSource] = useState(false);
  const [isCatalogSourceConfirming, setIsCatalogSourceConfirming] = useState(false);

  const [isSyncingCatalog, setIsSyncingCatalog] = useState(false);
  const {
    feedback: syncFeedback,
    showSuccess: showSyncSuccess,
    showError: showSyncError,
    clear: clearSyncFeedback,
  } = useFeedbackState({ successDurationMs: 5000 });

  const handleSyncCatalog = async () => {
    setIsSyncingCatalog(true);
    clearSyncFeedback();
    try {
      const res = await tauriApi.syncCatalog(true);
      showSyncSuccess(res.message);
      window.dispatchEvent(new CustomEvent('yezi:catalog-synced'));
      // 同步可能触发转正归档：通知 customApps 重载，收录页/计数立即跟随（无需重启）。
      window.dispatchEvent(new CustomEvent('yezi:custom-apps-changed'));
    } catch (e) {
      showSyncError(t('settings.catalog_sync_failed', { error: String(e) }));
    } finally {
      setIsSyncingCatalog(false);
    }
  };

  useEffect(() => {
    if (editingMirror.current) return;
    mirrorRevision.current++;
    setProxyTestResult(null);
    const active = settings.active_mirror;
    setProxyInput(active && active !== 'direct' ? active : '');
  }, [settings.active_mirror]);

  const handleTestProxy = async () => {
    const testedRevision = mirrorRevision.current;
    setIsTestingProxy(true);
    setProxyTestResult(null);
    try {
      const mirror = mirrorSetting(proxyInput);
      const res = await tauriApi.testProxy(mirror === 'direct' ? undefined : mirror);
      if (testedRevision !== mirrorRevision.current) return;
      if (res.success) {
        const isHighLatency = res.latency_ms >= 400;
        const tone = isHighLatency ? 'warning' : 'success';
        const statusText =
          isHighLatency ? t('settings.test_latency_slow') : t('settings.test_latency_ok');
        setProxyTestResult({
          tone,
          text: `${res.latency_ms} ms (${statusText})`,
        });
      } else {
        setProxyTestResult({
          tone: 'error',
          text: res.message || t('settings.test_latency_timeout'),
        });
      }
    } catch (e) {
      if (testedRevision !== mirrorRevision.current) return;
      setProxyTestResult({
        tone: 'error',
        text: t('settings.test_failed', { error: String(e) }),
      });
    } finally {
      setIsTestingProxy(false);
    }
  };

  const handleSaveProxy = async () => {
    if (savingProxy) return;
    setSavingProxy(true);
    setProxyError(null);
    setProxySaved(false);
    const mirror = mirrorSetting(proxyInput);
    try {
      await onSelectMirror(mirror);
      editingMirror.current = false;
      mirrorRevision.current++;
      setProxyTestResult(null);
      setProxyInput(mirror === 'direct' ? '' : mirror);
      setProxySaved(true);
    } catch (e) {
      setProxyError(t('settings.proxy_save_failed', { error: String(e) }));
    } finally {
      setSavingProxy(false);
    }
  };

  const handleSelectFontSize = (id: AppSettings['font_size']) => onUpdateSetting('font_size', id);
  const handleSelectLanguage = (lng: 'zh-CN' | 'en-US') => onUpdateSetting('language', lng);
  const handleSelectUiScale = (scale: AppSettings['ui_scale']) => onUpdateSetting('ui_scale', scale);
  const handleSelectUpdateFrequency = (id: AppSettings['update_frequency']) => onUpdateSetting('update_frequency', id);
  // 关注更新的应用内提醒频率（每次启动 / 每天），经 user_settings 持久化
  const handleSelectWatchFrequency = (id: 'startup' | 'daily') => onUpdateSetting('watch_notify_frequency', id);

  // 信任阻尼：切换至非默认（自定义）收录源将替换受信任的目录，
  // 属于敏感破坏性操作，必须经过二次显式确认。保存为空值（即恢复官方默认源流）立即生效。
  const stagedCatalogUrl = catalogSourceUrl.trim();
  const isCustomCatalogSourceChange =
    stagedCatalogUrl.length > 0 && stagedCatalogUrl !== (settings.catalog_source_url || '').trim();

  const handleSaveCatalogSource = () => {
    if (isCustomCatalogSourceChange && !isCatalogSourceConfirming) {
      setIsCatalogSourceConfirming(true);
      return;
    }
    onUpdateSetting('catalog_source_url', stagedCatalogUrl);
    setIsCatalogSourceConfirming(false);
  };

  const [settingsSearch, setSettingsSearch] = useState('');
  const query = settingsSearch.trim().toLowerCase();
  const matchGroup = (keywords: string[]) => {
    if (!query) return true;
    return keywords.some((k) => k.toLowerCase().includes(query));
  };

  const showAppearance = matchGroup([
    t('settings.appearance'),
    t('settings.theme_mode'),
    t('settings.theme_light'),
    t('settings.theme_dark'),
    t('settings.theme_system'),
    t('settings.language_title'),
    t('settings.ui_scale'),
    t('settings.font_size'),
    '外观', '主题', '语言', '缩放', '字号', '明亮', '暗黑', '跟随系统',
    'theme', 'light', 'dark', 'system', 'language', 'scale', 'font', 'appearance',
  ]);

  const showUpdates = matchGroup([
    t('settings.updates_rules'),
    t('settings.update_frequency'),
    t('settings.watch_notify_frequency'),
    t('settings.rules_title'),
    '更新', '规则', '频率', '客户端', '检查更新', '提醒', '屏蔽', '隐藏', '忽略',
    'update', 'rules', 'client', 'notify', 'frequency', 'ignore',
  ]);

  const showStorage = matchGroup([
    t('settings.storage_paths'),
    t('settings.download_dir'),
    t('settings.portable_dir'),
    t('settings.custom_scan_dirs'),
    '存储', '安装', '下载', '便携', '路径', '目录', '浏览', '扫描', '自定义',
    'download', 'portable', 'storage', 'path', 'dir', 'browse', 'scan', 'custom',
  ]);

  const showNetwork = matchGroup([
    t('settings.network_data'),
    t('settings.proxy_title'),
    t('settings.catalog_sync_title'),
    '网络', '代理', '镜像', '加速', '源', '清单', '收录', '测试', '延迟', '直连', '账号', '登录', '配额',
    'proxy', 'mirror', 'catalog', 'oauth', 'github', 'network', 'account', 'token', 'latency',
  ]);

  const showAffinity = matchGroup([
    t('settings.affinity_profile'),
    t('affinity_privacy.title'),
    t('affinity_privacy.interests_title'),
    '画像', '推荐', '偏好', '隐私', 'GitHub', 'Stars', 'Forks', '兴趣', '方向', '重新选择', '语言', '分类',
    'profile', 'affinity', 'recommendation', 'personalized', 'privacy', 'interests', 'directions', 'reselect',
  ]);

  const showData = matchGroup([
    t('settings.data_management'),
    t('settings.export_and_backup_title'),
    t('settings.export_apps'),
    t('settings.export_user_data'),
    t('settings.import_user_data'),
    t('zlog.export'),
    '数据', '管理', '备份', '恢复', '导出', '导入', '日志', '清单',
    'data', 'export', 'backup', 'logs', 'restore',
  ]);

  return (
    <ViewShell viewClass="settings-view">
      <div className="settings-header-bar">
        <div className="settings-breadcrumb">
          <span className="settings-breadcrumb-root">{t('nav.items.settings')}</span>
          <span className="settings-breadcrumb-sep">/</span>
          <span className="settings-breadcrumb-current">{t('settings.general_preferences')}</span>
        </div>
        <div className="settings-header-search">
          <Search size={12} strokeWidth={1.5} />
          <input
            type="text"
            value={settingsSearch}
            onChange={(e) => setSettingsSearch(e.target.value)}
            placeholder={t('settings.search_placeholder')}
          />
          {settingsSearch && (
            <button
              type="button"
              className="settings-search-clear"
              onClick={() => setSettingsSearch('')}
              title={t('settings.search_clear')}
              aria-label={t('settings.search_clear')}
            >
              <X size={12} strokeWidth={1.5} />
            </button>
          )}
        </div>
      </div>

      {showAppearance && (
        <SettingsSection title={t('settings.appearance')}>
          <AppearanceSection
            currentTheme={currentTheme}
            language={settings.language}
            uiScale={settings.ui_scale}
            fontSize={settings.font_size}
            onSelectTheme={onSetTheme}
            onSelectLanguage={handleSelectLanguage}
            onSelectUiScale={handleSelectUiScale}
            onSelectFontSize={handleSelectFontSize}
          />
        </SettingsSection>
      )}

      {showUpdates && (
        <SettingsSection title={t('settings.updates_rules')}>
          <UpdatesRulesSection
            updateFrequency={settings.update_frequency}
            watchNotifyFrequency={settings.watch_notify_frequency}
            updateRulesCount={updateRulesCount}
            onSelectUpdateFrequency={handleSelectUpdateFrequency}
            onSelectWatchFrequency={handleSelectWatchFrequency}
            onOpenRules={onOpenRules}
          />
        </SettingsSection>
      )}

      {showStorage && (
        <SettingsSection title={t('settings.storage_paths')}>
          <StorageSection
            downloadDir={settings.download_dir}
            portableDir={settings.portable_dir}
            onUpdateSetting={onUpdateSetting}
          />
        </SettingsSection>
      )}

      {showNetwork && (
        <SettingsSection title={t('settings.network_data')}>
          <NetworkDataSection
            proxyInput={proxyInput}
            setProxyInput={(value) => {
              editingMirror.current = true;
              mirrorRevision.current++;
              setProxyInput(value);
              setProxySaved(false);
              setProxyError(null);
              setProxyTestResult(null);
            }}
            proxySaved={proxySaved}
            savingProxy={savingProxy}
            isTestingProxy={isTestingProxy}
            proxyTestResult={proxyTestResult}
            proxyError={proxyError}
            handleTestProxy={handleTestProxy}
            handleSaveProxy={handleSaveProxy}
            catalogSourceUrl={catalogSourceUrl}
            setCatalogSourceUrl={setCatalogSourceUrl}
            isSyncingCatalog={isSyncingCatalog}
            syncFeedback={syncFeedback}
            showAdvancedSource={showAdvancedSource}
            setShowAdvancedSource={setShowAdvancedSource}
            isCatalogSourceConfirming={isCatalogSourceConfirming}
            setIsCatalogSourceConfirming={setIsCatalogSourceConfirming}
            handleSyncCatalog={handleSyncCatalog}
            handleSaveCatalogSource={handleSaveCatalogSource}
          />
        </SettingsSection>
      )}

      {showAffinity && (
        <SettingsSection title={t('settings.affinity_profile')}>
          <div id="settings-affinity">
            <AffinityPrivacyRow />
          </div>
        </SettingsSection>
      )}

      {showData && (
        <SettingsSection title={t('settings.data_management')}>
          <DataManagementSection installedCount={installedCount} />
        </SettingsSection>
      )}

      {!showAppearance && !showUpdates && !showStorage && !showNetwork && !showAffinity && !showData && (
        <div style={{ textAlign: 'center', padding: '40px 0', color: 'var(--text-tertiary)' }}>
          {t('settings.search_no_results')}
        </div>
      )}
    </ViewShell>
  );
};
