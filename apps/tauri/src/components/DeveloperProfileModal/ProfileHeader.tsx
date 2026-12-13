import React from 'react';
import { Building2, ExternalLink, Link, MapPin, UserCheck, UserPlus, WifiOff } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { DeveloperProfile } from '../../types';
import { tauriApi } from '../../services/api';
import { formatStars } from '../../services/trends';
import { CachedAvatar } from '../CachedAvatar';
import { InlineNotice } from '../InlineNotice';
import { StatusBanner } from '../StatusBanner';
import {
  computeLanguageBreakdown,
  computeTotalStars,
  getAccountRoleI18nKey,
  isFollowableAccountType,
  resolveAccountType,
} from './developerProfileModel';

export interface ProfileFollowState {
  visible: boolean;
  isLoggedIn: boolean;
  missingOrgScope?: boolean;
  isFollowing: boolean;
  checking: boolean;
  pending: boolean;
  error: string | null;
  followerDelta: number;
  onToggle: () => void;
}

interface ProfileHeaderProps {
  profile: DeveloperProfile;
  follow?: ProfileFollowState;
}

function normalizeBlogUrl(blog: string): string {
  const trimmed = blog.trim();
  return /^https?:\/\//i.test(trimmed) ? trimmed : `https://${trimmed}`;
}

