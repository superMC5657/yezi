import { useLayoutEffect, useRef, useState } from 'react';
import { Bookmark, LoaderCircle, RefreshCw } from 'lucide-react';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import { catalog, usableApk, type Detail } from './catalog';
import type { CatalogRow } from './commands';
import { AppIcon, forgeName, Loading, Notice } from './components';
import { AccountEntry } from './Account';
import { ApkPicker } from './ApkPicker';
import { DetailDownload, TaskReadErrors } from './Downloads';
import { LinkButton, type ManagementTarget } from './InstalledApps';
import type { Downloads } from './useDownloads';
import type { useFavorites } from './useFavorites';
import { t, description, platformLabel } from './i18n';

function sameTargets(a: Detail | undefined, b: Detail) {
  if (!a || a.release_repo !== b.release_repo || a.version !== b.version || a.status !== b.status) return false;
  if (!a.apk && !b.apk) return true;
  return !!a.apk?.revision && a.apk.revision === b.apk?.revision;
}

function useDetail(id: string, automatic: boolean, offline: boolean, refreshOnOpen: boolean, revision?: string) {
  const [detail, setDetail] = useState<Detail>();
  const [choice, select] = useState<string>();
  const [failed, setFailed] = useState(false);
  const [loading, setLoading] = useState(true);
  const [attempt, setAttempt] = useState(0);
  // A new snapshot may arrive while the user is waiting for a refresh receipt.
  const manual = useRef<{ request?: Promise<Detail>; origin?: Detail } | null>(refreshOnOpen ? {} : null);
  useLayoutEffect(() => {
    if (revision === undefined) return;
    const refresh = manual.current;
    let current = true;
    setLoading(true);
    setFailed(false);
    function apply(row?: Detail) {
      setDetail(row);
      select(key => key && usableApk(row)?.candidates.some(file => file.key === key) ? key : undefined);
    }
    async function read() {
      const local = await catalog.detail(id, 'cached').catch(() => undefined);
      if (!current) return;
      if (local && local.app_id !== id) {
        apply();
        setFailed(true);
        return;
      }
      apply(local);
      if ((offline && !refresh?.request) || (!automatic && !refresh) || (refresh?.request && !local)) {
        setFailed(!local);
      } else if (refresh || !local || local.is_stale || local.status === 'uncached' || local.status === 'unavailable') {
        const resumed = !!refresh?.request;
        if (refresh && !refresh.request) {
          refresh.origin = local;
          refresh.request = catalog.detail(id, 'refresh');
        }
        const latest = await (refresh?.request ?? catalog.detail(id, 'normal'));
        if (!current) return;
        // A stale snapshot has no revision. Check the committed result once, without another fetch.
        if (resumed && local?.apk?.incomplete && usableApk(latest)) {
          const committed = await catalog.detail(id, 'cached');
          if (!current) return;
          if (committed.app_id !== id) {
            apply();
            setFailed(true);
            return;
          }
          apply(committed);
          setFailed(latest.app_id !== id || !sameTargets(latest, committed));
          return;
        }
        if (latest.app_id !== id || (local && latest.release_repo !== local.release_repo) ||
          (resumed && local && !sameTargets(refresh?.origin, local) && !sameTargets(latest, local))) {
          select(undefined);
          setFailed(true);
          return;
        }
        apply(latest);
        setFailed(latest.status === 'unavailable');
      }
    }
    read().catch(() => {
      if (current) {
        select(undefined);
        setFailed(true);
      }
    })
      .finally(() => {
        if (!current) return;
        if (manual.current === refresh) manual.current = null;
        setLoading(false);
      });
    return () => { current = false; };
  }, [id, automatic, offline, revision, attempt]);

  const retry = () => setAttempt(value => value + 1);
  return { detail, failed, loading, choice, select, retry, refresh: () => { manual.current = {}; retry(); } };
}

