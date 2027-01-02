//! 应用详情决议深模块：完整详情（`AppDetail`）、平台轻量回填（`platforms_lite`）与轻量 Release
//! 三条读取路径的唯一编排点。
//!
//! 内部收口 `Cache TTL` 快径、GitHub ETag 条件请求、多源 `ForgeProvider` 拉取、
//! `Checksum Manifest` 填充、失败旧缓存（`is_stale`）降级、空 `releases` 与占位简介自愈、
//! `AppIconCycle` 归并、`persist_detail_bundle` 同事务落盘、`repo_card_cache` 平台写回与
//! `CatalogService` 内存回写。命令层只做参数校验与返回映射。

use crate::db::release_evidence::ReleaseEvidence;
use crate::forge::{
    ForgeProvider, ForgeRegistry, ForgeType, RepositoryUrlParser, UniversalRepoCoord,
};
use crate::github::catalog_service::{CatalogProjection, CatalogVersion};
use crate::github::http::{BatchStop, EtagGetOutcome};
use crate::github::metrics::{Sample, Scene};
use crate::github::readme_fetch::{DownloadedReadme, ReadmeFetch};
use crate::github::refresh::{RefreshMode, Resource};
use crate::github::release_fetch::{
    apply_release_cache_effects, decide_shallow_release, extract_release_tag, ShallowError,
    ShallowMiss, ShallowRelease, ShallowSource,
};
use crate::github::CatalogService;
use crate::log_support::HttpDiag;
use crate::models::{AppCore, AppDetail, PlatformOutcome, PlatformsLiteResult};
use crate::repositories::{DetailRepository, EtagWrite};
use crate::{CatalogHost, RequestCredential};
use std::collections::HashMap;
use yezi_model::{FetchErrorKind, FetchFailure};

mod updates;
pub use updates::{release_checks, UpdateBatch, UpdateKind, UpdateTarget, BATCH_SIZE};

/// 远端数据源注入点：生产取 `Default`；测试把 GitHub API 基址指向本地 mock，
/// 并以 mock adapter 替换多源 `ForgeProvider`（缓存键恒为 `api.github.com` 形态）。
#[derive(Clone, Copy, Default)]
pub struct DetailSources<'a> {
    pub github_api_base: Option<&'a str>,
    pub forge: Option<&'a dyn ForgeProvider>,
}

impl<'a> DetailSources<'a> {
    fn provider(&self, forge: ForgeType) -> &'a dyn ForgeProvider {
        self.forge
            .unwrap_or_else(|| ForgeRegistry::provider_for(forge))
    }
}

/// 轻量 Release 投影：最新 tag、说明与发布时间（Unix 秒，未知为 `None`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LightweightRelease {
    /// Present only for release queries that require device compatibility checks.
    pub asset_sizes: std::collections::BTreeMap<String, u64>,
    pub target: Option<crate::models::SharedReleaseTarget>,
    pub release_id: Option<String>,
    pub tag: String,
    pub body: String,
    pub published_at: Option<i64>,
    /// 仅本次远端返回的版本或经 304 重验的同一份 ETag 载荷可作为更新判定依据。
    pub remote_confirmed: bool,
    pub asset_digests: std::collections::BTreeMap<String, String>,
    pub missing_asset: Option<String>,
}

/// 详情缓存 TTL（秒）；`0` 表示每次实时校验。
pub(crate) fn detail_ttl_secs(db: &crate::db::Database) -> i64 {
    let m = db.get_detail_cache_ttl_minutes();
    if m <= 0 {
        return 0;
    }
    m * 60
}

/// 仅 stale 结果（`is_stale == Some(true)`）跳过持久化；fresh 结果（含双空）一律落盘。
fn should_skip_persist(is_stale: Option<bool>) -> bool {
    is_stale == Some(true)
}

fn non_github_coord(clean_id: &str) -> Option<UniversalRepoCoord> {
    RepositoryUrlParser::parse(clean_id).filter(|c| c.forge != ForgeType::GitHub)
}

fn host_token(state: &dyn CatalogHost, coord: &UniversalRepoCoord) -> Option<String> {
    let db = state.db().ok()?;
    crate::oauth::resolve_host_token(&db, coord.forge, &coord.host, state.github_token_slot())
}

/// 只读快照沿用详情的 TTL 和发布证据校验，过期行仅供离线阅读。
pub fn cached_app_detail(
    state: &dyn CatalogHost,
    clean_id: &str,
) -> crate::AppResult<Option<AppDetail>> {
    if let Some(hit) = project_from_cache(state, clean_id, true) {
        return Ok(Some(hit.detail));
    }
    let db = state.db()?;
    Ok(db.in_read_scope(|| {
        DetailRepository::try_project_detail(&db, state.catalog(), clean_id, None, true)
    })?)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct DetailMode {
    refresh: RefreshMode,
    require_release_status: bool,
}

impl From<RefreshMode> for DetailMode {
    fn from(refresh: RefreshMode) -> Self {
        Self {
            refresh,
            require_release_status: false,
        }
    }
}

/// 一次详情读取。`failure` 说明为什么只能给出过期的本机详情。
#[derive(Debug, Clone)]
pub struct DetailFetch {
    pub detail: AppDetail,
    pub failure: Option<FetchErrorKind>,
}

impl From<AppDetail> for DetailFetch {
    fn from(detail: AppDetail) -> Self {
        Self {
            detail,
            failure: None,
        }
    }
}

/// 需要明确区分未发版和查询失败的读取。目录默认版本不能证明已有 Release。
pub async fn resolve_release_detail(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    force_refresh: bool,
) -> crate::AppResult<DetailFetch> {
    resolve_app_detail_shared(
        state,
        sources,
        clean_id,
        DetailMode {
            refresh: Resource::Detail.mode(force_refresh),
            require_release_status: true,
        },
    )
    .await
}

/// 应用详情决议（`clean_id` 须已归一）：非强制时 TTL 命中直返缓存；否则按 forge 拉取远端并落库，
/// 瞬时失败仅返回带 `is_stale = true` 的旧缓存，无旧缓存时返回错误，不污染 SQLite。
pub async fn resolve_app_detail(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    force_refresh: bool,
) -> crate::AppResult<AppDetail> {
    resolve_app_detail_shared(
        state,
        sources,
        clean_id,
        Resource::Detail.mode(force_refresh).into(),
    )
    .await
    .map(|fetched| fetched.detail)
}

/// 跳过 `app_details` TTL 快径、直接走条件请求重验的详情决议（安装/更新下载前使用）：
/// 版本未变时 GitHub 仍返回 `304`（复用本地正文），版本已推进时立刻用最新载荷重建详情与资产；
/// 若网络失败降级为过期缓存且 `update_results` 已知存在更新版本，则拒绝静默回退旧版。
pub async fn resolve_app_detail_revalidated(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
) -> crate::AppResult<AppDetail> {
    let detail =
        resolve_app_detail_shared(state, sources, clean_id, RefreshMode::Revalidate.into())
            .await?
            .detail;
    if detail.is_stale == Some(true) {
        if let Ok(db) = state.db() {
            if let Some(known_latest) =
                known_newer_non_node_update(&db, clean_id, &detail.core.latest_version)
            {
                return Err(crate::AppError::new(format!(
                    "无法获取最新版本 {} 的安装包信息（本地缓存仍为 {}），请检查网络后重试",
                    known_latest, detail.core.latest_version
                )));
            }
            if is_cached_detail_behind_local_truth(state, &db, clean_id, &detail) {
                return Err(crate::AppError::new(
                    "无法确认当前发布文件，原缓存已与发布来源不符，请刷新后重试".to_string(),
                ));
            }
        }
    }
    Ok(detail)
}

struct DetailFlight;

fn detail_key(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    id: &str,
    mode: DetailMode,
    auth: &RequestCredential,
) -> impl Eq + std::hash::Hash + Clone + Send + Sync + 'static {
    (
        id.to_owned(),
        mode,
        auth.key(),
        sources.github_api_base.map(str::to_owned),
        sources
            .forge
            .map(|provider| provider as *const dyn ForgeProvider as *const () as usize),
        state.catalog().projection_version(),
        crate::github::detail_fetch::checksum_host_stamp(state.asset_target_host()),
    )
}

async fn resolve_app_detail_shared(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    mode: DetailMode,
) -> crate::AppResult<DetailFetch> {
    let canonical =
        crate::forge::canonical_app_id(clean_id).unwrap_or_else(|| clean_id.trim().to_owned());
    let auth = match non_github_coord(&canonical) {
        Some(coord) => RequestCredential::capture(state, coord.forge, &coord.host)?,
        None => RequestCredential::github(state)?,
    };
    let auth_key = auth.key();
    let key = detail_key(state, sources, &canonical, mode, &auth);
    let table = state
        .signals()
        .request_flights()
        .get::<DetailFlight, _, crate::AppResult<DetailFetch>>();
    auth.scope(
        state.signals(),
        crate::request_scope::memo_scope(auth_key, async {
            let outcome = table
                .run(key, || {
                    Box::pin(Scene::Detail.track(resolve_app_detail_inner(
                        state, sources, &canonical, mode, &auth,
                    )))
                })
                .await;
            if let Ok(fetched) = outcome.as_ref() {
                auth.check_current(state)?;
                if fetched.detail.is_stale == Some(true) {
                    Scene::Detail.record(Sample::Stale);
                }
            }
            outcome.as_ref().clone()
        }),
    )
    .await
}

async fn resolve_app_detail_inner(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    mode: DetailMode,
    auth: &RequestCredential,
) -> crate::AppResult<DetailFetch> {
    auth.check_current(state)?;
    let start = std::time::Instant::now();
    let force_refresh = !mode.refresh.allow_etag();
    if mode.refresh.use_local() {
        if let Some(hit) =
            project_from_cache(state, clean_id, true).filter(|hit| {
                !mode.require_release_status
                    || non_github_coord(clean_id).is_some()
                    || hit.detail.has_confirmed_release()
                    || hit.detail.release.as_ref().is_some_and(|release| {
                        release.status == crate::models::ReleaseStatus::Empty
                    })
            })
        {
            Scene::Detail.record(Sample::Local);
            let mut ev = crate::z_log::WideEvent::new("detail", "fetch ok").with_started(start);
            ev.field("via", "cache:db").dev("cache_why", "ttl_hit");
            ev.info();
            if let Some(hint) = hit.platform_backfill {
                persist_cached_platform_backfill(state, hint).await;
            }
            return Ok(hit.detail.into());
        }
    }
    if let Some(coord) = non_github_coord(clean_id) {
        return Ok(resolve_forge_detail(
            state,
            sources,
            clean_id,
            coord,
            force_refresh,
            start,
            auth,
        )
        .await?);
    }
    let mut result = resolve_github_detail(state, sources, clean_id, mode, start, auth).await;
    if matches!(&result, Err(e) if e.message == RELEASE_CACHE_MOVED) {
        result = resolve_github_detail(
            state,
            sources,
            clean_id,
            DetailMode {
                refresh: RefreshMode::Revalidate,
                ..mode
            },
            start,
            auth,
        )
        .await;
    }
    result.map_err(|error| match error.message.as_str() {
        RELEASE_CACHE_MOVED | CATALOG_CHANGED | RELEASE_SUPERSEDED => {
            crate::AppError::ReleaseChanged
        }
        _ => error.into(),
    })
}

/// 若非 Node 包管理器应用在 `update_results` 已有严格高于 `current_version` 的新版本，返回该已知最新版本。
fn known_newer_non_node_update(
    db: &crate::db::Database,
    clean_id: &str,
    current_version: &str,
) -> Option<String> {
    let is_node_pm = db
        .get_installed_app(clean_id)
        .ok()
        .flatten()
        .is_some_and(|app| yezi_model::is_node_pm_install_method(&app.install_method));
    if is_node_pm {
        return None;
    }
    let (known_latest, _) = db.get_cached_update_version(clean_id).ok().flatten()?;
    yezi_model::is_version_newer(current_version.trim(), &known_latest).then_some(known_latest)
}

