import React from 'react';
import { Package, Star } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { DeveloperRepoItem } from '../../types';
import { isInstalled, selectManagedState } from '../../app/selectors';
import { normalizeId } from '../../services/normalizeId';
import { formatStars } from '../../services/trends';
import { PLATFORM_META, type PlatformId } from '../../lib/platformFilter';
import { DEFAULT_ICON_SENTINEL } from '../../styles/tokens';
import { AppIconFrame } from '../AppIconFrame';
import { CountBadge } from '../CountBadge';
import { InstallActionButton } from '../InstallActionButton';
import { VerifiedBadge, resolveVerifiedBadgeVariant } from '../VerifiedBadge';
import { cardActivationKeyDown, cardDescription } from '../cardDisplay';
import { PlatformIcon } from '../icons/PlatformIcons';
import { languageColor } from './developerProfileModel';

interface CatalogedAppsGridProps {
  repos: DeveloperRepoItem[];
  installedIds?: Set<string>;
  managedIds: Set<string> | null;
  installingId: string | null;
  onOpenDetail: (appId: string) => void;
  onQuickInstall: (appId: string) => void;
}

export const CatalogedAppsGrid: React.FC<CatalogedAppsGridProps> = ({
  repos,
  installedIds,
  managedIds,
  installingId,
  onOpenDetail,
  onQuickInstall,
}) => {
  const { t, i18n } = useTranslation();

  if (repos.length === 0) return null;

  return (
    <section className="dev-section" aria-label={t('developer_profile.cataloged_section')}>
      <div className="dev-section-head">
        <h4 className="dev-section-title">
          <Package size={15} strokeWidth={1.5} />
          <span>{t('developer_profile.cataloged_section')}</span>{' '}
          <CountBadge value={repos.length} />
        </h4>
      </div>

      <div className={`dev-cataloged-grid${repos.length === 1 ? ' is-single' : ''}`}>
        {repos.map((repo) => {
          const badgeVariant = resolveVerifiedBadgeVariant({
            is_verified: repo.is_verified,
            source: repo.source,
          });
          const platforms = repo.platforms ?? [];
          const visiblePlatforms = platforms.slice(0, 4);
          const desc = cardDescription(
            {
              is_cataloged: true,
              description: repo.description ?? '',
              description_en: repo.description_en ?? undefined,
            },
            i18n.language,
            t('trends.no_desc'),
          );
          const installed = isInstalled(repo.id, installedIds);
          const managed = selectManagedState(repo.id, managedIds);
          const isInstalling = installingId !== null && installingId === normalizeId(repo.id);

          return (
            <div
              key={repo.id}
              className="dev-cataloged-card"
              role="button"
              tabIndex={0}
              aria-label={repo.name}
              onClick={() => onOpenDetail(repo.id)}
              onKeyDown={cardActivationKeyDown(() => onOpenDetail(repo.id))}
            >
              <div className="dev-cataloged-top">
                <AppIconFrame
                  icon={repo.icon || DEFAULT_ICON_SENTINEL}
                  name={repo.name}
                  appId={repo.id}
                  size="md"
                />
                <div className="dev-cataloged-title-wrap">
                  <div className="dev-cataloged-title-row">
                    <span className="dev-cataloged-name" title={repo.name}>
                      {repo.name}
                    </span>
                    {badgeVariant && <VerifiedBadge size="sm" variant={badgeVariant} />}
                    {repo.latest_release_tag && (
                      <span className="status-tag dev-cataloged-version">
                        {repo.latest_release_tag}
                      </span>
                    )}
                  </div>
                </div>
              </div>

              <p className="dev-cataloged-desc">{desc}</p>

              <div className="dev-cataloged-footer">
                <div className="dev-cataloged-meta">
                  {visiblePlatforms.length > 0 && (
                    <span className="dev-cataloged-platforms">
                      {visiblePlatforms.map((p) => (
                        <span
                          key={p}
                          title={PLATFORM_META[p as PlatformId]?.label ?? p}
                          aria-label={PLATFORM_META[p as PlatformId]?.label ?? p}
                        >
                          <PlatformIcon platform={p} size={11} />
                        </span>
                      ))}
                    </span>
                  )}
                  <span className="dev-meta-stat">
                    <Star size={11} strokeWidth={1.5} fill="currentColor" />
                    <span>{formatStars(repo.stars)}</span>
                  </span>
                  {repo.language && (
                    <span className="dev-meta-stat">
                      <span
                        className="dev-lang-dot"
                        style={{ background: languageColor(repo.language) }}
                        aria-hidden="true"
                      />
                      <span>{repo.language}</span>
                    </span>
                  )}
                </div>

                <InstallActionButton
                  app={{ id: repo.id, name: repo.name, platforms }}
                  status={{
                    isInstalled: installed,
                    isManaged: managed,
                    isInstalling,
                  }}
                  actions={{
                    onOpenDetail,
                    onQuickInstall,
                  }}
                />
              </div>
            </div>
          );
        })}
      </div>
    </section>
  );
};