export const ProfileHeader: React.FC<ProfileHeaderProps> = ({
  profile,
  follow,
}) => {
  const { t } = useTranslation();
  const totalStars = computeTotalStars(profile.repos);
  const langSegments = computeLanguageBreakdown(profile.repos);
  const blogUrl = profile.blog?.trim() ? normalizeBlogUrl(profile.blog) : null;
  const isOffline = Boolean(profile.is_offline_fallback);
  const accountType = resolveAccountType(profile);
  const roleKey = getAccountRoleI18nKey(accountType);
  const isLoggedIn = Boolean(follow?.isLoggedIn);
  const missingOrgScope = Boolean(follow?.missingOrgScope);
  const isFollowing = Boolean(follow?.isFollowing);
  const followInteractive = isLoggedIn && !isOffline && !missingOrgScope;
  const followDisabled = !followInteractive || Boolean(follow?.checking) || Boolean(follow?.pending);
  const followBtnClass =
    followInteractive && !isFollowing
      ? 'btn-fluent btn-primary btn-compact'
      : 'btn-fluent btn-secondary btn-compact';
  const followTitle = !isLoggedIn
    ? t('developer_profile.follow_login_hint')
    : isOffline
      ? t('developer_profile.offline_notice')
      : missingOrgScope
        ? t('developer_profile.follow_org_scope_hint')
        : isFollowing
          ? t('developer_profile.unfollow_hint')
          : accountType === 'organization'
            ? t('developer_profile.follow_org_hint')
            : t('developer_profile.follow_hint');
  const displayFollowers = Math.max(0, profile.followers + (follow?.followerDelta ?? 0));

  return (
    <div className="dev-profile-hero">
      <CachedAvatar
        src={profile.avatar_url}
        login={profile.login}
        size={72}
        className="dev-profile-avatar"
      />
      <div className="dev-profile-identity">
        <div className="dev-profile-title-row">
          <div className="dev-profile-name-group">
            <h3 className="modal-hero-title">{profile.name || profile.login}</h3>
            <span className="dev-profile-login">@{profile.login}</span>
            {roleKey && (
              <span className="status-tag dev-profile-role-tag" data-account-type={accountType}>
                {t(roleKey)}
              </span>
            )}
          </div>
          <div className="dev-profile-actions">
            {follow?.visible && (
              <button
                type="button"
                className={followBtnClass}
                disabled={followDisabled}
                aria-pressed={followInteractive ? isFollowing : undefined}
                title={followTitle}
                onClick={follow.onToggle}
              >
                {followInteractive && isFollowing ? (
                  <UserCheck size={12} strokeWidth={1.5} />
                ) : (
                  <UserPlus size={12} strokeWidth={1.5} />
                )}
                <span>
                  {followInteractive && isFollowing
                    ? t('developer_profile.following')
                    : t('developer_profile.follow')}
                </span>
              </button>
            )}
            <a
              href={profile.html_url}
              target="_blank"
              rel="noreferrer"
              className="btn-fluent btn-secondary btn-compact"
              onClick={(e) => {
                e.preventDefault();
                void tauriApi.openUrl(profile.html_url);
              }}
            >
              <span>GitHub</span>
              <ExternalLink size={12} strokeWidth={1.5} />
            </a>
          </div>
        </div>

        {profile.bio && <p className="dev-profile-bio">{profile.bio}</p>}

        {(profile.company || profile.location || blogUrl) && (
          <div className="dev-profile-meta">
            {profile.company && (
              <span className="dev-profile-meta-item" title={profile.company}>
                <Building2 size={12} strokeWidth={1.5} />
                <span>{profile.company}</span>
              </span>
            )}
            {profile.location && (
              <span className="dev-profile-meta-item" title={profile.location}>
                <MapPin size={12} strokeWidth={1.5} />
                <span>{profile.location}</span>
              </span>
            )}
            {blogUrl && profile.blog && (
              <a
                href={blogUrl}
                target="_blank"
                rel="noreferrer"
                className="dev-profile-meta-link"
                title={profile.blog}
                onClick={(e) => {
                  e.preventDefault();
                  void tauriApi.openUrl(blogUrl);
                }}
              >
                <Link size={12} strokeWidth={1.5} />
                <span>{profile.blog}</span>
              </a>
            )}
          </div>
        )}

        <div className="dev-stats-bar">
          <span className="dev-stat-item">
            <span className="dev-stat-value">{profile.public_repos}</span>
            <span className="dev-stat-label">{t('developer_profile.stat_repos')}</span>
          </span>
          {!profile.is_offline_fallback && isFollowableAccountType(accountType) && (
            <>
              <span className="dev-stat-sep" aria-hidden="true" />
              <span className="dev-stat-item">
                <span className="dev-stat-value">{displayFollowers}</span>
                <span className="dev-stat-label">{t('developer_profile.stat_followers')}</span>
              </span>
            </>
          )}
          {totalStars > 0 && (
            <>
              <span className="dev-stat-sep" aria-hidden="true" />
              <span className="dev-stat-item">
                <span className="dev-stat-value">{formatStars(totalStars)}</span>
                <span className="dev-stat-label">{t('developer_profile.stat_stars')}</span>
              </span>
            </>
          )}
        </div>

        {follow?.error && (
          <InlineNotice tone="error" size="xs" role="alert" className="dev-follow-error">
            {follow.error}
          </InlineNotice>
        )}

        {profile.is_offline_fallback && (
          <StatusBanner
            tone="warning"
            icon={<WifiOff size={13} strokeWidth={1.5} aria-hidden="true" />}
            className="dev-offline-bar"
          >
            {t('developer_profile.offline_notice')}
          </StatusBanner>
        )}

        {langSegments.length > 0 && (
          <div className="dev-lang-section">
            <div className="dev-lang-bar" aria-hidden="true">
              {langSegments.map((seg) => (
                <div
                  key={seg.language ?? '__other'}
                  className="dev-lang-segment"
                  style={{
                    flexGrow: seg.count,
                    background: seg.color,
                  }}
                />
              ))}
            </div>
            <div className="dev-lang-legend">
              {langSegments.map((seg) => (
                <span key={seg.language ?? '__other'} className="dev-lang-legend-item">
                  <span className="dev-lang-dot" style={{ background: seg.color }} aria-hidden="true" />
                  <span>{seg.isOther ? t('developer_profile.lang_other') : seg.language}</span>
                  <span className="dev-lang-legend-pct">{seg.percent}%</span>
                </span>
              ))}
            </div>
          </div>
        )}
      </div>
    </div>
  );
};