fn forge_checksum_key(app_id: &str) -> String {
    format!("yezi:forge-checksum-projection:{app_id}")
}

/// 读侧版本漂移兜底：若 `api_etag_cache` 或 `update_results` 已记录更新的版本（存量脏库），
/// 即使 `app_details` 仍在 TTL 内也不再命中，交由条件请求/重拉自愈。
fn is_cached_detail_behind_local_truth(
    state: &dyn CatalogHost,
    db: &crate::db::Database,
    clean_id: &str,
    detail: &AppDetail,
) -> bool {
    let cached_ver = detail.core.latest_version.trim();
    if non_github_coord(clean_id).is_none() {
        if db
            .release_evidence(clean_id)
            .is_ok_and(|row| row.is_some_and(|known| !known.matches_detail(detail)))
        {
            return true;
        }
        if let Ok(coords) = state.catalog().get_release_coordinates(clean_id) {
            let repo = format!("{}/{}", coords.owner, coords.repo);
            if detail
                .release
                .as_ref()
                .is_none_or(|row| !row.repo.eq_ignore_ascii_case(&repo))
            {
                return true;
            }
            let rel_ep = crate::github::github_latest_release_endpoint(&coords.owner, &coords.repo);
            let marker_ep = crate::github::detail_fetch::projection_etag_key(&rel_ep);
            // Snapshot both validators in one SQLite statement; do not mix a
            // lightweight read and another process's later full projection.
            if let Ok(mut rows) = db.get_detail_etag_rows(&[&rel_ep, &marker_ep]) {
                if let Some((etag, raw)) = rows.remove(&rel_ep).and_then(|(etag, payload)| {
                    serde_json::from_str::<crate::github::models::GitHubReleaseResponse>(&payload)
                        .ok()
                        .map(|raw| (etag, raw))
                }) {
                    let projected = rows.get(&marker_ep);
                    if raw.tag_name.trim() != cached_ver
                        || !crate::github::detail_fetch::permits_cached_projection(
                            &raw,
                            Some(&etag),
                            projected.map(|(e, _)| e.as_str()),
                        )
                        || !crate::github::detail_fetch::permits_cached_checksum_host(
                            &raw,
                            projected.map(|(_, policy)| policy.as_str()),
                            &crate::github::detail_fetch::checksum_host_stamp(
                                state.asset_target_host(),
                            ),
                        )
                        || !crate::github::detail_fetch::release_projection_matches(detail, &raw)
                    {
                        return true;
                    }
                }
            }
        }
    }
    if non_github_coord(clean_id).is_some()
        && db
            .get_etag(&forge_checksum_key(clean_id))
            .ok()
            .flatten()
            .as_deref()
            != Some(&crate::github::detail_fetch::checksum_host_stamp(
                state.asset_target_host(),
            ))
    {
        return true;
    }
    known_newer_non_node_update(db, clean_id, cached_ver).is_some()
}

struct CachedDetailProjection {
    detail: AppDetail,
    platform_backfill: Option<PlatformBackfill>,
}

struct PlatformBackfill {
    id: String,
    revision: u64,
    platforms: Vec<String>,
    inputs: crate::db::details::DetailPlatformInputs,
}

/// Read-only detail projection plus a separate, versioned write hint.
fn project_from_cache(
    state: &dyn CatalogHost,
    clean_id: &str,
    ttl_gated: bool,
) -> Option<CachedDetailProjection> {
    let db = state.db().ok()?;
    db.in_read_scope(|| {
        let ttl = ttl_gated.then(|| detail_ttl_secs(&db));
        let before = state.catalog().projection_version();
        let Some(detail) =
            DetailRepository::project_detail(&db, state.catalog(), clean_id, ttl, !ttl_gated)
        else {
            return Ok(None);
        };
        if ttl_gated && is_cached_detail_behind_local_truth(state, &db, clean_id, &detail) {
            return Ok(None);
        }
        let platform_backfill = if ttl_gated
            && !detail.is_private
            && detail.is_stale != Some(true)
            && !detail.core.platforms.is_empty()
            && state.catalog().is_cataloged(clean_id)
            && before == state.catalog().projection_version()
            && db.catalog_projection_revision().ok() == Some(before.revision)
        {
            db.detail_platform_inputs(clean_id)
                .ok()
                .flatten()
                .map(|inputs| PlatformBackfill {
                    id: clean_id.to_owned(),
                    revision: before.revision,
                    platforms: detail.core.platforms.clone(),
                    inputs,
                })
        } else {
            None
        };
        Ok(Some(CachedDetailProjection {
            detail,
            platform_backfill,
        }))
    })
    .ok()
    .flatten()
}

fn commit_cached_platform_backfill(
    db: &crate::db::Database,
    hint: PlatformBackfill,
) -> rusqlite::Result<Option<CatalogProjection>> {
    db.with_immediate_transaction(|| {
        if db.catalog_projection_revision()? != hint.revision
            || db.detail_platform_inputs(&hint.id)?.as_ref() != Some(&hint.inputs)
        {
            return Ok(None);
        }
        CatalogService::stage_platform_backfill_in_tx(db, &hint.id, &hint.platforms)
    })
}

async fn persist_cached_platform_backfill(state: &dyn CatalogHost, hint: PlatformBackfill) {
    let db = state.db_handle().clone();
    match tokio::task::spawn_blocking(move || {
        let db = db.lock().map_err(|e| e.to_string())?;
        commit_cached_platform_backfill(&db, hint).map_err(|e| e.to_string())
    })
    .await
    {
        Ok(Ok(Some(projection))) => state.catalog().publish_projection(projection),
        Ok(Ok(None)) => {}
        Ok(Err(err)) => log::warn!(target: "detail", "platform cache backfill failed: {err}"),
        Err(err) => log::warn!(target: "detail", "platform cache backfill worker failed: {err}"),
    }
}

/// 详情失败的统一降级：有旧行即返回 stale 投影并附上原因，否则透传错误。
fn stale_or_fail(
    state: &dyn CatalogHost,
    clean_id: &str,
    err: FetchFailure,
    via: Option<String>,
    start: std::time::Instant,
) -> Result<DetailFetch, FetchFailure> {
    let reason = "fetch_error";
    if let Some(fallback) = project_from_cache(state, clean_id, false) {
        let mut ev = crate::z_log::WideEvent::new("detail", "fetch stale").with_started(start);
        ev.field("via", "cache:stale")
            .field("reason", reason)
            .field("kind", err.kind.as_str())
            .dev_opt("forge", via.as_deref());
        ev.warn();
        return Ok(DetailFetch {
            detail: fallback.detail,
            failure: Some(err.kind),
        });
    }
    let mut ev = crate::z_log::WideEvent::new("detail", "fetch failed").with_started(start);
    ev.field("reason", reason)
        .field("kind", err.kind.as_str())
        .dev_opt("forge", via.as_deref());
    ev.warn();
    Err(err)
}

/// 多源 forge 段：repo + latest release 并发拉取、`Checksum Manifest` 填充并合成详情落库。
async fn resolve_forge_detail(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    coord: UniversalRepoCoord,
    is_force: bool,
    start: std::time::Instant,
    auth: &RequestCredential,
) -> Result<DetailFetch, FetchFailure> {
    let version = state.catalog().projection_version();
    let token = auth.token();
    let cached_detail = if is_force {
        None
    } else {
        state
            .db()
            .ok()
            .and_then(|db| db.get_app_detail(clean_id, None).ok().flatten())
    };
    let provider = sources.provider(coord.forge);
    let via = format!("forge:{}", coord.forge.as_str());
    let (repo_info, mut release_info) = match tokio::try_join!(
        provider.fetch_repo(&coord.host, &coord.owner, &coord.repo, token),
        provider.fetch_latest_release(&coord.host, &coord.owner, &coord.repo, token)
    ) {
        Ok(pair) => pair,
        Err(e) => return stale_or_fail(state, clean_id, e, Some(via), start),
    };

    let now = crate::now_secs();
    let version_changed = cached_detail
        .as_ref()
        .map(|c| c.core.latest_version != release_info.tag_name)
        .unwrap_or(true);
    let host = state.asset_target_host();
    let checksum_host = crate::github::detail_fetch::checksum_host_stamp(host);
    let checksum_key = forge_checksum_key(clean_id);
    // A repeated release with the same tag can still change its attached
    // manifests; bind a negative result to the same inputs as well as host.
    let mut assets = release_info
        .assets
        .iter()
        .map(|a| {
            (
                &a.name,
                &a.download_url,
                a.size_bytes,
                &a.sha256,
                &a.upstream_id,
            )
        })
        .collect::<Vec<_>>();
    assets.sort_unstable();
    let fingerprint = yezi_model::sha256_digest_hex(
        &serde_json::to_vec(&(&release_info.tag_name, assets)).map_err(|e| e.to_string())?,
    );
    let same_checksum_plan = state
        .db()
        .ok()
        .and_then(|db| db.get_etag_and_payload(&checksum_key).ok().flatten())
        .is_some_and(|(prior_host, prior_assets)| {
            prior_host == checksum_host && prior_assets == fingerprint
        });
    let skip_checksum = same_checksum_plan
        && crate::github::detail_fetch::should_skip_checksum_fetch(
            cached_detail.as_ref(),
            version_changed,
            now,
        );
    let client = crate::forge::http::api_client();
    let (chk_step, chk_why) = crate::github::detail_fetch::fill_release_checksums(
        &mut release_info.assets,
        &client,
        skip_checksum,
        host,
    )
    .await;

    let size_gate = crate::release_assets::size_gate_for_forge(coord.forge);
    let deduced_platforms = crate::release_assets::heal_release_assets_with_gate(
        &mut release_info.assets,
        &coord.repo,
        host,
        size_gate,
    );

    let catalog_item = state.catalog().get_catalog_item(clean_id);
    let platforms = crate::github::detail_assets::resolve_platforms_catalog_first(
        deduced_platforms,
        catalog_item.as_ref().map(|i| i.platforms.as_slice()),
    );
    let license = catalog_item
        .as_ref()
        .map(|i| i.license.trim())
        .filter(|l| crate::github::models::CatalogItem::is_concrete_license(l))
        .map(str::to_string)
        .unwrap_or_else(|| "OpenSource".to_string());
    let homepage = crate::github::detail_fetch::resolve_homepage(
        repo_info.homepage.as_deref(),
        catalog_item.as_ref().and_then(|i| i.homepage.as_deref()),
        &coord.host,
        &coord.owner,
        &coord.repo,
    );
    let mut detail = AppDetail {
        release_target: None,
        release: None,
        core: AppCore {
            id: clean_id.to_string(),
            name: repo_info.name.clone(),
            description_en: repo_info.description.clone(),
            owner: coord.owner.clone(),
            repo: coord.repo.clone(),
            icon: String::new(),
            icon_bg: crate::github::http::DEFAULT_ICON_BG.to_string(),
            description: repo_info.description.clone().unwrap_or_default(),
            stars: repo_info.stars,
            forks: repo_info.forks,
            license,
            latest_version: release_info.tag_name,
            is_verified: catalog_item
                .as_ref()
                .map(|i| i.is_verified)
                .unwrap_or(false),
            category: "external".to_string(),
            category_name: "跨平台开源".to_string(),
            forge: Some(coord.forge.as_str().to_string()),
            forge_host: Some(coord.host.clone()),
            homepage,
            platforms,
            is_cataloged: None,
            source: None,
            status: None,
            added_at: None,
            released_at: None,
            alternatives: catalog_item
                .as_ref()
                .map(crate::github::alternatives::resolved_alternatives)
                .unwrap_or_default(),
        },
        changelog: release_info.body.unwrap_or_default(),
        readme_markdown: format!(
            "# {}\n\n{}",
            repo_info.name,
            repo_info.description.unwrap_or_default()
        ),
        readme_variants: None,
        releases: release_info.assets,
        cached_at: Some(now),
        is_stale: None,
        is_private: false,
    };
    if let Some(ref cat) = catalog_item {
        cat.overlay_detail_core(&mut detail.core);
    }

    let mut db_ms: Option<u128> = None;
    if let Ok(db) = state.db() {
        auth.check(state, &db)?;
        check_catalog_generation(state, version)?;
        state.catalog().stamp_detail(&mut detail);
        let start_db = std::time::Instant::now();
        if detail.core.icon.trim().is_empty() {
            restore_existing_cycle_icon(&db, clean_id, &mut detail);
        }
        let marker = EtagWrite {
            url: checksum_key,
            etag: checksum_host,
            payload: fingerprint,
            timestamp: now,
        };
        persist_detail_and_sync_catalog(state, &db, clean_id, &detail, None, &[marker], version)?;
        db_ms = Some(start_db.elapsed().as_millis());
    } else {
        state.catalog().stamp_detail(&mut detail);
    }
    let mut ev = crate::z_log::WideEvent::new("detail", "fetch ok").with_started(start);
    ev.field("via", &via).dev_opt("chk", chk_why.as_deref());
    if is_force {
        ev.dev("force", true);
    }
    ev.step(chk_step);
    if let Some(d_ms) = db_ms {
        ev.step(format!("db:{}ms", d_ms));
    }
    ev.info();
    Ok(detail.into())
}

