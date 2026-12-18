import '../../styles/components-developer-profile.css';
import React, { useEffect, useState } from 'react';
import { RefreshCw, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { DeveloperProfile, OAuthUser } from '../../types';
import { tauriApi } from '../../services/api';
import { normalizeId } from '../../services/normalizeId';
import { EmptyState } from '../EmptyState';
import { ModalShell } from '../ModalShell';
import { CatalogedAppsGrid } from './CatalogedAppsGrid';
import { ProfileHeader } from './ProfileHeader';
import { PublicReposList } from './PublicReposList';
import {
  isFollowableAccountType,
  partitionDeveloperRepos,
  resolveAccountType,
} from './developerProfileModel';

interface DeveloperProfileModalProps {
  developer: string;
  isOpen: boolean;
  onClose: () => void;
  onOpenAppDetail: (appId: string) => void;
  onInstallApp: (appId: string) => Promise<void>;
  installedIds?: Set<string>;
  /** 已纳管集合；`null` 表示尚未加载（已安装命中行渲染中性占位）。 */
  managedIds: Set<string> | null;
  oauthUser?: OAuthUser | null;
}

const LoadingBodySkeleton: React.FC = () => (
  <>
    <div className="dev-section">
      <div className="skeleton-box dev-skeleton-bar" style={{ width: '132px' }} />
      <div className="dev-cataloged-grid">
        <div className="skeleton-box dev-skeleton-card" />
        <div className="skeleton-box dev-skeleton-card" />
      </div>
    </div>
    <div className="dev-section">
      <div className="dev-skeleton-toolbar">
        <div className="skeleton-box dev-skeleton-bar" style={{ width: '148px' }} />
        <div className="skeleton-box dev-skeleton-bar" style={{ width: '210px', height: '28px' }} />
      </div>
      <div className="dev-repo-panel">
        <div className="skeleton-box dev-skeleton-row" />
        <div className="skeleton-box dev-skeleton-row" />
        <div className="skeleton-box dev-skeleton-row" />
        <div className="skeleton-box dev-skeleton-row" />
        <div className="skeleton-box dev-skeleton-row" />
      </div>
    </div>
  </>
);

export const DeveloperProfileModal: React.FC<DeveloperProfileModalProps> = ({
  developer,
  isOpen,
  onClose,
  onOpenAppDetail,
  onInstallApp,
  installedIds,
  managedIds,
  oauthUser = null,
}) => {
  const { t } = useTranslation();
  const [loadedState, setLoadedState] = useState<{
    developer: string;
    profile: DeveloperProfile;
  } | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [retryNonce, setRetryNonce] = useState(0);
  const [installingId, setInstallingId] = useState<string | null>(null);
  const [isFollowing, setIsFollowing] = useState(false);
  const [followChecking, setFollowChecking] = useState(false);
  const [followPending, setFollowPending] = useState(false);
  const [followError, setFollowError] = useState<string | null>(null);
  const [followerDelta, setFollowerDelta] = useState(0);

  const isLoggedIn = Boolean(oauthUser && !oauthUser.is_expired);
  const profile = isOpen && loadedState?.developer === developer ? loadedState.profile : null;
  const isLoading = loading || (!profile && !error);

  useEffect(() => {
    if (!isOpen) {
      setLoadedState(null);
      return;
    }
    if (!developer) return;
    setIsFollowing(false);
    setFollowChecking(false);
    setFollowPending(false);
    setFollowError(null);
    setFollowerDelta(0);
  }, [developer, isOpen]);

  useEffect(() => {
    if (!isOpen || !developer) return;

    let isMounted = true;
    setLoadedState(null);
    setLoading(true);
    setError(null);

    tauriApi
      .getDeveloperProfile(developer)
      .then((data) => {
        if (isMounted) {
          setLoadedState({ developer, profile: data });
          setLoading(false);
        }
      })
      .catch((err) => {
        if (isMounted) {
          setError(String(err));
          setLoading(false);
        }
      });

    return () => {
      isMounted = false;
    };
  }, [developer, isOpen, retryNonce]);

  const accountType = profile ? resolveAccountType(profile) : 'user';
  const isOrg = accountType === 'organization';
  const missingOrgScope = Boolean(isOrg && isLoggedIn && oauthUser?.has_org_scope === false);
  const canFollow = Boolean(profile && isFollowableAccountType(accountType));
  const isSelf = Boolean(
    isLoggedIn && profile && oauthUser?.login.toLowerCase() === profile.login.toLowerCase(),
  );
  const showFollow = Boolean(profile && canFollow && !isSelf);

  useEffect(() => {
    if (!isOpen || !profile || !showFollow || !isLoggedIn || profile.is_offline_fallback || missingOrgScope) {
      setIsFollowing(false);
      setFollowChecking(false);
      return;
    }

    let cancelled = false;
    setFollowError(null);
    setFollowChecking(true);
    tauriApi
      .checkGithubFollowing(profile.login, isOrg)
      .then((following) => {
        if (!cancelled) {
          setIsFollowing(following);
          setFollowChecking(false);
        }
      })
      .catch((err) => {
        if (!cancelled) {
          setIsFollowing(false);
          setFollowChecking(false);
          setFollowError(String(err));
        }
      });

    return () => {
      cancelled = true;
    };
  }, [isOpen, profile, showFollow, isLoggedIn, isOrg, missingOrgScope]);

  if (!isOpen) return null;

  const handleToggleFollow = async () => {
    if (
      !profile ||
      !isLoggedIn ||
      profile.is_offline_fallback ||
      missingOrgScope ||
      followPending ||
      followChecking
    ) {
      return;
    }
    setFollowPending(true);
    setFollowError(null);
    try {
      if (isFollowing) {
        await tauriApi.unfollowGithubUser(profile.login, isOrg);
        setIsFollowing(false);
        setFollowerDelta((d) => d - 1);
      } else {
        await tauriApi.followGithubUser(profile.login, isOrg);
        setIsFollowing(true);
        setFollowerDelta((d) => d + 1);
      }
    } catch (err) {
      setFollowError(String(err));
    } finally {
      setFollowPending(false);
    }
  };

  const handleOpenDetail = (appId: string) => {
    onClose();
    onOpenAppDetail(appId);
  };

  const handleInstall = async (appId: string) => {
    try {
      setInstallingId(normalizeId(appId));
      await onInstallApp(appId);
    } finally {
      setInstallingId(null);
    }
  };

  const { cataloged, others } = profile
    ? partitionDeveloperRepos(profile.repos)
    : { cataloged: [], others: [] };

  return (
    <ModalShell
      onClose={onClose}
      ariaLabel={profile?.name || developer}
      panelClassName="dev-profile-panel"
    >
      <div className="modal-header dev-profile-header">
        <div className="modal-actions-header">
          <button
            type="button"
            className="modal-header-btn modal-close-btn"
            onClick={onClose}
            aria-label={t('developer_profile.close')}
          >
            <X size={14} strokeWidth={1.5} />
          </button>
        </div>

        {isLoading ? (
          <div className="dev-skeleton-hero">
            <div className="skeleton-box dev-skeleton-avatar" />
            <div className="dev-skeleton-lines">
              <div className="dev-skeleton-title-row">
                <div className="skeleton-box dev-skeleton-bar" style={{ width: '180px', height: '22px' }} />
                <div className="skeleton-box dev-skeleton-bar" style={{ width: '76px', height: '28px' }} />
              </div>
              <div className="skeleton-box dev-skeleton-bar" style={{ width: '280px' }} />
              <div className="dev-skeleton-stats">
                <div className="skeleton-box dev-skeleton-bar" style={{ width: '82px', height: '16px' }} />
                <div className="skeleton-box dev-skeleton-bar" style={{ width: '82px', height: '16px' }} />
                <div className="skeleton-box dev-skeleton-bar" style={{ width: '82px', height: '16px' }} />
              </div>
              <div className="dev-skeleton-lang">
                <div className="skeleton-box dev-skeleton-bar" style={{ width: '100%', height: '4px' }} />
                <div className="skeleton-box dev-skeleton-bar" style={{ width: '240px', height: '10px' }} />
              </div>
            </div>
          </div>
        ) : error ? (
          <div className="dev-error-box">
            <div>
              <h3 className="dev-error-title">{t('developer_profile.load_failed')}</h3>
              <p className="dev-error-message">{error}</p>
            </div>
            <button
              type="button"
              className="btn-fluent btn-secondary btn-compact"
              onClick={() => setRetryNonce((n) => n + 1)}
            >
              <RefreshCw size={12} strokeWidth={1.5} />
              <span>{t('developer_profile.retry')}</span>
            </button>
          </div>
        ) : profile ? (
          <ProfileHeader
            profile={profile}
            follow={{
              visible: showFollow,
              isLoggedIn,
              missingOrgScope,
              isFollowing,
              checking: followChecking,
              pending: followPending,
              error: followError,
              followerDelta,
              onToggle: () => void handleToggleFollow(),
            }}
          />
        ) : null}
      </div>

      <div className="modal-body dev-profile-body">
        {isLoading ? (
          <LoadingBodySkeleton />
        ) : error ? null : profile && profile.repos.length === 0 ? (
          <EmptyState title={t('developer_profile.empty_repos')} />
        ) : profile ? (
          <>
            <CatalogedAppsGrid
              repos={cataloged}
              installedIds={installedIds}
              managedIds={managedIds}
              installingId={installingId}
              onOpenDetail={handleOpenDetail}
              onQuickInstall={(id) => void handleInstall(id)}
            />
            <PublicReposList
              key={developer}
              others={others}
              hasCataloged={cataloged.length > 0}
              reposTruncated={Boolean(profile.repos_truncated)}
              totalFetchedCount={profile.repos.length}
              onOpenDetail={handleOpenDetail}
            />
          </>
        ) : null}
      </div>
    </ModalShell>
  );
};
