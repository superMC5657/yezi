import { libraryFields, type AppContextProps } from '../../app/AppContext';
import { isInstalled, selectManagedState } from '../../app/selectors';
import { AppCard } from '../../components/AppCard';
import { isPlatformLoading } from '../../lib/platformFilter';
import { normalizeId } from '../../services/normalizeId';
import type { AppSummary } from '../../types';
import { EMPTY_IDS, noopAction } from '../ViewShell';
import { VirtualFeed } from './VirtualFeed';

export const catalogFeedFields = libraryFields(
  'installedIds', 'installingIds', 'managedIds', 'favoriteIds', 'watchedIds',
  'platformResolvedOtherIds', 'visibleAppsById', 'selectedPlatforms',
);

const appRowKey = (app: AppSummary) => app.id;

interface CatalogFeedRowsProps {
  className: string;
  items: readonly AppSummary[];
  view: AppContextProps;
  releasedText?: (app: AppSummary) => string | undefined;
}

export function CatalogFeedRows({ className, items, view, releasedText }: CatalogFeedRowsProps) {
  const {
    platformResolvedOtherIds = EMPTY_IDS,
    installedIds = EMPTY_IDS,
    favoriteIds = EMPTY_IDS,
    managedIds = null,
    onOpenDetail = noopAction,
    onQuickInstall = noopAction,
    onToggleFavorite = noopAction,
  } = view;
  return (
    <VirtualFeed
      className={className}
      items={items}
      rowKey={appRowKey}
      renderRow={(app, index) => {
        const key = normalizeId(app.id);
        return (
          <AppCard
            key={app.id}
            app={app}
            eager={index < 6}
            platformLoading={isPlatformLoading(app, platformResolvedOtherIds)}
            isInstalled={isInstalled(app.id, installedIds)}
            isManaged={selectManagedState(app.id, managedIds)}
            isInstalling={view.installingIds?.has(key)}
            isFavorite={favoriteIds.has(key)}
            isWatched={view.watchedIds?.has(key)}
            releasedText={releasedText?.(app)}
            onOpenDetail={onOpenDetail}
            onQuickInstall={onQuickInstall}
            onToggleFavorite={onToggleFavorite}
            onToggleWatch={view.onToggleWatch}
          />
        );
      }}
    />
  );
}