/// 详情 ETag 预读（单次查询）：release / repo / readme 三端点的 `(etag, payload)`。
fn prefetch_detail_etags(
    db: &crate::db::Database,
    owner: &str,
    repo: &str,
    release_owner: &str,
    release_repo: &str,
) -> rusqlite::Result<crate::github::detail_fetch::DetailEtagPrefetch> {
    let release_ep = crate::github::github_latest_release_endpoint(release_owner, release_repo);
    let repo_ep = crate::github::github_repo_endpoint(owner, repo);
    let readme_ep = crate::github::github_readme_endpoint(owner, repo);
    let projection_ep = crate::github::detail_fetch::projection_etag_key(&release_ep);
    let mut rows = db.get_detail_etag_rows(&[&release_ep, &repo_ep, &readme_ep, &projection_ep])?;
    let mut take = |ep: &str| {
        rows.remove(ep)
            .map_or((None, None), |(e, p)| (Some(e), Some(p)))
    };
    let (release_etag, release_payload) = take(&release_ep);
    let (repo_etag, repo_payload) = take(&repo_ep);
    let (readme_etag, readme_payload) = take(&readme_ep);
    let (projected_release_etag, projected_checksum_host) = take(&projection_ep);
    Ok(crate::github::detail_fetch::DetailEtagPrefetch {
        require_release_status: false,
        tracked_asset: None,
        release_etag,
        release_payload,
        projected_release_etag,
        projected_checksum_host,
        repo_etag,
        repo_payload,
        readme_etag,
        readme_payload,
        iconless: crate::icons::is_known_iconless(db, owner, repo),
    })
}

/// GitHub full 段：ETag 条件请求 + repo/README/平台/Checksum 全量组装落库。
async fn resolve_github_detail(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    mode: DetailMode,
    start: std::time::Instant,
    auth: &RequestCredential,
) -> Result<DetailFetch, FetchFailure> {
    let is_force = !mode.refresh.allow_etag();
    let version = state.catalog().projection_version();
    let token = auth.token();
    let coords = match state.catalog().get_repo_coordinates(clean_id) {
        Ok(c) => c,
        Err(e) => {
            if let Some(fallback) = project_from_cache(state, clean_id, false) {
                let mut ev =
                    crate::z_log::WideEvent::new("detail", "fetch stale").with_started(start);
                ev.field("via", "cache:stale")
                    .field("reason", "unknown_coords");
                ev.warn();
                return Ok(fallback.detail.into());
            }
            let mut ev = crate::z_log::WideEvent::new("detail", "fetch failed").with_started(start);
            ev.field("reason", "unknown_coords");
            ev.warn();
            return Err(e.into());
        }
    };
    let req_started_secs = crate::now_secs();
    if is_force {
        state
            .catalog_ctx()
            .readme
            .invalidate_readme_cache(&coords.owner, &coords.repo, clean_id);
    }
    let start_epoch = state.catalog_ctx().readme.current_readme_epoch(clean_id);
    let target = state.catalog().get_release_coordinates(clean_id)?;
    let (mut prefetch, cached_detail, release_watch) = {
        let db = state.db()?;
        db.in_read_scope(|| {
            let mut prefetch = prefetch_detail_etags(
                &db,
                &coords.owner,
                &coords.repo,
                &target.owner,
                &target.repo,
            )?;
            prefetch.tracked_asset = db.tracked_asset(clean_id)?;
            let cached = db.get_app_detail(clean_id, None)?;
            let watch = ReleaseCacheWatch {
                owner: target.owner.clone(),
                repo: target.repo.clone(),
                revalidating: mode.refresh == RefreshMode::Revalidate,
                evidence: db.release_evidence(clean_id)?,
                local_release: db.local_release_snapshot(clean_id)?,
                initial: ReleaseCacheSnapshot::new(&prefetch, cached.as_ref()),
            };
            // 旧正文与校验器仍供 CAS 使用，但冲突的正文不可通过 304 恢复。
            if watch
                .evidence
                .as_ref()
                .zip(prefetch.release_payload.as_deref())
                .is_some_and(|(known, raw)| !known.accepts_payload(raw))
            {
                prefetch.release_payload = None;
                prefetch.release_etag = None;
            }
            Ok(if is_force {
                (
                    crate::github::detail_fetch::DetailEtagPrefetch {
                        tracked_asset: prefetch.tracked_asset,
                        iconless: prefetch.iconless,
                        ..Default::default()
                    },
                    None,
                    watch,
                )
            } else {
                (prefetch, cached, watch)
            })
        })
        .map_err(|e| e.to_string())?
    };
    prefetch.require_release_status = mode.require_release_status;
    let prev_version = cached_detail
        .as_ref()
        .map(|c| c.core.latest_version.clone());

    let mut out = match state
        .catalog()
        .fetch_app_detail(
            clean_id,
            prefetch,
            cached_detail,
            token,
            sources.github_api_base,
            state.asset_target_host(),
        )
        .await
    {
        Ok(out) => out,
        Err(err) => return stale_or_fail(state, clean_id, err, None, start),
    };

    let now = crate::now_secs();
    out.detail.cached_at = Some(now);
    // 并发竞态兜底：若 `get_readme_variants` 在本次详情网络请求期间先一步完成（且未触发失效/TTL=0），
    // 落盘前从内存备忘回填变体，避免 `upsert_app_detail` 把 `readme_variants_json` 覆写为 NULL。
    if !is_force
        && out.detail.readme_variants.is_none()
        && out.detail.is_stale != Some(true)
        && state.catalog_ctx().readme.current_readme_epoch(clean_id) == start_epoch
    {
        let ttl_secs = state.db().ok().map(|db| detail_ttl_secs(&db)).unwrap_or(0);
        if ttl_secs > 0 {
            let version_changed =
                prev_version.as_deref() != Some(out.detail.core.latest_version.as_str());
            let min_written_at = version_changed.then_some(req_started_secs);
            if let Some(memo) = state.catalog_ctx().readme.cached_readme_variants_since(
                clean_id,
                ttl_secs,
                min_written_at,
            ) {
                out.detail.readme_variants = Some(memo);
            }
        }
    }
    let icon_cache_probe = if should_skip_persist(out.detail.is_stale) {
        None
    } else {
        probe_detail_icon_cycle(
            state,
            clean_id,
            &out.detail,
            out.icon_resolution.as_ref(),
            now,
        )
        .await
    };
    let (persisted, db_ms) = persist_github_detail(
        state,
        clean_id,
        &mut out.detail,
        out.icon_resolution.as_ref(),
        &out.etag_writes,
        GithubPersist {
            now,
            version,
            watch: Some(&release_watch),
            clear_validators: out.release_without_validator,
            confirmed: out.confirmed_release,
            icon_cache_probe,
            auth,
        },
    )?;
    if !persisted && out.detail.is_stale == Some(true) {
        let url = crate::github::github_readme_endpoint(&coords.owner, &coords.repo);
        if let Some(write) = out.etag_writes.iter().find(|w| w.url == url) {
            state.catalog_ctx().readme.offer_download(
                clean_id,
                start_epoch,
                DownloadedReadme {
                    etag: write.etag.clone(),
                    text: write.payload.clone(),
                },
            );
        }
    }
    out.diag.steps.push(if persisted {
        format!("db:{}ms", db_ms)
    } else {
        "db:skip(stale)".to_string()
    });

    let is_stale = out.detail.is_stale == Some(true);
    let via = if out.release_cache_written {
        "network"
    } else if is_stale {
        "cache:stale"
    } else {
        "cache:304"
    };
    let action = if is_stale { "fetch stale" } else { "fetch ok" };
    let mut ev = crate::z_log::WideEvent::new("detail", action).with_started(start);
    ev.field("via", via)
        .dev("force", is_force)
        .dev_opt("rate", out.diag.rate_summary.as_deref())
        .dev_opt("chk", out.diag.checksum_why.as_deref());
    for s in out.diag.steps {
        ev.step(s);
    }
    if is_stale {
        ev.warn();
    } else {
        ev.info();
    }
    Ok(out.detail.into())
}

/// 详情无图标时从已确认的 `app_icon_cycles` 恢复选定图标（跳过显式置空的 L5）。
fn restore_existing_cycle_icon(db: &crate::db::Database, clean_id: &str, detail: &mut AppDetail) {
    if let Ok(Some(existing_cycle)) = db.get_icon_cycle(clean_id) {
        if existing_cycle.pinned
            || (existing_cycle.level != 5 && !existing_cycle.selected_url.trim().is_empty())
        {
            detail.core.icon = existing_cycle.selected_url.clone();
        }
    }
}

/// 原子写入详情捆绑并在提交成功后同步刷新内存目录索引；失败时保持内存索引不变。
fn persist_detail_and_sync_catalog(
    state: &dyn CatalogHost,
    db: &crate::db::Database,
    clean_id: &str,
    detail: &AppDetail,
    staged_cycle: Option<&crate::db::AppIconCycle>,
    etag_writes: &[EtagWrite],
    version: CatalogVersion,
) -> Result<bool, String> {
    match DetailRepository::persist_detail_bundle_at_revision(
        db,
        clean_id,
        detail,
        staged_cycle,
        etag_writes,
        Some(version.revision),
    ) {
        Ok(true) => {
            state.catalog().update_catalog_item_from_detail(detail);
            Ok(true)
        }
        Ok(false) => {
            let _ = state.catalog().sync_from_db(db);
            Err(CATALOG_CHANGED.into())
        }
        Err(_) => {
            log::warn!(
                target: "detail",
                "persist_detail_bundle failed; keeping in-memory catalog unchanged"
            );
            Ok(false)
        }
    }
}

/// 未收录应用的占位简介治愈：用 `api_etag_cache` 中仓库 JSON 的真实简介回填。
fn heal_placeholder_descriptions(db: &crate::db::Database, detail: &mut AppDetail) {
    use crate::github::models::is_placeholder_description;
    let need_desc = is_placeholder_description(&detail.core.description);
    let need_en = match detail.core.description_en.as_deref() {
        Some(s) => s.trim().is_empty() || is_placeholder_description(s),
        None => true,
    };
    if !(need_desc || need_en) {
        return;
    }
    if let Some(real) = crate::github::detail_fetch::repo_real_description_from_etag(
        db,
        &detail.core.owner,
        &detail.core.repo,
    ) {
        if need_desc {
            detail.core.description = real.clone();
        }
        if need_en {
            detail.core.description_en = Some(real);
        }
    }
}

