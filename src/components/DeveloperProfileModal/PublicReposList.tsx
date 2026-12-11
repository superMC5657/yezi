import React, { useState } from 'react';
import {
  Clock,
  ExternalLink,
  FolderOpen,
  GitFork,
  Scale,
  Search,
  Star,
  X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { DeveloperRepoItem } from '../../types';
import { tauriApi } from '../../services/api';
import { formatStars } from '../../services/trends';
import { CountBadge } from '../CountBadge';
import { SegmentedControl } from '../SegmentedControl';
import { cardActivationKeyDown } from '../cardDisplay';
import {
  type DeveloperRepoSort,
  filterAndSortOtherRepos,
  formatRelativePushTime,
  languageColor,
} from './developerProfileModel';

interface PublicReposListProps {
  others: DeveloperRepoItem[];
  hasCataloged: boolean;
  reposTruncated: boolean;
  totalFetchedCount: number;
  onOpenDetail: (appId: string) => void;
}

export const PublicReposList: React.FC<PublicReposListProps> = ({
  others,
  hasCataloged,
  reposTruncated,
  totalFetchedCount,
  onOpenDetail,
}) => {
  const { t } = useTranslation();
  const [sortBy, setSortBy] = useState<DeveloperRepoSort>('updated');
  const [query, setQuery] = useState('');
  const [includeForks, setIncludeForks] = useState(false);

  if (others.length === 0) return null;

  const hasForks = others.some((r) => r.is_fork);
  const hasNonForks = others.some((r) => !r.is_fork);
  const showSearch = others.length >= 6;
  const visibleRepos = filterAndSortOtherRepos(others, {
    sortBy,
    query,
    includeForks,
  });
  const handleResetFilters = () => {
    setQuery('');
    setIncludeForks(!hasNonForks);
  };
  const sectionLabel = hasCataloged
    ? t('developer_profile.other_repos_section')
    : t('developer_profile.all_repos_section');

  return (
    <section className="dev-section" aria-label={sectionLabel}>
      <div className="dev-section-head">
        <h4 className="dev-section-title">
          <FolderOpen size={15} strokeWidth={1.5} />
          <span>{sectionLabel}</span>{' '}
          <CountBadge value={visibleRepos.length} />
          {reposTruncated && (
            <span className="dev-section-hint">
              {t('developer_profile.truncated_hint', { count: totalFetchedCount })}
            </span>
          )}
        </h4>

        <div className="dev-repos-toolbar">
          <SegmentedControl<DeveloperRepoSort>
            size="compact"
            ariaLabel={t('developer_profile.sort_aria')}
            value={sortBy}
            onChange={setSortBy}
            options={[
              { value: 'updated', label: t('developer_profile.sort_updated') },
              { value: 'stars', label: t('developer_profile.sort_stars') },
            ]}
          />

          {showSearch && (
            <div className="dev-repos-search">
              <Search size={13} strokeWidth={1.5} className="dev-repos-search-icon" />
              <input
                type="text"
                className="dev-repos-search-input"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={t('developer_profile.search_placeholder')}
                aria-label={t('developer_profile.search_placeholder')}
              />
              {query && (
                <button
                  type="button"
                  className="dev-repos-search-clear"
                  onClick={() => setQuery('')}
                  aria-label={t('developer_profile.clear_search')}
                >
                  <X size={12} strokeWidth={1.5} />
                </button>
              )}
            </div>
          )}

          {hasForks && (
            <button
              type="button"
              className={`dev-fork-toggle${includeForks ? ' active' : ''}`}
              aria-pressed={includeForks}
              onClick={() => setIncludeForks((v) => !v)}
            >
              <GitFork size={12} strokeWidth={1.5} />
              <span>{t('developer_profile.include_forks')}</span>
            </button>
          )}
        </div>
      </div>

      {visibleRepos.length === 0 ? (
        <div className="dev-filter-empty">
          <span>{t('developer_profile.filter_empty_title')}</span>
          <button
            type="button"
            className="btn-fluent btn-secondary btn-compact"
            onClick={handleResetFilters}
          >
            {t('developer_profile.reset_filters')}
          </button>
        </div>
      ) : (
        <div className="dev-repo-panel">
          {visibleRepos.map((repo) => {
            const pushedLabel = formatRelativePushTime(repo.pushed_at, t);
            return (
              <div
                key={repo.id}
                className="dev-repo-row"
                role="button"
                tabIndex={0}
                aria-label={repo.name}
                onClick={() => onOpenDetail(repo.id)}
                onKeyDown={cardActivationKeyDown(() => onOpenDetail(repo.id))}
              >
                <div className="dev-repo-main">
                  <div className="dev-repo-title-row">
                    <span className="dev-repo-name">{repo.name}</span>
                    {repo.is_archived && (
                      <span className="status-tag">{t('developer_profile.tag_archived')}</span>
                    )}
                    {repo.is_fork && (
                      <span className="status-tag">{t('developer_profile.tag_fork')}</span>
                    )}
                  </div>

                  {repo.description && <p className="dev-repo-desc">{repo.description}</p>}

                  <div className="dev-repo-meta">
                    {repo.language && (
                      <span className="dev-repo-meta-item">
                        <span
                          className="dev-lang-dot"
                          style={{ background: languageColor(repo.language) }}
                          aria-hidden="true"
                        />
                        <span>{repo.language}</span>
                      </span>
                    )}
                    <span className="dev-repo-meta-item">
                      <Star size={11} strokeWidth={1.5} fill="currentColor" />
                      <span>{formatStars(repo.stars)}</span>
                    </span>
                    <span className="dev-repo-meta-item">
                      <GitFork size={11} strokeWidth={1.5} />
                      <span>{repo.forks}</span>
                    </span>
                    {repo.license && (
                      <span className="dev-repo-meta-item">
                        <Scale size={11} strokeWidth={1.5} />
                        <span>{repo.license}</span>
                      </span>
                    )}
                    {pushedLabel && (
                      <span className="dev-repo-meta-item">
                        <Clock size={11} strokeWidth={1.5} />
                        <span>{pushedLabel}</span>
                      </span>
                    )}
                  </div>
                </div>

                <a
                  href={repo.html_url}
                  target="_blank"
                  rel="noreferrer"
                  className="btn-fluent btn-ghost btn-compact btn-icon-only dev-repo-ext-btn"
                  title={t('developer_profile.open_github')}
                  aria-label={t('developer_profile.open_github')}
                  onClick={(e) => {
                    e.stopPropagation();
                    e.preventDefault();
                    void tauriApi.openUrl(repo.html_url);
                  }}
                >
                  <ExternalLink size={13} strokeWidth={1.5} />
                </a>
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
};