export function DetailPage({ app, favorites, downloads, automatic, offline, revision, refreshOnOpen, manage }: {
  app: CatalogRow; favorites: ReturnType<typeof useFavorites>; downloads?: Downloads; automatic: boolean;
  refreshOnOpen: boolean; manage: (target: ManagementTarget) => void;
  offline: boolean; revision?: string;
}) {
  const { detail, failed, loading, choice, select, refresh, retry } = useDetail(app.id, automatic, offline, refreshOnOpen, revision);
  const saved = favorites.apps?.some(row => row.id === app.id);
  const busy = favorites.pending.has(app.id);
  const cached = detail?.cached_at != null;

  const summaryOnly = !detail || detail.status === 'uncached' || (detail.status === 'unavailable' && !cached);
  const version = summaryOnly ? detail?.catalog_version : detail.version;
  const released = summaryOnly ? detail?.catalog_released_at : detail.released_at;
  return <>
    <PageHeader title={app.name} icon={<AppIcon app={app} size="lg" online={automatic && !offline} />} />
    <p className="intro">{description(app, detail)}</p>
    <div className="detail-actions">
      <button className={'btn-fluent ' + (saved ? 'btn-fill' : 'btn-primary')}
        aria-pressed={saved} aria-busy={busy} disabled={busy || saved === undefined}
        onClick={() => favorites.toggle(app)}>
        {busy ? <LoaderCircle className="icon-spin" aria-hidden="true" /> :
          <Bookmark aria-hidden="true" fill={saved ? 'currentColor' : 'none'} />}
        {saved ? t('取消收藏', 'Remove favorite') : t('收藏', 'Favorite')}
      </button>
      <button className="btn-fluent btn-ghost" onClick={refresh} aria-busy={loading} disabled={loading || offline}>
        <RefreshCw className={loading ? 'icon-spin' : undefined} aria-hidden="true" />{t('刷新详情', 'Refresh details')}
      </button>
      <LinkButton app={app} manage={manage} />
      <AccountEntry project />
    </div>
    <TaskReadErrors downloads={downloads} />
    {favorites.readFailed && <Notice retry={favorites.retry}>{t('无法读取收藏', 'Can\'t load favorites')}</Notice>}
    {favorites.failed.has(app.id) && <Notice>{t('收藏保存失败，原有状态已保留', 'Couldn\'t save favorites. Your previous selection is unchanged.')}</Notice>}
    {loading && <Loading>{t('正在读取发布信息…', 'Loading release information…')}</Loading>}
    {!loading && offline && (failed && !cached
      ? <Notice retry={retry}>{t('当前离线，无法读取缓存详情，显示本地概要', 'Offline. Can\'t read cached details. Showing the local summary.')}</Notice>
      : <Notice offline>{t('当前离线，', 'Offline. ')}{failed && t('刷新失败，', 'Refresh failed. ')}{cached ? t('显示缓存详情', 'Showing cached details.') : t('显示本地概要', 'Showing the local summary.')}</Notice>)}
    {!loading && failed && !offline && <Notice>{t('发布信息请求失败，', 'Couldn\'t load release information. ')}{cached ? t('显示缓存详情', 'Showing cached details.') : t('显示本地概要', 'Showing the local summary.')}</Notice>}
    {detail?.is_stale && <p className="caption" role="status">{t('缓存已过期，发布信息可能有变化。', 'Cached details have expired. Release information may have changed.')}</p>}
    {!loading && detail?.status === 'uncached' && !failed &&
      <p className="caption">{t('详情尚未缓存，联网后可刷新。', 'No cached details yet. Connect to the internet to refresh.')}</p>}

    <h3>{t('项目信息', 'Project info')}</h3>
    <dl>
      <div><dt>{t('源码仓', 'Source repository')}</dt><dd>{app.id}</dd></div>
      {app.cataloged === false && <div><dt>{t('收录状态', 'Catalog')}</dt>
        <dd>{t('未收录', 'Not in catalog')} · {forgeName(app)}</dd></div>}
      <div><dt>{t('有效发布仓', 'Release repository')}</dt><dd>{detail?.release_repo || t('待确认', 'Unconfirmed')}</dd></div>
      {!!app.platforms?.length && <div><dt>{t('支持平台', 'Platforms')}</dt><dd>{app.platforms.map(platformLabel).join(', ')}</dd></div>}
      {version && <div><dt>{summaryOnly ? t('目录版本', 'Catalog version') : t('版本', 'Version')}</dt><dd>{version}</dd></div>}
      {released && <div><dt>{t('发布时间', 'Release date')}</dt><dd>{released}</dd></div>}
    </dl>
    {detail?.status === 'empty' && <p className="release-note">{t('尚未发布正式版', 'No stable release yet')}</p>}
    {downloads && detail?.has_apk === false && !detail.apk && detail.status !== 'empty' &&
      <p className="release-note">{t('此版本未找到 APK', 'No APK found for this release')}</p>}
    {downloads && <>
      <ApkPicker choice={choice} select={select} detail={detail} loading={loading} failed={failed} />
      <DetailDownload downloads={downloads} id={app.id} detail={loading || failed ? undefined : detail} choice={choice} />
    </>}
    {(detail?.status === 'available' || detail?.changelog) && <>
      <h3>{t('发布说明', 'Release notes')}</h3>
      <p className="changelog">{detail.changelog || t('此版本暂无发布说明', 'No notes for this release')}</p>
    </>}
  </>;
}