/// 把本次图标决议并入 `AppIconCycle`（缺行新建）；返回待同事务落盘的轮换行。
fn stage_detail_icon_cycle(
    state: &dyn CatalogHost,
    db: &crate::db::Database,
    clean_id: &str,
    detail: &AppDetail,
    icon_resolution: Option<&crate::icons::DetailIconResolution>,
    now: i64,
) -> Option<(crate::db::AppIconCycle, bool)> {
    let icon_trimmed = detail.core.icon.trim().to_owned();
    if icon_trimmed.is_empty() || crate::icons::is_body_image_url(&icon_trimmed) {
        return None;
    }
    let mut cycle = db
        .get_icon_cycle(clean_id)
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            crate::db::AppIconCycle::new(clean_id, &detail.core.owner, &detail.core.repo)
        });
    let sanitized_res = icon_resolution.cloned().map(|mut r| {
        if r.extra_l4_url
            .as_deref()
            .is_some_and(crate::icons::is_body_image_url)
        {
            r.extra_l4_url = None;
        }
        r
    });
    let fallback_level = crate::icons::level_for_detail_icon(&icon_trimmed);
    let retain_pin = crate::icons::apply_detail_icon_resolution(
        &mut cycle,
        &icon_trimmed,
        sanitized_res.as_ref(),
        fallback_level,
        state.catalog().is_cataloged(clean_id),
        now,
    );
    Some((cycle, retain_pin))
}

#[derive(Debug)]
struct DetailIconCacheProbe {
    url: String,
    filename: String,
}

fn adopt_detail_icon_probe(
    cycle: &mut crate::db::AppIconCycle,
    probe: Option<&DetailIconCacheProbe>,
) {
    if let Some(probe) = probe.filter(|probe| {
        cycle.selected_url.trim() == probe.url && cycle.cache_file.trim().is_empty()
    }) {
        cycle.cache_file.clone_from(&probe.filename);
    }
}

async fn probe_detail_icon_cycle(
    state: &dyn CatalogHost,
    clean_id: &str,
    detail: &AppDetail,
    icon_resolution: Option<&crate::icons::DetailIconResolution>,
    now: i64,
) -> Option<DetailIconCacheProbe> {
    let (cycle, _) = {
        let db = state.db().ok()?;
        stage_detail_icon_cycle(state, &db, clean_id, detail, icon_resolution, now)?
    };
    let url = cycle.selected_url.trim().to_owned();
    if url.is_empty() || !cycle.cache_file.trim().is_empty() {
        return None;
    }
    let icons_dir = state.icons_dir();
    tokio::task::spawn_blocking(move || {
        let (_, filename) = crate::icons::find_cached_icon_by_url(&icons_dir, &url)?;
        Some(DetailIconCacheProbe { url, filename })
    })
    .await
    .ok()
    .flatten()
}

const CATALOG_CHANGED: &str = "收录清单已更改，请重新打开应用详情";

fn check_catalog_generation(
    state: &dyn CatalogHost,
    version: CatalogVersion,
) -> Result<(), String> {
    if state.catalog().projection_version() != version {
        return Err(CATALOG_CHANGED.into());
    }
    Ok(())
}

fn write_if_current<T>(
    state: &dyn CatalogHost,
    db: &crate::db::Database,
    version: CatalogVersion,
    apply: impl FnOnce() -> crate::AppResult<T>,
) -> Result<T, String> {
    check_catalog_generation(state, version)?;
    let result = db
        .with_immediate_app_transaction(|| {
            if db.catalog_projection_revision()? != version.revision {
                return Ok(None);
            }
            apply().map(Some)
        })
        .map_err(|e| e.to_string())?;
    match result {
        Some(value) => Ok(value),
        None => {
            let _ = state.catalog().sync_from_db(db);
            Err(CATALOG_CHANGED.into())
        }
    }
}

const NO_RELEASE: &str = "暂无可用发布版本";
const RELEASE_SUPERSEDED: &str = "发布已变更，无法使用旧安装包，请重新检查更新";
const RELEASE_CACHE_MOVED: &str = "发布缓存已并发更新，请刷新应用详情";

#[derive(PartialEq, Eq)]
struct ReleaseCacheSnapshot {
    raw_validator: Option<String>,
    raw_payload: Option<String>,
    projected_validator: Option<String>,
    checksum_host: Option<String>,
    // Compare actual persisted release facts as well, not their cache age.
    release_row: Option<(String, Vec<crate::models::ReleaseAsset>)>,
}
impl ReleaseCacheSnapshot {
    fn new(
        etags: &crate::github::detail_fetch::DetailEtagPrefetch,
        row: Option<&AppDetail>,
    ) -> Self {
        Self {
            raw_validator: etags.release_etag.clone(),
            raw_payload: etags.release_payload.clone(),
            projected_validator: etags.projected_release_etag.clone(),
            checksum_host: etags.projected_checksum_host.clone(),
            release_row: row.map(|a| (a.core.latest_version.clone(), a.releases.clone())),
        }
    }
}
struct ReleaseCacheWatch {
    revalidating: bool,
    evidence: Option<ReleaseEvidence>,
    owner: String,
    repo: String,
    local_release: Option<crate::db::local_releases::LocalReleaseSnapshot>,
    initial: ReleaseCacheSnapshot,
}
struct GithubPersist<'a> {
    now: i64,
    version: CatalogVersion,
    watch: Option<&'a ReleaseCacheWatch>,
    clear_validators: bool,
    confirmed: Option<ReleaseEvidence>,
    icon_cache_probe: Option<DetailIconCacheProbe>,
    auth: &'a RequestCredential,
}
enum PersistGithub {
    Superseded,
    Stored,
    Stale,
    CatalogChanged,
    ReleaseChanged(Option<Box<AppDetail>>),
}

/// 与程序开始请求时读取的原始发行和完整 SHA 投影比较，整束 CAS。
/// Late 304 and 200 cannot overwrite a winner; no SQLite write lock spans HTTP.
fn persist_github_detail(
    state: &dyn CatalogHost,
    clean_id: &str,
    detail: &mut AppDetail,
    icon_resolution: Option<&crate::icons::DetailIconResolution>,
    etag_writes: &[EtagWrite],
    context: GithubPersist<'_>,
) -> Result<(bool, u128), String> {
    let GithubPersist {
        now,
        version,
        watch,
        clear_validators,
        mut confirmed,
        icon_cache_probe,
        auth,
    } = context;
    let start_db = std::time::Instant::now();
    let db = state.db()?;
    auth.check(state, &db)?;
    check_catalog_generation(state, version)?;
    state.catalog().stamp_detail(detail);
    if !detail.releases.is_empty() && detail.core.platforms.is_empty() {
        let size_gate =
            crate::release_assets::size_gate_for_app(clean_id, detail.core.forge.as_deref());
        detail.core.platforms =
            crate::release_assets::platforms_from_assets_with_gate(&detail.releases, size_gate);
    }
    let mut staged_cycle = None;
    let outcome = db
        .in_write_scope(|| {
            if db.catalog_projection_revision()? != version.revision {
                return Ok(PersistGithub::CatalogChanged);
            }
            if let Some(watch) = watch {
                let latest = db.release_evidence(clean_id)?;
                if latest != watch.evidence
                    && latest.as_ref().is_some_and(|row| {
                        !row.matches_detail(detail)
                            || confirmed
                                .as_ref()
                                .is_none_or(|incoming| row.conflicts(incoming))
                    })
                {
                    detail.is_stale = Some(true);
                    return Ok(if watch.revalidating {
                        PersistGithub::Superseded
                    } else {
                        PersistGithub::Stale
                    });
                }
                // 同一发布的统计更新不阻塞新详情。
                let snapshot = db.local_release_snapshot(clean_id)?;
                if let Some(latest) = snapshot.filter(|s| Some(s) != watch.local_release.as_ref()) {
                    detail.core.stars = latest.stars;
                    detail.core.forks = latest.forks;
                }
                let current = prefetch_detail_etags(
                    &db,
                    &detail.core.owner,
                    &detail.core.repo,
                    &watch.owner,
                    &watch.repo,
                )?;
                let persisted = db.get_app_detail(clean_id, None)?;
                if ReleaseCacheSnapshot::new(&current, persisted.as_ref()) != watch.initial {
                    let winner = persisted
                        .filter(|a| !is_cached_detail_behind_local_truth(state, &db, clean_id, a));
                    return Ok(PersistGithub::ReleaseChanged(winner.map(Box::new)));
                }
                if clear_validators {
                    let raw =
                        crate::github::github_latest_release_endpoint(&watch.owner, &watch.repo);
                    db.delete_etag(&raw)?;
                    db.delete_etag(&crate::github::detail_fetch::projection_etag_key(&raw))?;
                }
            }
            if should_skip_persist(detail.is_stale) {
                if detail
                    .release
                    .as_ref()
                    .is_some_and(|r| r.status == crate::models::ReleaseStatus::Unavailable)
                {
                    db.touch_app_detail(clean_id, 0)?;
                }
                for w in etag_writes {
                    db.save_etag(&w.url, &w.etag, &w.payload, w.timestamp)?;
                }
                return Ok(PersistGithub::Stale);
            }
            if let Some(is_priv) =
                crate::repositories::detail_repo::repo_private_flag(&db, &detail.core, etag_writes)
            {
                detail.is_private |= is_priv;
            }
            // 源码仓公开不能证明登录态下读取的独立发布仓也公开。
            if auth.token().is_some()
                && detail
                    .release
                    .as_ref()
                    .is_some_and(|r| !r.repo.eq_ignore_ascii_case(clean_id))
            {
                detail.is_private = true;
            }
            if state.catalog().get_catalog_item(clean_id).is_none() {
                heal_placeholder_descriptions(&db, detail);
            }
            if let Some((mut cycle, retain_pin)) =
                stage_detail_icon_cycle(state, &db, clean_id, detail, icon_resolution, now)
            {
                if retain_pin {
                    detail.core.icon.clone_from(&cycle.selected_url);
                }
                adopt_detail_icon_probe(&mut cycle, icon_cache_probe.as_ref());
                staged_cycle = Some(cycle);
            } else {
                restore_existing_cycle_icon(&db, clean_id, detail);
            }
            if let Some(row) = confirmed.as_mut() {
                db.retain_tracked_assets(clean_id, row)?;
                if !stage_release_evidence(state, &db, clean_id, row, now)? {
                    return Err(rusqlite::Error::InvalidQuery);
                }
                if detail.is_private {
                    db.mark_release_private(clean_id)?;
                }
            }
            let persisted = DetailRepository::persist_detail_bundle_at_revision(
                &db,
                clean_id,
                detail,
                staged_cycle.as_ref(),
                etag_writes,
                Some(version.revision),
            )?;
            Ok(if persisted {
                PersistGithub::Stored
            } else {
                PersistGithub::CatalogChanged
            })
        })
        .map_err(|e| e.to_string())?;
    let persisted = match outcome {
        PersistGithub::Stored => {
            if let Some(row) = confirmed.filter(|_| state.catalog().is_local_only(clean_id)) {
                detail.core.released_at = row.date();
                if publish_local_release(state, &db, clean_id, &row) {
                    state.signals().notify_catalog_synced();
                }
            }
            state.catalog().update_catalog_item_from_detail(detail);
            true
        }
        PersistGithub::Superseded => return Err(RELEASE_SUPERSEDED.into()),
        PersistGithub::Stale => false,
        PersistGithub::CatalogChanged => {
            let _ = state.catalog().sync_from_db(&db);
            return Err(CATALOG_CHANGED.into());
        }
        PersistGithub::ReleaseChanged(Some(winner)) => {
            *detail = *winner;
            crate::github::detail_assets::heal_cached_detail(
                detail,
                state.catalog().get_catalog_item(clean_id).as_ref(),
            );
            state.catalog().stamp_detail(detail);
            false
        }
        PersistGithub::ReleaseChanged(None) => return Err(RELEASE_CACHE_MOVED.into()),
    };
    if persisted {
        if let Some(ref c) = staged_cycle {
            let sel = c.selected_url.trim().to_string();
            if c.cache_file.trim().is_empty()
                && (sel.starts_with("http://") || sel.starts_with("https://"))
            {
                crate::icons::spawn_cache_selected_icon(
                    state,
                    clean_id.to_string(),
                    c.level,
                    sel,
                    c.is_cataloged,
                );
            }
        }
    }
    Ok((persisted, start_db.elapsed().as_millis()))
}

