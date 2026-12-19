import React, { useId, useMemo, useState } from 'react';
import { CountLabel } from './CountBadge';
import { ModalShell } from './ModalShell';
import { ModalHeader } from './ModalHeader';
import {
  Plus,
  ChevronUp,
  Lock,
  EyeOff,
  Eye,
  SkipForward,
  ShieldAlert,
  Search,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import '../i18n';
import { AppSummary, InstalledApp, UpdateItem, UpdateRule, WatchDismissedEntry } from '../types';
import { SegmentedControl } from './SegmentedControl';
import { EmptyState } from './EmptyState';
import { AppIconFrame } from './AppIconFrame';
import { InlineNotice } from './InlineNotice';
import { useFeedbackState } from './useFeedbackState';
import { normalizeId } from '../services/normalizeId';
import { resolveAppIconInfo, resolveInstalledAppName, stripVersionPrefix } from '../utils/appHelper';

interface RulesManagerModalProps {
  isOpen: boolean;
  onClose: () => void;
  updateRules: UpdateRule[];
  installedApps?: InstalledApp[];
  apps?: AppSummary[];
  /** 可用更新索引（小写 app_id → 更新项，含隐藏应用）：规则行据此提供「跳过版本」。 */
  updatesById?: ReadonlyMap<string, UpdateItem>;
  onClearRuleSkip: (appId: string) => Promise<boolean | void>;
  onToggleRuleFrozen: (appId: string, isFrozen: boolean) => Promise<boolean | void>;
  onToggleRuleHidden: (appId: string, isHidden: boolean) => Promise<boolean | void>;
  onSkipVersion?: (appId: string, version: string) => Promise<boolean | void>;
  /** 已确认（「知道了」）的关注提醒，在「关注已读」签下列出，可恢复为待处理提醒。 */
  dismissedWatches?: WatchDismissedEntry[];
  onRestoreWatch?: (appId: string) => Promise<void>;
}

type RulesTab = 'all' | 'skipped' | 'frozen' | 'hidden' | 'watch';

export const RulesManagerModal: React.FC<RulesManagerModalProps> = ({
  isOpen,
  onClose,
  updateRules,
  installedApps = [],
  apps = [],
  updatesById = new Map(),
  onClearRuleSkip,
  onToggleRuleFrozen,
  onToggleRuleHidden,
  onSkipVersion,
  dismissedWatches = [],
  onRestoreWatch,
}) => {
  const { t, i18n } = useTranslation();
  const [rulesTab, setRulesTab] = useState<RulesTab>('all');
  const [filterQuery, setFilterQuery] = useState('');

  // 新增规则表单状态
  const [isAddOpen, setIsAddOpen] = useState(false);
  const [selectedAppId, setSelectedAppId] = useState<string>('');
  const [customAppId, setCustomAppId] = useState<string>('');
  const [ruleType, setRuleType] = useState<'frozen' | 'hidden' | 'skip'>('frozen');
  const [skipVersion, setSkipVersion] = useState('');
  const [isSubmitting, setIsSubmitting] = useState(false);
  const { feedback: notice, showSuccess, showError } = useFeedbackState({ successDurationMs: 3000 });
  const titleId = useId();

  if (!isOpen) return null;

  const handleCreateRule = async () => {
    const finalAppId = (selectedAppId === '__custom__' || !selectedAppId ? customAppId : selectedAppId).trim();
    if (!finalAppId) {
      showError(t('rules.notice_select_app'));
      return;
    }

    setIsSubmitting(true);
    try {
      if (ruleType === 'frozen') {
        if ((await onToggleRuleFrozen(finalAppId, true)) === false) return;
        showSuccess(t('rules.notice_frozen_success', { id: finalAppId }));
      } else if (ruleType === 'hidden') {
        if ((await onToggleRuleHidden(finalAppId, true)) === false) return;
        showSuccess(t('rules.notice_hidden_success', { id: finalAppId }));
      } else if (ruleType === 'skip') {
        if (updateRules.some((r) => r.is_frozen && normalizeId(r.app_id) === normalizeId(finalAppId))) {
          showError(t('rules.notice_skip_frozen', { id: finalAppId }));
          setIsSubmitting(false);
          return;
        }
        if (!skipVersion.trim()) {
          showError(t('rules.notice_input_skip_version'));
          setIsSubmitting(false);
          return;
        }
        if (onSkipVersion) {
          if ((await onSkipVersion(finalAppId, skipVersion.trim())) === false) return;
          showSuccess(t('rules.notice_skip_success', { id: finalAppId, version: skipVersion.trim() }));
        }
      }
      setIsAddOpen(false);
      setSelectedAppId('');
      setCustomAppId('');
      setSkipVersion('');
    } catch (err) {
      showError(t('rules.notice_save_failed', { error: String(err) }));
    } finally {
      setIsSubmitting(false);
    }
  };

  const formatRuleDate = (updatedAt: number) => {
    if (!updatedAt) return t('rules.recent_set');
    // 时间戳单位自适应：以 1e11（~1973年毫秒）区分秒级（~1.7e9）与毫秒级（~1.7e12）
    const ms = updatedAt > 1e11 ? updatedAt : updatedAt * 1000;
    return new Date(ms).toLocaleString(i18n.language || 'zh-CN', {
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
    });
  };

  const { catalogById, catalogByCanonicalId, installedByCanonicalId } = useMemo(() => {
    const byId = new Map<string, AppSummary>();
    const byCanonical = new Map<string, AppSummary>();
    const installed = new Map<string, InstalledApp>();
    for (const row of apps) {
      const raw = row.id.toLowerCase();
      const canonical = normalizeId(row.id);
      if (!byId.has(raw)) byId.set(raw, row);
      if (!byCanonical.has(canonical)) byCanonical.set(canonical, row);
    }
    for (const row of installedApps) {
      const canonical = normalizeId(row.app_id);
      if (!installed.has(canonical)) installed.set(canonical, row);
    }
    return { catalogById: byId, catalogByCanonicalId: byCanonical, installedByCanonicalId: installed };
  }, [apps, installedApps]);

  const resolveIdentity = (appId: string) => {
    const idNorm = normalizeId(appId);
    const matchedApp = installedByCanonicalId.get(idNorm);
    const catalogApp = catalogByCanonicalId.get(idNorm);
    const iconInfo = resolveAppIconInfo(catalogApp?.id || appId, catalogById, matchedApp?.icon);
    const displayName = matchedApp
      ? resolveInstalledAppName(matchedApp, catalogById)
      : (catalogApp?.name || appId);
    return { iconInfo, displayName, showId: Boolean(matchedApp) || appId !== displayName };
  };

  const query = filterQuery.trim().toLowerCase();
  const matchesQuery = (appId: string, displayName: string) =>
    !query || appId.toLowerCase().includes(query) || displayName.toLowerCase().includes(query);

  const queryMatchedRules = updateRules
    .map((rule) => ({ rule, ...resolveIdentity(rule.app_id) }))
    .filter(({ rule, displayName }) => matchesQuery(rule.app_id, displayName));

  const queryMatchedWatches = dismissedWatches
    .map((entry) => ({ entry, ...resolveIdentity(entry.app_id) }))
    .filter(({ entry, displayName }) => matchesQuery(entry.app_id, displayName));

  const filteredRules = queryMatchedRules.filter(({ rule }) => {
    if (rulesTab === 'watch') return false;
    if (rulesTab === 'skipped') return Boolean(rule.skipped_version);
    if (rulesTab === 'frozen') return rule.is_frozen;
    if (rulesTab === 'hidden') return rule.is_hidden;
    return true;
  });

  const filteredWatches = rulesTab === 'all' || rulesTab === 'watch' ? queryMatchedWatches : [];

  const totalCount = updateRules.length + dismissedWatches.length;
  const tabAllCount = queryMatchedRules.length + queryMatchedWatches.length;
  const tabSkippedCount = queryMatchedRules.filter(({ rule }) => Boolean(rule.skipped_version)).length;
  const tabFrozenCount = queryMatchedRules.filter(({ rule }) => rule.is_frozen).length;
  const tabHiddenCount = queryMatchedRules.filter(({ rule }) => rule.is_hidden).length;
  const tabWatchCount = queryMatchedWatches.length;

  return (
    <ModalShell
      layer="top"
      onClose={onClose}
      ariaLabelledBy={titleId}
      panelStyle={{
        height: 'min(640px, 86vh, calc(100% - 32px))',
      }}
    >
      <ModalHeader
        titleId={titleId}
        title={t('rules.title')}
        onClose={onClose}
        closeLabel={t('rules.close_modal')}
        actions={
          <button
            type="button"
            className={`btn-fluent btn-compact ${isAddOpen ? 'btn-secondary' : 'btn-primary'}`}
            onClick={() => setIsAddOpen(!isAddOpen)}
          >
            {isAddOpen ? (
              <>
                <ChevronUp size={13} strokeWidth={1.5} />
                <span>{t('rules.collapse_add')}</span>
              </>
            ) : (
              <>
                <Plus size={13} strokeWidth={1.5} />
                <span>{t('rules.add_rule')}</span>
              </>
            )}
          </button>
        }
      />

      {/* 可折叠的手动添加规则表单 */}
      {isAddOpen && (
        <div className="modal-section modal-section-subtle rules-add-form">
          <div className="modal-section-title">
            <Plus size={14} strokeWidth={1.5} />
            <span>{t('rules.form_manual_title')}</span>
          </div>

          {/* 目标应用选择行 */}
          <div className="modal-field">
            <label className="modal-field-label">{t('rules.form_step_target')}</label>
            <div className="modal-field-row">
              {installedApps.length > 0 && (
                <select
                  className="select-fluent rules-target-select"
                  value={selectedAppId}
                  onChange={(e) => setSelectedAppId(e.target.value)}
                >
                  <option value="">{t('rules.form_select_installed', { count: installedApps.length })}</option>
                  {installedApps.map((a) => (
                    <option key={a.app_id} value={a.app_id}>
                      {a.app_name} (ID: {a.app_id}{a.version.trim() ? ` · v${stripVersionPrefix(a.version)}` : ''})
                    </option>
                  ))}
                  <option value="__custom__">{t('rules.form_custom_input')}</option>
                </select>
              )}

              {(selectedAppId === '__custom__' || installedApps.length === 0 || !selectedAppId) && (
                <input
                  type="text"
                  className="settings-input rules-target-input"
                  placeholder={t('rules.form_custom_input_placeholder')}
                  value={customAppId}
                  onChange={(e) => setCustomAppId(e.target.value)}
                />
              )}
            </div>
          </div>

          {/* 规则策略类型 */}
          <div className="modal-field">
            <label className="modal-field-label">{t('rules.form_step_action')}</label>
            <SegmentedControl
              value={ruleType}
              onChange={(val) => setRuleType(val as 'frozen' | 'hidden' | 'skip')}
              style={{ alignSelf: 'flex-start' }}
              options={[
                {
                  value: 'frozen',
                  label: (
                    <span className="modal-icon-label">
                      <Lock size={12} strokeWidth={1.5} />
                      <span>{t('rules.form_type_frozen')}</span>
                    </span>
                  ),
                },
                {
                  value: 'hidden',
                  label: (
                    <span className="modal-icon-label">
                      <EyeOff size={12} strokeWidth={1.5} />
                      <span>{t('rules.form_type_hidden')}</span>
                    </span>
                  ),
                },
                {
                  value: 'skip',
                  label: (
                    <span className="modal-icon-label">
                      <SkipForward size={12} strokeWidth={1.5} />
                      <span>{t('rules.form_type_skip')}</span>
                    </span>
                  ),
                },
              ]}
            />

            {ruleType === 'skip' && (
              <input
                type="text"
                className="settings-input rules-skip-version-input"
                placeholder={t('rules.form_skip_version_placeholder')}
                value={skipVersion}
                onChange={(e) => setSkipVersion(e.target.value)}
              />
            )}
          </div>

          {/* 操作按钮 */}
          <div className="rules-form-actions">
            <button
              type="button"
              className="btn-fluent btn-secondary"
              onClick={() => {
                setIsAddOpen(false);
                setSelectedAppId('');
                setCustomAppId('');
              }}
            >
              {t('rules.cancel')}
            </button>
            <button
              type="button"
              className="btn-fluent btn-primary"
              onClick={handleCreateRule}
              disabled={isSubmitting}
            >
              {isSubmitting ? t('rules.form_saving') : t('rules.confirm_add')}
            </button>
          </div>
        </div>
      )}

      {/* 过滤工具栏 */}
      <div className="modal-toolbar">
        <SegmentedControl
          value={rulesTab}
          onChange={(val) => setRulesTab(val as RulesTab)}
          size="compact"
          options={[
            {
              value: 'all',
              label: (
                <CountLabel
                  label={t('rules.tab_all_short')}
                  count={tabAllCount}
                  active={rulesTab === 'all'}
                />
              ),
            },
            {
              value: 'skipped',
              label: (
                <CountLabel
                  icon={<SkipForward size={11} strokeWidth={1.5} />}
                  label={t('rules.tab_skipped_short')}
                  count={tabSkippedCount}
                  active={rulesTab === 'skipped'}
                />
              ),
            },
            {
              value: 'frozen',
              label: (
                <CountLabel
                  icon={<Lock size={11} strokeWidth={1.5} />}
                  label={t('rules.tab_frozen_short')}
                  count={tabFrozenCount}
                  active={rulesTab === 'frozen'}
                />
              ),
            },
            {
              value: 'hidden',
              label: (
                <CountLabel
                  icon={<EyeOff size={11} strokeWidth={1.5} />}
                  label={t('rules.tab_hidden_short')}
                  count={tabHiddenCount}
                  active={rulesTab === 'hidden'}
                />
              ),
            },
            {
              value: 'watch',
              label: (
                <CountLabel
                  icon={<Eye size={11} strokeWidth={1.5} />}
                  label={t('rules.tab_watch_short')}
                  count={tabWatchCount}
                  active={rulesTab === 'watch'}
                />
              ),
            },
          ]}
        />

        <div className="fluent-input-search modal-toolbar-search">
          <Search size={13} strokeWidth={1.5} />
          <input
            type="text"
            placeholder={t('rules.search_placeholder')}
            value={filterQuery}
            onChange={(e) => setFilterQuery(e.target.value)}
          />
        </div>
      </div>

      {/* 规则列表内容区 */}
      <div
        className="modal-scroll-area rules-list-area"
      >
        {filteredRules.length === 0 && filteredWatches.length === 0 ? (
          <EmptyState
            icon={<ShieldAlert size={40} strokeWidth={1.5} />}
            style={{ flex: 1 }}
            title={totalCount === 0 ? t('rules.empty_no_rules') : t('rules.empty_filtered')}
            action={
              totalCount === 0 && !isAddOpen ? (
                <button
                  type="button"
                  className="btn-fluent btn-primary"
                  onClick={() => setIsAddOpen(true)}
                >
                  <Plus size={14} strokeWidth={1.5} />
                  <span>{t('rules.add_first_rule')}</span>
                </button>
              ) : undefined
            }
          />
        ) : (
          <div className="fluent-list-container">
            {filteredRules.map(({ rule, iconInfo, displayName, showId }) => {
              const skipLabel = rule.skipped_version
                ? t('rules.badge_skipped', { version: rule.skipped_version })
                : '';
              // 已锁定的应用不检测更新，不会出现在快照里
              const pendingUpdate = updatesById.get(normalizeId(rule.app_id));
              return (
                <div key={rule.app_id} className="fluent-list-row rules-row">
                  <AppIconFrame
                    icon={iconInfo.icon}
                    name={displayName}
                    appId={rule.app_id}
                    size="md"
                  />
                  <div className="rules-row-info">
                    <div className="rules-row-title">
                      <span className="rules-row-name" title={displayName}>{displayName}</span>
                      {showId && (
                        <span className="rules-row-id text-mono" title={rule.app_id}>{rule.app_id}</span>
                      )}
                    </div>
                    <div className="rules-row-meta">
                      {rule.skipped_version && (
                        <span className="app-tag app-tag-skipped rules-row-tag" title={skipLabel}>
                          <SkipForward size={10} strokeWidth={1.5} />
                          <span>{skipLabel}</span>
                        </span>
                      )}
                      {rule.is_frozen && (
                        <span className="app-tag app-tag-locked rules-row-tag">
                          <Lock size={10} strokeWidth={1.5} />
                          <span>{t('rules.badge_frozen')}</span>
                        </span>
                      )}
                      {rule.is_hidden && (
                        <span className="app-tag app-tag-hidden rules-row-tag">
                          <EyeOff size={10} strokeWidth={1.5} />
                          <span>{t('rules.badge_hidden')}</span>
                        </span>
                      )}
                      <span className="rules-row-date">
                        {t('rules.effective_at', { date: formatRuleDate(rule.updated_at) })}
                      </span>
                    </div>
                  </div>

                  <div className="rules-row-actions">
                    {pendingUpdate && onSkipVersion && (
                      <button
                        type="button"
                        className="btn-fluent btn-secondary btn-sm"
                        title={t('rules.skip_version_title', { version: pendingUpdate.latest_version })}
                        onClick={async () => {
                          try {
                            if ((await onSkipVersion(rule.app_id, pendingUpdate.latest_version)) === false) return;
                            showSuccess(t('rules.notice_skip_success', { id: rule.app_id, version: pendingUpdate.latest_version }));
                          } catch (err) {
                            showError(t('rules.notice_save_failed', { error: String(err) }));
                          }
                        }}
                      >
                        {t('rules.skip_version')}
                      </button>
                    )}
                    {rule.skipped_version && (
                      <button
                        type="button"
                        className="btn-fluent btn-secondary btn-sm"
                        onClick={async () => {
                          try {
                            if ((await onClearRuleSkip(rule.app_id)) === false) return;
                            showSuccess(t('rules.restore_notice_success', { id: rule.app_id }));
                          } catch (err) {
                            showError(t('rules.notice_save_failed', { error: String(err) }));
                          }
                        }}
                      >
                        {t('rules.restore_reminder')}
                      </button>
                    )}
                    <button
                      type="button"
                      className="btn-fluent btn-secondary btn-sm"
                      onClick={async () => {
                        try {
                          if ((await onToggleRuleFrozen(rule.app_id, !rule.is_frozen)) === false) return;
                          showSuccess(rule.is_frozen ? t('rules.unlock_notice_success', { id: rule.app_id }) : t('rules.frozen_notice_success', { id: rule.app_id }));
                        } catch (err) {
                          showError(t('rules.notice_save_failed', { error: String(err) }));
                        }
                      }}
                    >
                      {rule.is_frozen ? t('rules.unlock_version') : t('rules.lock_version')}
                    </button>
                    <button
                      type="button"
                      className="btn-fluent btn-secondary btn-sm"
                      onClick={async () => {
                        try {
                          if ((await onToggleRuleHidden(rule.app_id, !rule.is_hidden)) === false) return;
                          showSuccess(rule.is_hidden ? t('rules.unhide_notice_success', { id: rule.app_id }) : t('rules.hide_notice_success', { id: rule.app_id }));
                        } catch (err) {
                          showError(t('rules.notice_save_failed', { error: String(err) }));
                        }
                      }}
                    >
                      {rule.is_hidden ? t('rules.unhide_app') : t('rules.hide_app')}
                    </button>
                  </div>
                </div>
              );
            })}
            {filteredWatches.map(({ entry, iconInfo, displayName, showId }) => {
              const readLabel = t('rules.badge_watch_read', { version: entry.version });
              return (
                <div key={`watch:${entry.app_id}`} className="fluent-list-row rules-row">
                  <AppIconFrame
                    icon={iconInfo.icon}
                    name={displayName}
                    appId={entry.app_id}
                    size="md"
                  />
                  <div className="rules-row-info">
                    <div className="rules-row-title">
                      <span className="rules-row-name" title={displayName}>{displayName}</span>
                      {showId && (
                        <span className="rules-row-id text-mono" title={entry.app_id}>{entry.app_id}</span>
                      )}
                    </div>
                    <div className="rules-row-meta">
                      <span className="app-tag app-tag-watch rules-row-tag" title={readLabel}>
                        <Eye size={10} strokeWidth={1.5} />
                        <span>{readLabel}</span>
                      </span>
                      <span className="rules-row-date">
                        {t('rules.dismissed_at', { date: formatRuleDate(entry.dismissed_at) })}
                      </span>
                    </div>
                  </div>

                  <div className="rules-row-actions">
                    {onRestoreWatch && (
                      <button
                        type="button"
                        className="btn-fluent btn-secondary btn-sm"
                        onClick={async () => {
                          try {
                            await onRestoreWatch(entry.app_id);
                            showSuccess(t('rules.restore_watch_notice_success', { id: entry.app_id }));
                          } catch (err) {
                            showError(t('rules.notice_save_failed', { error: String(err) }));
                          }
                        }}
                      >
                        {t('rules.restore_reminder')}
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* 底部状态与操作栏 */}
      <div
        className="modal-footer"
      >
        <InlineNotice
          tone={notice?.tone ?? 'info'}
          icon={notice ? undefined : false}
          role="status"
          ariaLive="polite"
          className="rules-notice"
        >
          {notice?.text ?? ''}
        </InlineNotice>
        <button
          type="button"
          className="btn-fluent btn-primary"
          onClick={onClose}
        >
          {t('rules.done')}
        </button>
      </div>
    </ModalShell>
  );
};