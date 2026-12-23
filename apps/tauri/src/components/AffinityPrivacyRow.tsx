import React, { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { RefreshCw } from 'lucide-react';
import type { AffinityProfileSummary } from '../types';
import { tauriApi } from '../services/api';
import { subscribeAffinityUpdated } from '../services/feed';
import { getCategoryLabel } from '../utils/appHelper';
import { InlineNotice } from './InlineNotice';
import { useFeedbackState } from './useFeedbackState';
import { AffinityInterestsRow } from './AffinityInterestsRow';
import { SettingsDisclosure, SettingsIconButton, SettingsRow } from './SettingsRow';
import { ToggleSwitch } from './ToggleSwitch';

const EMPTY_SUMMARY: AffinityProfileSummary = {
  enabled: true,
  starred_repo_count: 0,
  forked_repo_count: 0,
  owned_repo_count: 0,
  favorites_count: 0,
  watched_count: 0,
  top_categories: [],
  top_languages: [],
  last_synced_at: null,
};

type AffinitySource = 'local' | 'github';

const SOURCE_SETTING_KEY: Record<AffinitySource, string> = {
  local: 'enable_local_affinity',
  github: 'enable_github_affinity',
};

/** 信号源关闭时，其计数仍展示但淡化，表示不参与推荐。 */
const sourceTagStyle = (on: boolean): React.CSSProperties | undefined =>
  on ? undefined : { opacity: 0.5 };

export const AffinityPrivacyRow: React.FC = () => {
  const { t } = useTranslation();
  const [summary, setSummary] = useState<AffinityProfileSummary>(EMPTY_SUMMARY);
  const [busyAction, setBusyAction] = useState<'toggle' | 'sync' | 'clear_feedback' | 'interests' | null>(null);
  const [confirmClearFeedback, setConfirmClearFeedback] = useState(false);
  const [showStats, setShowStats] = useState(false);
  const { feedback, showSuccess, showError } = useFeedbackState({ successDurationMs: 5000 });

  const loadSummary = useCallback(async () => {
    try {
      const res = await tauriApi.getAffinityProfileSummary();
      if (res) setSummary(res);
    } catch {
      // keep fallback state when backend is unavailable
    }
  }, []);

  useEffect(() => {
    void loadSummary();
    return subscribeAffinityUpdated(() => {
      void loadSummary();
    });
  }, [loadSummary]);

  // 旧后端只回 `enabled`：两个信号源随总开关。
  const localEnabled = summary.local_enabled ?? summary.enabled;
  const githubEnabled = summary.github_enabled ?? summary.enabled;

  const setSourceEnabled = async (source: AffinitySource, next: boolean) => {
    if (busyAction !== null) return;
    if (next === (source === 'local' ? localEnabled : githubEnabled)) return;
    setBusyAction('toggle');
    try {
      await tauriApi.saveSetting(SOURCE_SETTING_KEY[source], next ? 'true' : 'false');
      setSummary((prev) => {
        const local = source === 'local' ? next : prev.local_enabled ?? prev.enabled;
        const github = source === 'github' ? next : prev.github_enabled ?? prev.enabled;
        return { ...prev, local_enabled: local, github_enabled: github, enabled: local || github };
      });
      // 画像随开关重算：刷新偏好分类与语言。
      void loadSummary();
      window.dispatchEvent(new CustomEvent('yezi:affinity-updated'));
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      showError(t('affinity_privacy.action_failed', { error: msg }));
    } finally {
      setBusyAction(null);
    }
  };

  const handleSyncNow = async () => {
    if (busyAction !== null) return;
    setBusyAction('sync');
    try {
      await tauriApi.syncAffinitySignals();
      await loadSummary();
      window.dispatchEvent(new CustomEvent('yezi:affinity-updated'));
      showSuccess(t('affinity_privacy.sync_ok'));
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      showError(t('affinity_privacy.action_failed', { error: msg }));
    } finally {
      setBusyAction(null);
    }
  };

  // 清空推荐反馈需二次确认：第一次点击进入确认态，再点一次才执行。
  const handleClearFeedback = async () => {
    if (busyAction !== null) return;
    if (!confirmClearFeedback) {
      setConfirmClearFeedback(true);
      return;
    }
    setConfirmClearFeedback(false);
    setBusyAction('clear_feedback');
    try {
      const count = await tauriApi.clearFeedFeedback();
      await loadSummary();
      showSuccess(t('affinity_privacy.clear_feedback_ok', { count }));
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      showError(t('affinity_privacy.action_failed', { error: msg }));
    } finally {
      setBusyAction(null);
    }
  };

  const optionalStats: { key: string; value: number | undefined; label: string; local: boolean }[] = [
    { key: 'installed', value: summary.installed_count, label: 'affinity_privacy.stat_installed', local: true },
    { key: 'viewed', value: summary.viewed_count, label: 'affinity_privacy.stat_viewed', local: true },
    { key: 'searches', value: summary.search_query_count, label: 'affinity_privacy.stat_searches', local: true },
    { key: 'feedback', value: summary.feedback_count, label: 'affinity_privacy.stat_feedback', local: false },
  ];
  const interestSeeds = summary.interest_seeds ?? [];

  const handleSaveInterests = async (categories: string[]): Promise<boolean> => {
    if (busyAction !== null) return false;
    setBusyAction('interests');
    try {
      await tauriApi.saveInterestSeeds(categories);
      setSummary((prev) => ({ ...prev, interest_seeds: categories }));
      await loadSummary();
      window.dispatchEvent(new CustomEvent('yezi:affinity-updated'));
      showSuccess(
        categories.length > 0
          ? t('affinity_privacy.interests_saved')
          : t('affinity_privacy.interests_cleared'),
      );
      return true;
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      showError(t('affinity_privacy.action_failed', { error: msg }));
      return false;
    } finally {
      setBusyAction(null);
    }
  };

  const formattedSyncTime = summary.last_synced_at
    ? new Date(summary.last_synced_at * 1000).toLocaleString()
    : t('affinity_privacy.never_synced');

  const syncLabel = busyAction === 'sync' ? t('affinity_privacy.syncing') : t('affinity_privacy.sync_btn');

  return (
    <>
      <SettingsRow title={t('affinity_privacy.local_source')} testId="affinity-source-local">
        <ToggleSwitch
          label={t('affinity_privacy.local_source')}
          checked={localEnabled}
          disabled={busyAction !== null}
          onChange={(next) => void setSourceEnabled('local', next)}
        />
      </SettingsRow>

      <SettingsRow title={t('affinity_privacy.github_source')} testId="affinity-source-github">
        <SettingsIconButton
          data-testid="affinity-sync-btn"
          label={syncLabel}
          title={githubEnabled ? undefined : t('affinity_privacy.sync_disabled_hint')}
          onClick={() => void handleSyncNow()}
          disabled={busyAction !== null || !githubEnabled}
        >
          <RefreshCw strokeWidth={1.5} className={busyAction === 'sync' ? 'icon-spin' : undefined} />
        </SettingsIconButton>
        <ToggleSwitch
          label={t('affinity_privacy.github_source')}
          checked={githubEnabled}
          disabled={busyAction !== null}
          onChange={(next) => void setSourceEnabled('github', next)}
        />
      </SettingsRow>

      <AffinityInterestsRow
        interestSeeds={interestSeeds}
        busy={busyAction !== null}
        onSaveInterests={handleSaveInterests}
      />

      <SettingsRow
        title={t('affinity_privacy.title')}
        hint={t('affinity_privacy.local_hint')}
        testId="affinity-privacy-row"
        details={showStats && (
          <>
            <div data-testid="affinity-privacy-stats" className="settings-tags">
            <span className="app-tag" data-source="github" style={sourceTagStyle(githubEnabled)}>
              {t('affinity_privacy.stat_starred', {
                count: summary.starred_repo_count,
              })}
            </span>
            <span className="app-tag" data-source="github" style={sourceTagStyle(githubEnabled)}>
              {t('affinity_privacy.stat_forked', {
                count: summary.forked_repo_count,
              })}
            </span>
            <span className="app-tag" data-source="github" style={sourceTagStyle(githubEnabled)}>
              {t('affinity_privacy.stat_owned', {
                count: summary.owned_repo_count,
              })}
            </span>
            <span className="app-tag" data-source="github" style={sourceTagStyle(githubEnabled)}>
              {t('affinity_privacy.last_synced', {
                time: formattedSyncTime,
              })}
            </span>
            <span className="app-tag" data-source="local" style={sourceTagStyle(localEnabled)}>
              {t('affinity_privacy.stat_favorites', {
                count: summary.favorites_count,
              })}
            </span>
            <span className="app-tag" data-source="local" style={sourceTagStyle(localEnabled)}>
              {t('affinity_privacy.stat_watched', {
                count: summary.watched_count,
              })}
            </span>
            {optionalStats.map((s) =>
              typeof s.value === 'number' ? (
                <span
                  key={s.key}
                  className="app-tag"
                  data-testid={`affinity-stat-${s.key}`}
                  data-source={s.local ? 'local' : undefined}
                  style={s.local ? sourceTagStyle(localEnabled) : undefined}
                >
                  {t(s.label as 'affinity_privacy.stat_installed', { count: s.value })}
                </span>
              ) : null,
            )}
            </div>

            {(summary.top_categories.length > 0 || summary.top_languages.length > 0) && (
              <div data-testid="affinity-privacy-top-signals" className="settings-tags">
                {summary.top_categories.length > 0 && (
                  <span className="settings-row-note">
                    {t('affinity_privacy.top_categories', {
                      items: summary.top_categories
                        .map((c) => `${getCategoryLabel(c.category, c.category, t)} (${Math.round(c.weight * 100)}%)`)
                        .join(' · '),
                    })}
                  </span>
                )}
                {summary.top_languages.length > 0 && (
                  <span className="settings-row-note">
                    {t('affinity_privacy.top_languages', {
                      items: summary.top_languages.join(' / '),
                    })}
                  </span>
                )}
              </div>
            )}

            {typeof summary.feedback_count === 'number' && summary.feedback_count > 0 && (
              <div className="settings-row-actions">
                <button
                  type="button"
                  data-testid="affinity-clear-feedback-btn"
                  className="btn-fluent btn-fill btn-compact"
                  onClick={() => void handleClearFeedback()}
                  onBlur={() => setConfirmClearFeedback(false)}
                  disabled={busyAction !== null}
                >
                  {confirmClearFeedback
                    ? t('affinity_privacy.clear_feedback_confirm')
                    : t('affinity_privacy.clear_feedback_btn')}
                </button>
              </div>
            )}
          </>
        )}
      >
        <SettingsDisclosure open={showStats} onToggle={() => setShowStats((prev) => !prev)} />
      </SettingsRow>

      {feedback && (
        <div className="settings-notice">
          <InlineNotice tone={feedback.tone} role={feedback.tone === 'error' ? 'alert' : 'status'}>
            {feedback.text}
          </InlineNotice>
        </div>
      )}
    </>
  );
};