/// 在同一写事务内更新仓库证据和本地库投影。同步日与统计仅由每日同步推进。
fn stage_release_evidence(
    state: &dyn CatalogHost,
    db: &crate::db::Database,
    id: &str,
    row: &ReleaseEvidence,
    checked: i64,
) -> rusqlite::Result<bool> {
    if state.catalog().is_local_only(id) {
        let Some(item) = state.catalog().get_catalog_item(id) else {
            return Ok(false);
        };
        if !db.patch_local_release_version(
            id,
            row.tag.as_deref(),
            row.date().as_deref(),
            checked,
            (item.stars, item.forks),
        )? {
            return Ok(false);
        }
    }
    db.confirm_release(id, row, checked)
}

fn publish_local_release(
    state: &dyn CatalogHost,
    db: &crate::db::Database,
    id: &str,
    row: &ReleaseEvidence,
) -> bool {
    if !state.catalog().is_local_only(id) {
        return false;
    }
    let tag = row.tag.clone().or_else(|| {
        db.get_custom_app(id)
            .ok()
            .flatten()
            .map(|e| e.item.default_version)
    });
    tag.is_some_and(|tag| state.catalog().apply_local_release(id, tag, row.date()))
}

/// 一次 `releases/latest` ETag 条件请求的完整上下文。
struct GithubReleaseProbe {
    evidence: Option<ReleaseEvidence>,
    platform_before: Option<crate::db::RepoCardPlatformState>,
    cached_etag: Option<String>,
    auth: RequestCredential,
    endpoint: String,
    owner: String,
    repo: String,
    cached_payload: Option<String>,
    outcome: EtagGetOutcome,
    diag: HttpDiag,
    /// 非 `Fresh` 时读取的旧详情行（离线/304 兜底源）。
    stale_row: Option<AppDetail>,
}

impl GithubReleaseProbe {
    async fn confirms_withdrawal(
        &self,
        state: &dyn CatalogHost,
        sources: DetailSources<'_>,
        id: &str,
        version: CatalogVersion,
        stop: Option<&BatchStop>,
    ) -> Result<bool, String> {
        if self.diag.status != Some(404)
            || format!("{}/{}", self.owner, self.repo).eq_ignore_ascii_case(id)
            || stop.is_some_and(BatchStop::stopped)
        {
            return Ok(false);
        }
        self.auth.check_current(state)?;
        let headers = crate::github::http::token_headers(self.auth.token());
        if self
            .auth
            .scope(
                state.signals(),
                crate::github::release_fetch::confirmed_empty(
                    &crate::shared_http_client(),
                    &self.endpoint,
                    sources.github_api_base,
                    &headers,
                    stop,
                ),
            )
            .await
            != Ok(true)
        {
            return Ok(false);
        }
        let db = state.db()?;
        self.auth.check(state, &db)?;
        write_if_current(state, &db, version, || {
            let absent = ReleaseEvidence::default();
            if db.release_changed_since(id, self.evidence.as_ref(), &absent)?
                || !stage_release_evidence(state, &db, id, &absent, crate::now_secs())?
            {
                return Err(RELEASE_CACHE_MOVED.into());
            }
            db.delete_etag(&self.endpoint)?;
            db.delete_etag(&crate::github::detail_fetch::projection_etag_key(
                &self.endpoint,
            ))?;
            Ok(true)
        })?;
        if publish_local_release(state, &db, id, &ReleaseEvidence::default()) {
            state.signals().notify_catalog_synced();
        }
        Ok(true)
    }

    fn stage_release(
        &self,
        state: &dyn CatalogHost,
        db: &crate::db::Database,
        id: &str,
        rel: &mut ShallowRelease,
    ) -> crate::AppResult<Option<ReleaseEvidence>> {
        if !rel.remote_confirmed() {
            return Ok(None);
        }
        let now = crate::now_secs();
        let mut confirmed = db
            .rest_release(id, self.release_text().ok_or(RELEASE_CACHE_MOVED)?)?
            .ok_or(RELEASE_CACHE_MOVED)?;
        let current = db.release_evidence(id)?;
        if current != self.evidence && current.is_some_and(|known| !known.accepts(&confirmed)) {
            return Err(RELEASE_CACHE_MOVED.into());
        }
        db.retain_tracked_assets(id, &mut confirmed)?;
        let mut write = rel.cache_to_save.take();
        let local = state.catalog().is_local_only(id);
        if rel.touch {
            let Some((etag, payload)) = self
                .cached_etag
                .as_deref()
                .zip(self.cached_payload.as_deref())
            else {
                return Err(RELEASE_CACHE_MOVED.into());
            };
            if !db.touch_etag_if_matches(&self.endpoint, etag, payload, now)? {
                return Err(RELEASE_CACHE_MOVED.into());
            }
        } else if local && write.is_none() {
            write = self
                .release_text()
                .map(|text| (String::new(), text.to_owned()));
        }
        apply_release_cache_effects(
            db,
            &self.endpoint,
            id,
            Some(&rel.tag),
            rel.touch,
            write,
            now,
        )?;
        if !stage_release_evidence(state, db, id, &confirmed, now)? {
            return Err(RELEASE_CACHE_MOVED.into());
        }
        Ok(Some(confirmed))
    }

    /// `200` 取本次载荷、`304` 取缓存载荷。
    fn release_text(&self) -> Option<&str> {
        match &self.outcome {
            EtagGetOutcome::Fresh { text, .. } => Some(text.as_str()),
            EtagGetOutcome::NotModified => self.cached_payload.as_deref(),
            _ => None,
        }
    }
}

/// `releases/latest` 条件 GET：401 统一触发凭据失效通知。
async fn get_release(
    auth: &RequestCredential,
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    endpoint: &str,
    etag: Option<&str>,
    ctx: &str,
    stop: Option<&BatchStop>,
) -> (EtagGetOutcome, HttpDiag) {
    let headers = crate::github::http::token_headers(auth.token());
    let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(Some(state.signals()), &headers);
    let (outcome, diag, partial) = crate::github::http::get_with_etag_diag_inner(
        &crate::shared_http_client(),
        endpoint,
        sources.github_api_base,
        &headers,
        etag,
        stop,
    )
    .await;
    if matches!(outcome, EtagGetOutcome::Unauthorized) {
        auth_attempt.check_401(401, ctx);
    }
    (
        if partial {
            EtagGetOutcome::Failed
        } else {
            outcome
        },
        diag,
    )
}

/// 坐标解析 + 预读 `api_etag_cache` + 条件 GET + 非 `Fresh` 时读旧行；坐标未知返回 `Err`。
async fn probe_github_release(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    ctx: &str,
    batch: Option<&PlatformBatch>,
    session: Option<(&RequestCredential, &BatchStop)>,
) -> Result<GithubReleaseProbe, String> {
    let coords = state.catalog().get_release_coordinates(clean_id)?;
    let endpoint = crate::github::github_latest_release_endpoint(&coords.owner, &coords.repo);
    let (cached_etag, cached_payload, platform_before, evidence) = {
        let db = state.db()?;
        let evidence = db.release_evidence(clean_id).map_err(|e| e.to_string())?;
        let (etag, payload) = db
            .get_etag_and_payload(&endpoint)
            .ok()
            .flatten()
            .filter(|(_, raw)| {
                evidence
                    .as_ref()
                    .is_none_or(|known| known.accepts_payload(raw))
            })
            .map_or((None, None), |(etag, payload)| {
                // 只有可还原发布的实体才能接受 304，否则本次直接取完整响应。
                (extract_release_tag(&payload).map(|_| etag), Some(payload))
            });
        // 仅无可用发布正文的普通平台探测能用 404 确认撤版。
        let platform = if batch.is_some_and(|b| !b.probes.contains_key(clean_id)) && etag.is_none()
        {
            db.get_repo_card_platform_state(clean_id)
                .map_err(|e| e.to_string())?
        } else {
            None
        };
        (etag, payload, platform, evidence)
    };
    let session = session.or_else(|| batch.map(|b| (&b.auth, &b.stop)));
    let auth = match session {
        Some((auth, stop)) => {
            auth.check_current(state)?;
            if stop.stopped() {
                return Err("停止后续 GitHub 请求".into());
            }
            auth.clone()
        }
        None => RequestCredential::github(state).map_err(|e| e.to_string())?,
    };
    let (outcome, diag) = auth
        .scope(
            state.signals(),
            get_release(
                &auth,
                state,
                sources,
                &endpoint,
                cached_etag.as_deref(),
                ctx,
                session.map(|(_, stop)| stop),
            ),
        )
        .await;
    let stale_row = match &outcome {
        EtagGetOutcome::Fresh { .. } => None,
        _ if batch.is_some() => state.db().ok().and_then(|db| {
            DetailRepository::project_detail(&db, state.catalog(), clean_id, None, true)
        }),
        _ => state
            .db()
            .ok()
            .and_then(|db| db.get_app_detail(clean_id, None).ok().flatten()),
    };
    Ok(GithubReleaseProbe {
        evidence,
        platform_before,
        auth,
        cached_etag,
        endpoint,
        owner: coords.owner,
        repo: coords.repo,
        cached_payload,
        outcome,
        diag,
        stale_row,
    })
}

/// 平台轻量回填：收录库非空平台为真值（强制刷新也不绕过）；非强制时命中 TTL 内详情或
/// `repo_card_cache` 12h 三态快径；否则仅探查 latest release 推导平台（不写 `app_details`）。
pub async fn resolve_platforms_lite(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    force_refresh: bool,
) -> crate::AppResult<PlatformsLiteResult> {
    let batch = PlatformBatch::new(state, RequestCredential::github(state)?);
    batch
        .auth
        .scope(
            state.signals(),
            Box::pin(batch.resolve(state, sources, clean_id, force_refresh)),
        )
        .await
}

/// 仅合并同一来源、会话、目录版本和读取策略下的 GitHub 批次。
/// 输入顺序决定失败时的补查预算，因此保留归一化后首次出现的顺序。
pub fn platform_batch_key(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    ids: &[String],
    force_refresh: bool,
    auth: &RequestCredential,
) -> Option<impl Eq + std::hash::Hash + Clone + Send + Sync + 'static> {
    if ids.is_empty() || ids.iter().any(|id| non_github_coord(id).is_some()) {
        return None;
    }
    Some((
        ids.to_vec(),
        auth.key(),
        state.catalog().projection_version(),
        sources.github_api_base.map(str::to_owned),
        Resource::Platforms.mode(force_refresh),
    ))
}

pub struct PlatformBatch {
    version: CatalogVersion,
    auth: RequestCredential,
    stop: BatchStop,
    settled: HashMap<String, crate::AppResult<PlatformsLiteResult>>,
    probes: HashMap<String, crate::github::repo_batch::ProbeVisibility>,
}

impl PlatformBatch {
    fn new(state: &dyn CatalogHost, auth: RequestCredential) -> Self {
        Self {
            version: state.catalog().projection_version(),
            stop: BatchStop::new(state.catalog_ctx(), auth.key()),
            auth,
            settled: HashMap::new(),
            probes: HashMap::new(),
        }
    }

    pub async fn resolve(
        &self,
        state: &dyn CatalogHost,
        sources: DetailSources<'_>,
        id: &str,
        force: bool,
    ) -> crate::AppResult<PlatformsLiteResult> {
        let failures = &state.catalog_ctx().platform_failures;
        let key = self.auth.key();
        let result = if let Some(result) = self.settled.get(id) {
            check_catalog_generation(state, self.version)?;
            result.clone()
        } else if let Some(local) = local_platforms(state, id, force) {
            Ok(local)
        } else if !failures.allows(&key, id, force) {
            return Err("平台查询失败，请手动刷新".into());
        } else {
            remote_platforms(state, sources, id, self).await
        };
        failures.record(key, id, PlatformOutcome::classify(result.as_ref().ok()));
        result
    }
}

