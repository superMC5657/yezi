import { useContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { BadgeCheck, Bookmark, LoaderCircle, RefreshCw } from 'lucide-react';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import { buildAppRepoUrl, buildIssueUrl, formatHomepageDisplay, resolveExternalHomepageUrl } from '../../tauri/src/utils/appHelper';
import { formatStars } from '../../tauri/src/utils/formatStars';
import { catalog, usableApk, type Detail, type ProjectFacts } from './catalog';
import type { CatalogRow } from './commands';
import { setAction } from './actions';
import { AppIcon, forgeName, Loading, Notice, type OpenApp } from './components';
import { fetchError, type FetchError } from './discover';
import { AccountEntry } from './Account';
import { ApkPicker } from './ApkPicker';
import { DetailDownload, TaskReadErrors } from './Downloads';
import { ExternalLink } from './ExternalLink';
import { fetchReason } from './format';
import { chooseIcon } from './icons';
import { ImagePreview, type Gallery } from './ImagePreview';
import { LinkButton, type ManagementTarget } from './InstalledApps';
import { Markdown } from './Markdown';
import { Platform, project, type IconChoice } from './project';
import { Readme, useRendered, type Repository } from './Readme';
import { ReleaseFiles } from './ReleaseFiles';
import { Revision } from './revision';
import { Similar } from './Similar';
import type { Downloads } from './useDownloads';
import type { Exports } from './useExports';
import type { useFavorites } from './useFavorites';
import { useReadme } from './useReadme';
import { fill, t, shared, description, platformLabel } from './i18n';

function sameTargets(a: Detail | undefined, b: Detail) {
  if (!a || a.release_repo !== b.release_repo || a.version !== b.version || a.status !== b.status) return false;
  if (!a.apk && !b.apk) return true;
  return !!a.apk?.revision && a.apk.revision === b.apk?.revision;
}

function useDetail(id: string, automatic: boolean, offline: boolean, refreshOnOpen: boolean, revision?: string) {
  const [detail, setDetail] = useState<Detail>();
  const [choice, select] = useState<string>();
  const [failed, setFailed] = useState(false);
  const [reason, setReason] = useState<FetchError | null>(null);
  const [loading, setLoading] = useState(true);
  const [attempt, setAttempt] = useState(0);
  const [refreshes, setRefreshes] = useState(Number(refreshOnOpen));
  // A new snapshot may arrive while the user is waiting for a refresh receipt.
  const manual = useRef<{ request?: Promise<Detail>; origin?: Detail } | null>(refreshOnOpen ? {} : null);
  useLayoutEffect(() => {
    if (revision === undefined) return;
    const refresh = manual.current;
    let current = true;
    setLoading(true);
    setFailed(false);
    setReason(null);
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
        setReason(latest.failure ?? null);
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
    read().catch(error => {
      if (current) {
        select(undefined);
        setFailed(true);
        setReason(fetchError(error));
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
  return {
    detail, failed, reason, loading, choice, select, retry, refreshes,
    refresh: () => { manual.current = {}; setRefreshes(value => value + 1); retry(); },
  };
}

/** Puts the page back where it was left, as content arrives, until the user takes over. */
function useRestoredScroll(top?: number) {
  const page = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const view = page.current?.closest('main');
    if (!view || !page.current || !top || !window.ResizeObserver) return;
    const restore = () => { view.scrollTop = top; };
    const observer = new ResizeObserver(restore);
    observer.observe(page.current);
    restore();
    const stop = new AbortController();
    for (const gesture of ['pointerdown', 'wheel', 'keydown'])
      window.addEventListener(gesture, () => { observer.disconnect(); stop.abort(); }, { signal: stop.signal, capture: true });
    return () => { observer.disconnect(); stop.abort(); };
  }, [top]);
  return page;
}

/**
 * Projects outside the catalog may have several usable icons. The choice is kept on this device, so it is also
 * shown offline and on pages that read nothing by themselves. Changing it only needs a connection.
 */
function IconSource({ app, online, offline }: { app: CatalogRow; online: boolean; offline: boolean }) {
  const scope = useContext(Revision);
  const [choice, setChoice] = useState<IconChoice>();
  const [state, setState] = useState<'busy' | 'failed' | 'only'>();
  const [unread, setUnread] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const latest = useRef(0);
  useEffect(() => {
    const token = ++latest.current;
    async function read() {
      const own = () => token === latest.current;
      const show = (found: IconChoice) => { if (own() && found.app_id === app.id) { setChoice(found); setUnread(false); } };
      await project.iconSource(app.id, 'cached').then(show, () => { if (own()) setUnread(true); });
      // A first source may take a while to find. A failure keeps what this device knows.
      if (online && own()) await project.iconSource(app.id, 'normal').then(show, () => {});
    }
    void read();
    return () => { latest.current++; };
  }, [app.id, online, attempt]);
  async function next() {
    const token = ++latest.current;
    setState('busy');
    try {
      const found = await project.iconSource(app.id, 'next');
      if (token !== latest.current || found.app_id !== app.id) return;
      setChoice(found);
      chooseIcon(scope, app.id, found.image);
      setState(found.level === choice?.level ? 'only' : undefined);
    } catch {
      if (token === latest.current) setState('failed');
    }
  }
  const retry = () => setAttempt(value => value + 1);
  if (unread && !choice) return <div><dt>{t('图标来源', 'Icon source')}</dt><dd>
    <span role="alert">{t('读取失败', 'Could not load it')}</span>
    <button className="btn-fluent btn-fill" aria-label={`${shared('categories', 'retry')} ${t('图标来源', 'Icon source')}`} onClick={retry}>{shared('categories', 'retry')}</button>
  </dd></div>;
  if (!choice?.can_cycle) return null;
  const level = choice.level as 1 | 2 | 3 | 4 | 5;
  return <div><dt>{t('图标来源', 'Icon source')}</dt><dd>
    <span>{level >= 1 && level <= 5 ? shared('detail', `icon_level_${level}`) : t('尚未确定', 'Not decided yet')}</span>
    <button className="btn-fluent btn-fill" disabled={offline || state === 'busy'} aria-busy={state === 'busy'} onClick={next}>
      {t('换一个', 'Change')}</button>
    {state === 'only' && <span role="status">{t('没有其他可用图标', 'No other icon is available')}</span>}
    {state === 'failed' && <span role="alert">{t('未能更换，保留原图标', 'Couldn\'t change it. The icon is unchanged.')}</span>}
  </dd></div>;
}

/** A new issue in the source repository, filled in with what is known here. */
function feedbackUrl(repository: string, name: string, version: string, platform: string) {
  return buildIssueUrl(repository, fill(shared('detail', 'issue_feedback_title'), { name, version }),
    t(`## 环境\n- 叶子：${platform}\n- 应用版本：${version}\n\n## 问题描述\n\n## 复现步骤\n1. \n2. \n`,
      `## Environment\n- YeZi: ${platform}\n- App version: ${version}\n\n## What happened\n\n## Steps to reproduce\n1. \n2. \n`));
}

function Badge({ facts, app }: { facts?: ProjectFacts | null; app: CatalogRow }) {
  // A verified project keeps that mark even when it is also in the local library.
  if (facts?.verified) return <span className="status-tag"><BadgeCheck aria-hidden="true" />{shared('app', 'verified_badge')}</span>;
  if ((facts?.source ?? app.source) === 'local') return <span className="status-tag">{shared('app', 'local_badge')}</span>;
  return null;
}

function ReleaseNotes({ text, repository, ...rest }: {
  text: string; repository: Repository; appId: string; online: boolean; openImage: (gallery: Gallery) => void;
}) {
  const { html, pending } = useRendered(text, repository);
  return <div className="changelog">{!pending && <Markdown html={html} {...rest} />}</div>;
}

export function DetailPage({
  app, favorites, downloads, exports, automatic, offline, revision, refreshOnOpen, manage, open, scroll, readmeLanguage, setReadmeLanguage,
  previewing, preview,
}: {
  app: CatalogRow; favorites: ReturnType<typeof useFavorites>; downloads?: Downloads; exports: Exports; automatic: boolean;
  refreshOnOpen: boolean; manage: (target: ManagementTarget) => void; open: OpenApp;
  offline: boolean; revision?: string; scroll?: number;
  readmeLanguage?: string; setReadmeLanguage: (language: string) => void;
  /** The image preview has its own history entry, so Back closes it first. */
  previewing: boolean; preview: () => void;
}) {
  const platform = useContext(Platform);
  const { detail, failed, reason, loading, choice, select, refresh, refreshes, retry } = useDetail(app.id, automatic, offline, refreshOnOpen, revision);
  const online = automatic && !offline;
  const facts = detail?.project;
  const forge = facts?.forge ?? app.forge ?? 'github';
  const github = forge === 'github';
  const readme = useReadme({ id: app.id, online, refreshes, revision });
  const scope = useContext(Revision);
  useEffect(() => { if (detail && !loading) setAction(scope, app.id, detail.action ?? null); }, [scope, app.id, detail, loading]);
  const page = useRestoredScroll(scroll);
  const [gallery, setGallery] = useState<Gallery>();
  // A rebuilt page has no pictures yet. Drop the entry instead of showing an empty preview.
  const empty = previewing && !gallery;
  useEffect(() => { if (empty) history.back(); }, [empty]);
  const openImage = (next: Gallery) => { setGallery(next); preview(); };
  const saved = favorites.apps?.some(row => row.id === app.id);
  const busy = favorites.pending.has(app.id);
  const cached = detail?.cached_at != null;

  const summaryOnly = !detail || detail.status === 'uncached' || (detail.status === 'unavailable' && !cached);
  const version = summaryOnly ? detail?.catalog_version : detail.version;
  const released = summaryOnly ? detail?.catalog_released_at : detail.released_at;
  const host = facts?.forge_host || 'github.com';
  const [idOwner, idRepo] = app.id.split('/').slice(-2);
  const owner = facts?.owner || idOwner;
  const repository = { owner, repo: facts?.repo || idRepo, host };
  const sourceUrl = buildAppRepoUrl({ ...repository, forge_host: host });
  const site = facts && resolveExternalHomepageUrl(facts.homepage, sourceUrl);
  const name = facts?.name || app.name;
  const platforms = facts?.platforms.length ? facts.platforms : app.platforms;
  const release = detail?.release_repo?.split('/').slice(-2);
  const releaseUrl = release?.length === 2 ? buildAppRepoUrl({ forge_host: host, owner: release[0], repo: release[1] }) : undefined;
  return <div className="detail-page" ref={page}>
    <PageHeader title={name} icon={<AppIcon app={app} size="lg" online={online} />} />
    <Badge facts={facts} app={app} />
    <p className="intro">{description(app, detail)}</p>
    {(version || released || detail) && <dl className="release-facts">
      {version && <div><dt>{summaryOnly ? t('目录版本', 'Catalog version') : t('版本', 'Version')}</dt><dd>{version}</dd></div>}
      {released && <div><dt>{t('发布时间', 'Release date')}</dt><dd>{released}</dd></div>}
      <div><dt>{t('有效发布仓', 'Release repository')}</dt><dd>{detail?.release_repo
        ? <ExternalLink url={releaseUrl}>{detail.release_repo}</ExternalLink> : t('待确认', 'Unconfirmed')}</dd></div>
    </dl>}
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
    {!loading && failed && !offline && <Notice retry={refresh} subject={t('发布信息', 'release information')}>{reason
      ? t(`发布信息请求失败：${fetchReason[reason]()}。`, `Couldn't load release information: ${fetchReason[reason]()}. `)
      : t('发布信息请求失败，', 'Couldn\'t load release information. ')}{cached ? t('显示缓存详情', 'Showing cached details.') : t('显示本地概要', 'Showing the local summary.')}</Notice>}
    {detail?.is_stale && <p className="caption" role="status">{t('缓存已过期，发布信息可能有变化。', 'Cached details have expired. Release information may have changed.')}</p>}
    {!loading && detail?.status === 'uncached' && !failed &&
      <p className="caption">{t('详情尚未缓存，联网后可刷新。', 'No cached details yet. Connect to the internet to refresh.')}</p>}

    {detail?.status === 'empty' && <p className="release-note">{t('尚未发布正式版', 'No stable release yet')}</p>}
    {downloads && detail?.has_apk === false && !detail.apk && detail.status !== 'empty' &&
      <p className="release-note">{t('此版本未找到 APK', 'No APK found for this release')}</p>}
    {downloads && <>
      <ApkPicker choice={choice} select={select} detail={detail} loading={loading} failed={failed} />
      <DetailDownload downloads={downloads} id={app.id} detail={loading || failed ? undefined : detail} choice={choice} />
    </>}
    {(detail?.status === 'available' || detail?.changelog) && <>
      <h3>{t('发布说明', 'Release notes')}</h3>
      {detail.changelog ? <ReleaseNotes text={detail.changelog} repository={repository} appId={app.id} online={online} openImage={openImage} />
        : <p className="changelog">{t('此版本暂无发布说明', 'No notes for this release')}</p>}
    </>}
    {detail && <ReleaseFiles id={app.id} detail={detail} exports={exports} usable={!loading && !failed && !detail.is_stale} />}

    <h3>{t('项目信息', 'Project info')}</h3>
    <dl>
      <div><dt>{t('开发者', 'Developer')}</dt><dd><ExternalLink url={github ? `https://github.com/${owner}` : undefined}>{owner}</ExternalLink></dd></div>
      <div><dt>{t('源码仓', 'Source repository')}</dt><dd><ExternalLink url={sourceUrl}>{app.id}</ExternalLink></dd></div>
      {platform?.open_links && <div><dt>{shared('detail', 'issue_link')}</dt>
        <dd><ExternalLink url={feedbackUrl(sourceUrl, name, version ?? '', platformLabel(platform.platform))}>{t('在源码仓提交', 'Report in the source repository')}</ExternalLink></dd></div>}
      <div><dt>{t('托管源', 'Host')}</dt><dd>{forgeName({ forge })}{host !== 'github.com' && ' · ' + host}</dd></div>
      {(facts ? !facts.cataloged && facts.source !== 'local' : app.cataloged === false) && <div><dt>{t('收录状态', 'Catalog')}</dt>
        <dd>{t('未收录', 'Not in catalog')}</dd></div>}
      {site && <div><dt>{t('官方主页', 'Homepage')}</dt><dd><ExternalLink url={site}>{formatHomepageDisplay(site)}</ExternalLink></dd></div>}
      {facts?.license && <div><dt>{t('协议', 'License')}</dt><dd>{facts.license}</dd></div>}
      {facts && (facts.stars > 0 || facts.forks > 0) && <>
        <div><dt>{t('星标', 'Stars')}</dt><dd>{formatStars(facts.stars)}</dd></div>
        <div><dt>{t('复刻', 'Forks')}</dt><dd>{formatStars(facts.forks)}</dd></div>
      </>}
      {!!platforms?.length && <div><dt>{t('支持平台', 'Platforms')}</dt><dd>{platforms.map(platformLabel).join(', ')}</dd></div>}
      {!!facts?.alternatives.length && <div><dt>{t('可替代', 'Alternative to')}</dt><dd>{facts.alternatives.join(', ')}</dd></div>}
      {facts && !facts.cataloged && <IconSource app={app} online={online} offline={offline} />}
    </dl>
    <Similar id={app.id} revision={revision} stamp={detail?.cached_at ?? null} open={open} online={online} />
    <Readme readme={readme} online={online} source={sourceUrl} language={readmeLanguage} setLanguage={setReadmeLanguage} openImage={openImage} />
    {previewing && gallery && <ImagePreview gallery={gallery} clipboard={!!platform?.clipboard} />}
  </div>;
}