fn local_platforms(
    state: &dyn CatalogHost,
    clean_id: &str,
    force_refresh: bool,
) -> Option<PlatformsLiteResult> {
    if let Some(clean_plats) = state
        .catalog()
        .get_catalog_item(clean_id)
        .and_then(|i| crate::github::detail_assets::clean_catalog_platforms(&i.platforms))
    {
        Scene::Platforms.record(Sample::Local);
        return Some(lite_result(clean_id, clean_plats, true, None, false));
    }
    if Resource::Platforms.mode(force_refresh).use_local() {
        if let Some(lite) = platforms_lite_from_cache(state, clean_id) {
            Scene::Platforms.record(if lite.is_stale == Some(true) {
                Sample::Stale
            } else {
                Sample::Local
            });
            return Some(lite);
        }
    }
    None
}

async fn remote_platforms(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    batch: &PlatformBatch,
) -> crate::AppResult<PlatformsLiteResult> {
    let start = std::time::Instant::now();
    if let Some(coord) = non_github_coord(clean_id) {
        return platforms_lite_from_forge(state, sources, clean_id, coord, start).await;
    }
    if batch.stop.stopped() {
        return Err("GitHub 授权失效或请求已限流，暂停本批平台补查".into());
    }
    let result = Scene::Platforms
        .track(Box::pin(platforms_lite_from_github(
            state, sources, clean_id, start, batch,
        )))
        .await?;
    if result.is_stale == Some(true) {
        Scene::Platforms.record(Sample::Stale);
    }
    Ok(result)
}

/// 合并查询未收录 GitHub 仓库。明确失败的行保留错误，避免在逐仓阶段重新发请求。
pub async fn resolve_platforms_lite_batch(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_ids: &[String],
    force_refresh: bool,
    auth: RequestCredential,
) -> crate::AppResult<PlatformBatch> {
    auth.check_current(state)?;
    let mut settled = PlatformBatch::new(state, auth);
    let auth = &settled.auth;
    let Some(token) = auth.token() else {
        return Ok(settled);
    };
    let key = auth.key();
    let targets: Vec<_> = clean_ids
        .iter()
        .filter(|id| {
            state
                .catalog_ctx()
                .platform_failures
                .allows(&key, id, force_refresh)
        })
        .filter(|id| non_github_coord(id).is_none() && !state.catalog().is_cataloged(id))
        .filter(|id| {
            !Resource::Platforms.mode(force_refresh).use_local()
                || platforms_lite_from_cache(state, id).is_none()
        })
        .filter_map(|id| Some((id, state.catalog().get_repo_coordinates(id).ok()?)))
        .collect();
    if targets.is_empty() {
        return Ok(settled);
    }
    let repos: Vec<_> = targets
        .iter()
        .map(|(_, coords)| (coords.owner.as_str(), coords.repo.as_str()))
        .collect();
    let before = {
        let db = state.db()?;
        targets
            .iter()
            .map(|(id, _)| db.release_evidence(id))
            .collect::<Result<Vec<_>, _>>()?
    };
    let query = crate::github::repo_batch::fetch_latest_platforms(
        state.catalog(),
        token,
        sources.github_api_base,
        &repos,
        &settled.stop,
    );
    let replies = auth
        .scope(state.signals(), Scene::Platforms.track(query))
        .await;

    let db = state.db()?;
    auth.check(state, &db)?;
    write_if_current(state, &db, settled.version, || {
        use crate::github::repo_batch::PlatformReply;
        for (((id, coords), reply), prior) in targets.iter().zip(replies).zip(before) {
            let (latest, public) = match reply {
                PlatformReply::Complete { latest, public } => (latest, public),
                PlatformReply::Probe(visibility) => {
                    settled.probes.insert(id.to_string(), visibility);
                    continue;
                }
                PlatformReply::Failed(message) => {
                    settled.settled.insert(id.to_string(), Err(message.into()));
                    continue;
                }
            };
            let (platforms, tag) = (latest.platforms, latest.tag.as_deref());
            let missing_asset = if tag.is_some() {
                db.tracked_asset(id)?
                    .filter(|name| !latest.asset_names.contains(name))
            } else {
                None
            };
            let incoming = ReleaseEvidence {
                tag: latest.tag.clone(),
                missing_asset,
                ..Default::default()
            };
            if db.release_changed_since(id, prior.as_ref(), &incoming)?
                || !db.confirm_release(id, &incoming, crate::now_secs())?
            {
                settled
                    .settled
                    .insert(id.to_string(), Err(RELEASE_CACHE_MOVED.into()));
                continue;
            }
            if tag.is_some() {
                db.reconcile_repo_release_in_tx(id, tag, &platforms, platforms.is_empty())?;
            }
            db.patch_repo_card_platforms(
                id,
                &coords.owner,
                &coords.repo,
                &platforms,
                tag,
                platforms.is_empty(),
            )?;
            if !public {
                db.mark_repo_card_private(id)?;
                db.mark_release_private(id)?;
            }
            settled.settled.insert(
                id.to_string(),
                Ok(lite_result(id, platforms, false, None, !public)),
            );
        }
        Ok(())
    })?;
    Ok(settled)
}

fn lite_result(
    clean_id: &str,
    platforms: Vec<String>,
    from_cache: bool,
    is_stale: Option<bool>,
    is_private: bool,
) -> PlatformsLiteResult {
    PlatformsLiteResult {
        id: clean_id.to_string(),
        is_private,
        platforms,
        from_cache,
        is_stale,
    }
}

/// 从 TTL 内详情缓存或新鲜的 `repo_card_cache`（已定平台或确认 Other）读取平台列表。
fn platforms_lite_from_cache(
    state: &dyn CatalogHost,
    clean_id: &str,
) -> Option<PlatformsLiteResult> {
    let db = state.db().ok()?;
    let ttl_seconds = detail_ttl_secs(&db);
    if let Some(cached) =
        DetailRepository::project_detail(&db, state.catalog(), clean_id, Some(ttl_seconds), false)
    {
        return Some(lite_result(
            clean_id,
            cached.core.platforms,
            true,
            cached.is_stale,
            cached.is_private,
        ));
    }
    let card = db.get_repo_card_platform_state(clean_id).ok().flatten()?;
    let age = crate::now_secs().saturating_sub(card.fresh_at);
    let settled = !card.platforms.is_empty() || card.confirmed_other;
    if !settled || !(0..crate::db::REPO_CARD_FRESH_TTL_SECS).contains(&age) {
        return None;
    }
    Some(lite_result(
        clean_id,
        card.platforms,
        true,
        None,
        card.is_private,
    ))
}

/// 非 stale 平台决议写回：目录库补平台（非空时）+ 未收录应用单仓富卡（平台为空即确认 Other）。
fn write_back_lite_platforms(
    state: &dyn CatalogHost,
    db: &crate::db::Database,
    clean_id: &str,
    owner: &str,
    repo: &str,
    platforms: &[String],
    tag: Option<&str>,
) -> rusqlite::Result<Option<CatalogProjection>> {
    let projection = CatalogService::stage_platform_backfill_in_tx(db, clean_id, platforms)?;
    if !state.catalog().is_cataloged(clean_id) {
        db.patch_repo_card_platforms(clean_id, owner, repo, platforms, tag, platforms.is_empty())?;
    }
    Ok(projection)
}

/// `platforms-lite failed` 公共告警发射器。
fn warn_platforms_lite_failed(reason: &str, status: Option<u16>, start: std::time::Instant) {
    let mut ev =
        crate::z_log::WideEvent::new("detail", "platforms-lite failed").with_started(start);
    ev.field("reason", reason).dev_opt("status", status);
    ev.warn();
}

fn warn_platforms_lite_stale(
    reason: &str,
    from: &str,
    probe: Option<&GithubReleaseProbe>,
    start: std::time::Instant,
) {
    let mut ev = crate::z_log::WideEvent::new("detail", "platforms-lite stale").with_started(start);
    ev.field("reason", reason).dev("from", from);
    if let Some(p) = probe {
        ev.dev_opt("status", p.diag.status);
    }
    ev.warn();
}

/// 多源 forge 段：仅拉 latest release 推导平台并写回目录与单仓富卡。
async fn platforms_lite_from_forge(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    coord: UniversalRepoCoord,
    start: std::time::Instant,
) -> crate::AppResult<PlatformsLiteResult> {
    let token = host_token(state, &coord);
    let release_info = match sources
        .provider(coord.forge)
        .fetch_latest_release(&coord.host, &coord.owner, &coord.repo, token.as_deref())
        .await
    {
        Ok(r) => r,
        Err(e) => {
            let mut ev =
                crate::z_log::WideEvent::new("detail", "platforms-lite failed").with_started(start);
            ev.field("reason", "forge_error")
                .dev("forge", coord.forge.as_str());
            ev.warn();
            return Err(e.into());
        }
    };
    let size_gate = crate::release_assets::size_gate_for_forge(coord.forge);
    let platforms =
        crate::release_assets::platforms_from_assets_with_gate(&release_info.assets, size_gate);
    if let Ok(db) = state.db() {
        let result = db.with_immediate_transaction(|| {
            db.expire_app_detail_if_version_differs(clean_id, &release_info.tag_name)?;
            write_back_lite_platforms(
                state,
                &db,
                clean_id,
                &coord.owner,
                &coord.repo,
                &platforms,
                Some(&release_info.tag_name),
            )
        });
        match result {
            Ok(Some(projection)) => state.catalog().publish_projection(projection),
            Ok(None) => {}
            Err(err) => log::warn!(target: "detail", "platform cache backfill failed: {err}"),
        }
    }
    Ok(lite_result(clean_id, platforms, false, None, false))
}

/// 从浅层发布结果解析平台列表；`StaleRow` 兜底先重分类资产并保持收录库优先。
fn resolve_lite_platforms_from_shallow(
    catalog: &crate::github::CatalogService,
    clean_id: &str,
    rel: &ShallowRelease,
    stale_row: Option<&AppDetail>,
) -> Vec<String> {
    if rel.source == ShallowSource::StaleRow {
        if let Some(row) = stale_row {
            let mut healed = row.clone();
            let catalog_item = catalog.get_catalog_item(clean_id);
            crate::github::detail_assets::heal_cached_detail(&mut healed, catalog_item.as_ref());
            return healed.core.platforms;
        }
    }
    match rel.row_platforms {
        Some(ref p) => p.clone(),
        None => catalog.deduce_lite_platforms(clean_id, &rel.assets),
    }
}

/// 仓库存在性的本地证据：未收录且 `repo_card_cache` 有完整卡片或 `app_details` 有行。
fn repo_known_to_exist(state: &dyn CatalogHost, db: &crate::db::Database, clean_id: &str) -> bool {
    !state.catalog().is_cataloged(clean_id)
        && (db.get_repo_card(clean_id).ok().flatten().is_some()
            || db.get_app_detail(clean_id, None).ok().flatten().is_some())
}

/// GitHub 段：`releases/latest` 单次 ETag 条件请求推导平台。
async fn platforms_lite_from_github(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    start: std::time::Instant,
    batch: &PlatformBatch,
) -> crate::AppResult<PlatformsLiteResult> {
    let version = state.catalog().projection_version();
    let visibility = batch.probes.get(clean_id);
    if visibility.is_some() {
        Scene::Platforms.record(Sample::Probe);
    }
    let private_probe = matches!(
        visibility,
        Some(crate::github::repo_batch::ProbeVisibility::PrivateOrUnknown)
    );
    let ctx = "op=platforms-lite";
    let probe = match probe_github_release(state, sources, clean_id, ctx, Some(batch), None).await {
        Ok(p) => p,
        Err(e) => {
            if let Ok(db) = state.db() {
                if let Some(fallback) =
                    DetailRepository::project_detail(&db, state.catalog(), clean_id, None, true)
                {
                    warn_platforms_lite_stale("unknown_coords", "cache:stale", None, start);
                    return Ok(lite_result(
                        clean_id,
                        fallback.core.platforms,
                        true,
                        Some(true),
                        private_probe || fallback.is_private,
                    ));
                }
            }
            warn_platforms_lite_failed("unknown_coords", None, start);
            return Err(e.into());
        }
    };
    if probe
        .confirms_withdrawal(state, sources, clean_id, version, Some(&batch.stop))
        .await?
    {
        return Ok(lite_result(
            clean_id,
            Vec::new(),
            false,
            None,
            private_probe,
        ));
    }
    let private = private_probe
        || (probe.auth.token().is_some()
            && !format!("{}/{}", probe.owner, probe.repo).eq_ignore_ascii_case(clean_id))
        || probe.platform_before.as_ref().is_some_and(|p| p.is_private)
        || probe
            .stale_row
            .as_ref()
            .is_some_and(|detail| detail.is_private);
    let fail = |reason: &str| warn_platforms_lite_failed(reason, probe.diag.status, start);
    match decide_shallow_release(
        &probe.outcome,
        probe.cached_payload.as_deref(),
        probe.stale_row.as_ref(),
        None,
    ) {
        Ok(mut rel) => {
            let platforms = resolve_lite_platforms_from_shallow(
                state.catalog(),
                clean_id,
                &rel,
                probe.stale_row.as_ref(),
            );
            // 旧正文与详情仅供展示，不能确认平台或清除本次会话的失败记录。
            if !rel.remote_confirmed() {
                probe.auth.check_current(state)?;
                warn_platforms_lite_stale("stale", "cache:stale", Some(&probe), start);
                return Ok(lite_result(clean_id, platforms, true, Some(true), private));
            }
            let from_cache = rel.source != ShallowSource::Fresh;
            if let Ok(db) = state.db() {
                probe.auth.check(state, &db)?;
                let mut release = None;
                let projection = write_if_current(state, &db, version, || {
                    release = probe.stage_release(state, &db, clean_id, &mut rel)?;
                    let tag = release.as_ref().and_then(|row| row.tag.as_deref());
                    if !state.catalog().is_cataloged(clean_id) {
                        db.reconcile_repo_release_in_tx(
                            clean_id,
                            tag,
                            &platforms,
                            platforms.is_empty(),
                        )?;
                    }
                    let projection = write_back_lite_platforms(
                        state,
                        &db,
                        clean_id,
                        &probe.owner,
                        &probe.repo,
                        &platforms,
                        tag,
                    )?;
                    if private {
                        db.mark_repo_card_private(clean_id)?;
                        db.mark_release_private(clean_id)?;
                    }
                    Ok(projection)
                })?;
                let changed =
                    release.is_some_and(|row| publish_local_release(state, &db, clean_id, &row));
                if let Some(projection) = projection {
                    state.catalog().publish_projection(projection);
                }
                if changed {
                    state.signals().notify_catalog_synced();
                }
            }
            Ok(lite_result(
                clean_id, platforms, from_cache, rel.stale, private,
            ))
        }
        Err(ShallowError::Parse(e)) => {
            fail("parse_error");
            Err(e.into())
        }
        Err(ShallowError::PayloadCorrupt(e)) => {
            fail("invalid_payload");
            Err(e.into())
        }
        Err(ShallowError::Miss(ShallowMiss::NotModifiedWithoutCache)) => {
            fail("304_no_cache");
            Err("304 响应但本地未找到缓存数据".into())
        }
        Err(ShallowError::Miss(ShallowMiss::OfflineWithoutCache)) => {
            // GraphQL 补查可能源于无权访问或已存在但资产不全的发布，404 无法确认撤版。
            if probe.diag.status == Some(404)
                && visibility.is_none()
                && format!("{}/{}", probe.owner, probe.repo).eq_ignore_ascii_case(clean_id)
            {
                if let Ok(db) = state.db() {
                    probe.auth.check(state, &db)?;
                    let exists = write_if_current(state, &db, version, || {
                        // 未收录仓库的并发刷新不会改变目录版本，清空前还要核对该仓库的发布。
                        if db.get_cached_payload(&probe.endpoint)? != probe.cached_payload
                            || db.get_repo_card_platform_state(clean_id)? != probe.platform_before
                        {
                            return Err(RELEASE_CACHE_MOVED.into());
                        }
                        let exists = repo_known_to_exist(state, &db, clean_id);
                        if exists {
                            let absent = ReleaseEvidence::default();
                            if db.release_changed_since(
                                clean_id,
                                probe.evidence.as_ref(),
                                &absent,
                            )? || !db.confirm_release(clean_id, &absent, crate::now_secs())?
                            {
                                return Err(RELEASE_CACHE_MOVED.into());
                            }
                            let _ = write_back_lite_platforms(
                                state,
                                &db,
                                clean_id,
                                &probe.owner,
                                &probe.repo,
                                &[],
                                None,
                            )?;
                        }
                        Ok(exists)
                    })?;
                    if exists {
                        return Ok(lite_result(clean_id, Vec::new(), false, None, private));
                    }
                }
            }
            warn_platforms_lite_stale("offline", "empty:stale", Some(&probe), start);
            Ok(lite_result(
                clean_id,
                Vec::new(),
                false,
                Some(true),
                private,
            ))
        }
    }
}

impl LightweightRelease {
    fn evidence(&self) -> ReleaseEvidence {
        ReleaseEvidence {
            release_id: self.release_id.clone(),
            tag: Some(self.tag.clone()),
            published_at: self.published_at,
            digests: self.asset_digests.clone(),
            missing_asset: self.missing_asset.clone(),
        }
    }
}

#[cfg(test)]
async fn resolve_latest_release_lightweight(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    force_refresh: bool,
) -> Result<LightweightRelease, String> {
    resolve_release(
        state,
        sources,
        clean_id,
        force_refresh,
        UpdateKind::Installed,
        None,
    )
    .await
}

async fn resolve_release(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    force_refresh: bool,
    kind: UpdateKind,
    session: Option<(&RequestCredential, &BatchStop)>,
) -> Result<LightweightRelease, String> {
    if Resource::Updates.mode(force_refresh).use_local() {
        let hit = local_latest_release(state, clean_id, kind)
            .ok_or_else(|| "检查更新网络不可达且无本地缓存".to_string())?;
        Scene::Updates.record(Sample::Local);
        return Ok(hit);
    }
    if let Some(coord) = non_github_coord(clean_id) {
        let token = host_token(state, &coord);
        let info = sources
            .provider(coord.forge)
            .fetch_latest_release(&coord.host, &coord.owner, &coord.repo, token.as_deref())
            .await
            .map_err(|failure| failure.message)?;
        if let Ok(db) = state.db() {
            let _ = db.expire_app_detail_if_version_differs(clean_id, &info.tag_name);
        }
        return Ok(LightweightRelease {
            asset_sizes: Default::default(),
            target: None,
            release_id: None,
            tag: info.tag_name,
            body: info.body.unwrap_or_default(),
            published_at: info.published_at.as_deref().and_then(parse_rfc3339_unix),
            remote_confirmed: true,
            asset_digests: Default::default(),
            missing_asset: None,
        });
    }
    let release = Scene::Updates
        .track(github_latest_release_lightweight(
            state, sources, clean_id, kind, session,
        ))
        .await?;
    if !release.remote_confirmed {
        Scene::Updates.record(Sample::Stale);
    }
    Ok(release)
}

fn local_latest_release(
    state: &dyn CatalogHost,
    clean_id: &str,
    kind: UpdateKind,
) -> Option<LightweightRelease> {
    let release = |tag: String, body: String| LightweightRelease {
        asset_sizes: Default::default(),
        target: None,
        release_id: None,
        tag,
        body,
        published_at: None,
        remote_confirmed: false,
        asset_digests: Default::default(),
        missing_asset: None,
    };
    if let Ok(db) = state.db() {
        let evidence = db.release_evidence(clean_id).ok()?;
        if matches!(kind, UpdateKind::Watched) {
            if let Some(known) = evidence {
                return Some(LightweightRelease {
                    published_at: known.published_at,
                    ..release(known.tag?, String::new())
                });
            }
            if let Ok(Some((tag, published_at))) = db.cached_watch_release(clean_id) {
                return Some(LightweightRelease {
                    published_at,
                    ..release(tag, String::new())
                });
            }
        } else if let Ok(Some((latest, changelog))) = db.get_cached_update_version(clean_id) {
            let mut row = release(latest, changelog);
            if let Some(known) = evidence {
                if known.tag.as_deref() == Some(&row.tag) {
                    row.asset_digests = known.digests;
                    row.missing_asset = known.missing_asset;
                    row.published_at = known.published_at;
                }
            }
            return Some(row);
        } else if let Some(known) = evidence {
            let tag = known.tag?;
            let body = db
                .get_app_detail(clean_id, None)
                .ok()
                .flatten()
                .filter(|d| d.cached_at != Some(0) && d.core.latest_version.trim() == tag)
                .map(|d| d.changelog)
                .unwrap_or_default();
            return Some(LightweightRelease {
                published_at: known.published_at,
                asset_digests: known.digests,
                missing_asset: known.missing_asset,
                ..release(tag, body)
            });
        }
        if let Ok(Some(cached)) = db.get_app_detail(clean_id, None) {
            if cached.cached_at != Some(0)
                && yezi_model::catalog_models::CatalogItem::is_concrete_version(
                    &cached.core.latest_version,
                )
            {
                return Some(release(cached.core.latest_version, cached.changelog));
            }
            return None;
        }
    }
    state
        .catalog()
        .get_catalog_item(clean_id)
        .filter(|item| {
            yezi_model::catalog_models::CatalogItem::is_concrete_version(&item.default_version)
        })
        .map(|item| release(item.default_version, String::new()))
}

/// 304 命中优先解析缓存载荷；载荷损坏时退回 `stale_row` / 目录默认版本兜底。
fn resolve_update_shallow_with_fallback(
    outcome: &EtagGetOutcome,
    cached_payload: Option<&str>,
    stale_row: Option<&AppDetail>,
    catalog_default_version: Option<&str>,
) -> Result<ShallowRelease, ShallowError> {
    match decide_shallow_release(outcome, cached_payload, stale_row, catalog_default_version) {
        Err(ShallowError::PayloadCorrupt(_)) => {
            decide_shallow_release(outcome, None, stale_row, catalog_default_version)
        }
        other => other,
    }
}

async fn github_latest_release_lightweight(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    kind: UpdateKind,
    session: Option<(&RequestCredential, &BatchStop)>,
) -> Result<LightweightRelease, String> {
    let version = state.catalog().projection_version();
    let ctx = "op=check_updates";
    let mut probe = match probe_github_release(state, sources, clean_id, ctx, None, session).await {
        Ok(p) => p,
        Err(_) => {
            let row = state
                .db()
                .ok()
                .and_then(|db| db.get_app_detail(clean_id, None).ok().flatten());
            return match row {
                Some(fallback) => Ok(LightweightRelease {
                    asset_sizes: Default::default(),
                    target: None,
                    release_id: None,
                    tag: fallback.core.latest_version,
                    body: fallback.changelog,
                    published_at: None,
                    remote_confirmed: false,
                    asset_digests: Default::default(),
                    missing_asset: None,
                }),
                None => Err(format!("未识别的应用坐标: {}", clean_id)),
            };
        }
    };
    if probe
        .confirms_withdrawal(
            state,
            sources,
            clean_id,
            version,
            session.map(|(_, stop)| stop),
        )
        .await?
    {
        return Err(NO_RELEASE.into());
    }
    let split = !format!("{}/{}", probe.owner, probe.repo).eq_ignore_ascii_case(clean_id);
    if split
        && matches!(
            probe.outcome,
            EtagGetOutcome::Failed | EtagGetOutcome::Unauthorized
        )
    {
        return Err("暂时无法获取发布信息".into());
    }
    let catalog_default = match probe.outcome {
        _ if split => None,
        EtagGetOutcome::Fresh { .. } => None,
        _ => state
            .catalog()
            .get_catalog_item(clean_id)
            .map(|c| c.default_version),
    };
    let mut resolution = resolve_update_shallow_with_fallback(
        &probe.outcome,
        probe.cached_payload.as_deref(),
        probe.stale_row.as_ref(),
        catalog_default.as_deref(),
    );
    // 304 但本地载荷损坏/缺失且无兜底时，剥除坏 ETag 发起一次无条件请求自愈。
    if matches!(
        resolution,
        Err(ShallowError::PayloadCorrupt(_))
            | Err(ShallowError::Miss(ShallowMiss::NotModifiedWithoutCache))
    ) {
        probe.auth.check_current(state)?;
        if session.is_some_and(|(_, stop)| stop.stopped()) {
            return Err("停止后续 GitHub 请求".into());
        }
        (probe.outcome, _) = probe
            .auth
            .scope(
                state.signals(),
                get_release(
                    &probe.auth,
                    state,
                    sources,
                    &probe.endpoint,
                    None,
                    ctx,
                    session.map(|(_, stop)| stop),
                ),
            )
            .await;
        resolution = decide_shallow_release(
            &probe.outcome,
            None,
            probe.stale_row.as_ref(),
            catalog_default.as_deref(),
        );
    }
    match resolution {
        Ok(mut rel) => {
            let db = state.db()?;
            probe.auth.check(state, &db)?;
            let known = write_if_current(state, &db, version, || {
                probe.stage_release(state, &db, clean_id, &mut rel)
            })?;
            let remote_confirmed = known.is_some();
            let row = known.unwrap_or_default();
            if remote_confirmed && publish_local_release(state, &db, clean_id, &row) {
                state.signals().notify_catalog_synced();
            }
            Ok(LightweightRelease {
                target: row.release_id.as_ref().map(|id| {
                    crate::models::ReleaseTarget {
                        app_id: clean_id.to_owned(),
                        repo: format!("{}/{}", probe.owner, probe.repo).to_ascii_lowercase(),
                        id: id.clone(),
                        tag: rel.tag.clone(),
                        assets: None,
                        default_asset: None,
                        candidates: crate::github::update_releases::rest_asset_ids(&rel.assets),
                        digests: rel
                            .assets
                            .iter()
                            .filter_map(|a| {
                                let digest = a.digest.as_deref()?.strip_prefix("sha256:")?;
                                (digest.len() == 64
                                    && digest.bytes().all(|b| b.is_ascii_hexdigit()))
                                .then(|| (a.name.clone(), digest.to_ascii_lowercase()))
                            })
                            .collect(),
                    }
                    .into()
                }),
                asset_sizes: if matches!(kind, UpdateKind::Android) {
                    rel.assets
                        .into_iter()
                        .map(|asset| (asset.name, asset.size))
                        .collect()
                } else {
                    Default::default()
                },
                release_id: row.release_id,
                tag: rel.tag,
                body: rel.body,
                published_at: row.published_at,
                asset_digests: row.digests,
                missing_asset: row.missing_asset,
                remote_confirmed,
            })
        }
        Err(ShallowError::Parse(e)) => Err(e),
        Err(ShallowError::PayloadCorrupt(_))
        | Err(ShallowError::Miss(ShallowMiss::NotModifiedWithoutCache)) => {
            Err("304 响应但未能提取到有效版本信息".to_string())
        }
        Err(ShallowError::Miss(ShallowMiss::OfflineWithoutCache)) => {
            Err("检查更新网络不可达且无本地缓存".to_string())
        }
    }
}

pub(crate) fn parse_rfc3339_unix(raw: &str) -> Option<i64> {
    let clean = raw.trim();
    if clean.is_empty() {
        return None;
    }
    time::OffsetDateTime::parse(clean, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(|t| t.unix_timestamp())
}

/// 从 `releases/latest` 响应体取发布时间（Unix 秒）；tag 与 `version` 不符时视为未知，
/// 避免拿旧载荷的时间去判定新版本。
fn release_published_at_from_payload(payload: &str, version: &str) -> Option<i64> {
    let row = ReleaseEvidence::from_rest(payload)?;
    row.tag.as_deref().filter(|tag| *tag == version.trim())?;
    row.published_at
}

/// 最新 Release 的发布时间：读手动检查时落库的 GitHub `releases/latest` ETag 载荷；
/// 无载荷或非 GitHub 来源时为 `None`。
pub fn cached_release_published_at(
    state: &dyn CatalogHost,
    clean_id: &str,
    version: &str,
) -> Option<i64> {
    let coords = state.catalog().get_release_coordinates(clean_id).ok()?;
    let ep = crate::github::github_latest_release_endpoint(&coords.owner, &coords.repo);
    let payload = state.db().ok()?.get_cached_payload(&ep).ok().flatten()?;
    release_published_at_from_payload(&payload, version)
}

/// 按需解析 README 多语言变体：`force_refresh` 跳过 DB 与内存备忘直探远端；
/// 非强制且 `detail_ttl_secs > 0` 时复用 TTL 内 `app_details` / 内存备忘；
/// 在途期间若被强制刷新或 OAuth 吊销失效，跳过缓存与 DB 回填，防止旧结果回流。
pub async fn resolve_readme_variants(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    force_refresh: bool,
) -> crate::AppResult<Vec<crate::models::ReadmeVariant>> {
    resolve_readme(state, sources, clean_id, force_refresh)
        .await
        .map(|fetched| fetched.variants)
}

/// 同 [`resolve_readme_variants`]，另带正文没有读全的原因。
pub async fn resolve_readme(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    force_refresh: bool,
) -> crate::AppResult<ReadmeFetch> {
    struct ReadmeProjection;
    let auth = RequestCredential::github(state)?;
    let scope = auth.key();
    let id = crate::forge::canonical_app_id(clean_id).unwrap_or_else(|| clean_id.trim().to_owned());
    let table = state
        .signals()
        .request_flights()
        .get::<ReadmeProjection, _, crate::AppResult<ReadmeFetch>>();
    auth.scope(
        state.signals(),
        crate::request_scope::memo_scope(scope.clone(), async {
            let epoch =
                (!force_refresh).then(|| state.catalog_ctx().readme.current_readme_epoch(&id));
            let key = (
                id.clone(),
                force_refresh,
                scope,
                sources.github_api_base.map(str::to_owned),
                state.catalog().projection_version(),
                epoch,
            );
            let result = table
                .run(key, || {
                    Box::pin(resolve_readme_once(
                        state,
                        sources,
                        &id,
                        force_refresh,
                        &auth,
                    ))
                })
                .await;
            auth.check_current(state)?;
            result.as_ref().clone()
        }),
    )
    .await
}

/// 详情请求存下的默认 README 原文。
fn downloaded_readme(state: &dyn CatalogHost, clean_id: &str) -> Option<DownloadedReadme> {
    let coords = state.catalog().get_repo_coordinates(clean_id).ok()?;
    let endpoint = crate::github::github_readme_endpoint(&coords.owner, &coords.repo);
    let mut rows = state.db().ok()?.get_detail_etag_rows(&[&endpoint]).ok()?;
    let (etag, text) = rows.remove(&endpoint)?;
    Some(DownloadedReadme { etag, text })
}

async fn resolve_readme_once(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    clean_id: &str,
    force_refresh: bool,
    auth: &RequestCredential,
) -> crate::AppResult<ReadmeFetch> {
    let complete = |variants| ReadmeFetch {
        variants,
        failure: None,
    };
    auth.check_current(state)?;
    if force_refresh {
        if let Ok(coords) = state.catalog().get_repo_coordinates(clean_id) {
            state.catalog_ctx().readme.invalidate_readme_cache(
                &coords.owner,
                &coords.repo,
                clean_id,
            );
        } else {
            state
                .catalog_ctx()
                .readme
                .invalidate_readme_cache("", "", clean_id);
        }
    }
    let ttl_secs = state.db().ok().map(|db| detail_ttl_secs(&db)).unwrap_or(0);
    if !force_refresh && ttl_secs > 0 {
        if let Ok(db) = state.db() {
            auth.check(state, &db)?;
            if let Ok(Some(cached)) = db.get_app_detail(clean_id, Some(ttl_secs)) {
                if let Some(variants) = cached.readme_variants {
                    if !variants.is_empty() {
                        return Ok(complete(variants));
                    }
                }
            }
            if let Some(variants) = state
                .catalog_ctx()
                .readme
                .cached_readme_variants_since(clean_id, ttl_secs, None)
            {
                let _ = db.update_detail_readme_variants(clean_id, &variants);
                return Ok(complete(variants));
            }
        }
    }

    let start_epoch = state.catalog_ctx().readme.current_readme_epoch(clean_id);
    let token = auth.token();
    let fetch_ttl = if force_refresh { 0 } else { ttl_secs };
    let fetched = state
        .catalog()
        .fetch_readme_variants(
            clean_id,
            token,
            sources.github_api_base,
            Some(fetch_ttl),
            async {
                // 列目录期间主详情可能刚开始，或已经结束。只旁听现有任务，不能触发新的详情请求。
                if !force_refresh {
                    let key =
                        detail_key(state, sources, clean_id, RefreshMode::Cached.into(), auth);
                    state
                        .signals()
                        .request_flights()
                        .get::<DetailFlight, _, crate::AppResult<DetailFetch>>()
                        .wait_if_running(&key)
                        .await;
                }
                auth.check_current(state)?;
                Ok(state
                    .catalog_ctx()
                    .readme
                    .take_download(clean_id)
                    .or_else(|| downloaded_readme(state, clean_id)))
            },
        )
        .await?;

    // 没读全的结果不保存，否则有效期内再打开会被当成完整正文，也会替换已有的完整正文。
    if fetched.failure.is_none()
        && state.catalog_ctx().readme.current_readme_epoch(clean_id) == start_epoch
        && !fetched.variants.is_empty()
    {
        let variants = &fetched.variants;
        if let Ok(db) = state.db() {
            auth.check(state, &db)?;
            if ttl_secs > 0 {
                state
                    .catalog_ctx()
                    .readme
                    .store_readme_variants_memo(clean_id, variants, ttl_secs);
            }
            let _ = db.update_detail_readme_variants(clean_id, variants);
        }
    }
    Ok(fetched)
}

/// 详情对应的原始 Release 响应，含展示列表会略去的分包、签名和校验清单。
/// 只在发布身份和全部构建资产 ID 都与详情一致时返回。
pub fn release_inventory(
    state: &dyn CatalogHost,
    detail: &AppDetail,
) -> crate::AppResult<Option<crate::github::models::GitHubReleaseResponse>> {
    let Some(record) = detail.release.as_ref() else {
        return Ok(None);
    };
    let Some((owner, repo)) = record.repo.split_once('/') else {
        return Ok(None);
    };
    let endpoint = crate::github::github_latest_release_endpoint(owner, repo);
    let Some((_, payload)) = state
        .db()?
        .get_detail_etag_rows(&[&endpoint])?
        .remove(&endpoint)
    else {
        return Ok(None);
    };
    Ok(
        serde_json::from_str::<crate::github::models::GitHubReleaseResponse>(&payload)
            .ok()
            .filter(|raw| {
                let id = raw.node_id.clone().or(raw.id.map(|id| id.to_string()));
                raw.tag_name == detail.core.latest_version
                    && id.is_some()
                    && id == record.id
                    && crate::github::update_releases::rest_asset_ids(&raw.assets).as_ref()
                        == Some(&record.asset_ids)
            }),
    )
}

/// 本机保存的正文，不看有效期也不联网。未取得语言变体时用详情自带的默认正文，
/// 但不包括没有 README 时按名称和简介拼出的占位文字。默认正文随详情读到，读取时间取详情的时间。
pub fn cached_readme(
    state: &dyn CatalogHost,
    clean_id: &str,
) -> crate::AppResult<Option<Vec<crate::models::ReadmeVariant>>> {
    let Some(row) = state.db()?.get_app_detail(clean_id, None)? else {
        return Ok(None);
    };
    if let Some(variants) = row.readme_variants.filter(|list| !list.is_empty()) {
        return Ok(Some(variants));
    }
    let body = row.readme_markdown;
    let core = &row.core;
    let placeholder = std::iter::once(core.description.as_str())
        .chain(core.description_en.as_deref())
        .any(|text| body == crate::github::detail_fetch::placeholder_readme(&core.name, text));
    if body.trim().is_empty() || placeholder {
        return Ok(None);
    }
    let variant = crate::models::ReadmeVariant {
        lang: String::new(),
        path: "README.md".into(),
        markdown: body,
        read_at: row.cached_at,
    };
    Ok(Some(vec![variant]))
}

#[cfg(test)]
#[path = "detail_service_tests.rs"]
mod tests;
