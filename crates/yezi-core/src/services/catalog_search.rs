use crate::github::metrics::{Sample, Scene};
pub use crate::github::repo_batch::RepoFetchError;
use crate::github::search::RepoCacheWrite;
use crate::icons::{IconFetchCtx, IconLane, RepoCoord};
use crate::models::{AppCore, AppSummary};
use crate::repositories::card_hydrator::{
    self, CardWrite, LocalHitSource, RemoteRow, TrendRepoRevalidation,
};
use crate::AppState;
use crate::{FetchErrorKind, FetchFailure};

/// 在线搜索回包：行 + 后端拍板的 search_id 回声。
/// 前端以此 sid 为准做图标门控（以后端为准，后端说什么前端认什么）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct OnlineSearchResult {
    /// 仅用于校验异步索引写入，不持久化到快照。
    pub auth_generation: u64,
    pub has_more: bool,
    pub rows: Vec<AppSummary>,
    pub sid: String,
    /// 搜索或单仓直查失败、回退旧载荷时的原因。桌面前端收到布尔值 `is_stale`，不把这批行写入列表缓存。
    #[serde(
        rename = "is_stale",
        serialize_with = "as_flag",
        skip_serializing_if = "Option::is_none"
    )]
    pub stale: Option<FetchErrorKind>,
    /// 本页 `repo_card_cache` 已确认无可安装资产（平台为空）的未收录行规范 id。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub confirmed_other_ids: Vec<String>,
    /// 本页私有仓库的规范 id（登出时前端据此清理内存私有卡）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub private_ids: Vec<String>,
}

fn as_flag<S: serde::Serializer>(
    reason: &Option<FetchErrorKind>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_bool(reason.is_some())
}

impl OnlineSearchResult {
    fn rows_only(
        rows: Vec<AppSummary>,
        sid: String,
        auth: &yezi_catalog::RequestCredential,
    ) -> Self {
        Self {
            auth_generation: auth.auth_generation(),
            has_more: false,
            rows,
            sid,
            stale: None,
            confirmed_other_ids: Vec::new(),
            private_ids: Vec::new(),
        }
    }
}

/// 单仓直查命中：卡片 + 平台已确认 Other + 私有标记 + 是否需后台流式补图。
struct DirectLookupHit {
    raw_license: Option<yezi_model::catalog_models::GitHubLicense>,
    item: AppSummary,
    confirmed_other: bool,
    is_private: bool,
    needs_icon_stream: bool,
    /// 回退旧载荷时本次请求的失败原因。
    failure: Option<FetchErrorKind>,
}

/// 派生搜索结果后台流式图标探测（`Search` 通道世代推进后协作取消）。
fn spawn_search_icon_stream(
    state: &AppState,
    candidates: Vec<RepoCoord>,
    token: Option<String>,
    search_id: &str,
    gen: u64,
) {
    crate::icons::spawn_icon_fetch_lane(
        state,
        state.events.as_ref(),
        IconFetchCtx::Search {
            search_id: search_id.to_string(),
            gen,
        },
        candidates,
        token,
    );
}

/// 按坐标取一个 GitHub 仓库的摘要；取不到返回 `None`。
pub(super) async fn lookup_github_repo(
    state: &AppState,
    coord: &crate::forge::UniversalRepoCoord,
    auth: &yezi_catalog::RequestCredential,
    api_base: Option<&str>,
) -> Option<(
    AppSummary,
    Option<yezi_model::catalog_models::GitHubLicense>,
)> {
    // Draft creation needs the current repository identity even after a rename.
    let lookup = direct_github_lookup(state, coord, true, auth, api_base);
    let hit = Box::pin(lookup).await?;
    Some((hit.item, hit.raw_license))
}

/// GitHub 单仓直查：优先命中本地缓存，未命中再请求 `/repos/{owner}/{repo}` 并回填详情与平台。
/// 缺确认图标时由调用方异步流式补图；失败返回 `None` 以便回退关键词搜索。
async fn direct_github_lookup(
    state: &AppState,
    coord: &crate::forge::UniversalRepoCoord,
    is_force: bool,
    auth: &yezi_catalog::RequestCredential,
    api_base: Option<&str>,
) -> Option<DirectLookupHit> {
    let target = RepoCoord {
        id: coord.to_app_id(),
        owner: coord.owner.clone(),
        repo: coord.repo.clone(),
    };
    let pre = card_hydrator::preload(state, std::slice::from_ref(&target), true, |_| {}).await;
    let pre_confirmed = pre.confirmed_icon(&target);
    auth.check_current(state).ok()?;
    let token = auth.token();
    let (mut cached_etag, mut cached_payload, mut soft_fresh_payload) =
        pre.etag_inputs(&target, crate::now_secs(), is_force);
    // 纵深防御：无有效 GitHub 令牌时绝不从残留 ETag 载荷复活私有仓库。
    if token.is_none() {
        if soft_fresh_payload
            .as_deref()
            .and_then(crate::github::search::repo_json_is_private)
            == Some(true)
        {
            soft_fresh_payload = None;
        }
        if cached_payload
            .as_deref()
            .and_then(crate::github::search::repo_json_is_private)
            == Some(true)
        {
            cached_etag = None;
            cached_payload = None;
        }
    }
    let local_hit = if is_force || (token.is_none() && pre.known_private(&target)) {
        None
    } else {
        pre.local_hit(
            &state.catalog,
            &target,
            pre_confirmed.as_deref(),
            soft_fresh_payload.as_deref(),
            true,
        )
    };
    let from_repo_card = matches!(&local_hit, Some((_, LocalHitSource::RepoCard)));
    let (item, cache_write, touched_url, failure, remote_private, raw_license) = match local_hit {
        Some((hit, _)) => {
            Scene::Repo.record(Sample::Local);
            (hit, None, None, None, None, None)
        }
        None => {
            let out = state
                .catalog
                .fetch_online_repo_with_etag_outcome(
                    &target.owner,
                    &target.repo,
                    token,
                    Some(pre_confirmed.clone().unwrap_or_default()),
                    cached_etag,
                    cached_payload.clone(),
                    false,
                    api_base,
                )
                .await
                .ok()?;
            (
                out.item,
                out.cache_write,
                out.touched_url,
                out.stale,
                Some(!out.is_explicitly_public),
                out.raw_license,
            )
        }
    };
    if failure.is_some() {
        Scene::Repo.record(Sample::Stale);
    }
    let payload_private = remote_private.or_else(|| {
        cached_payload
            .as_deref()
            .and_then(crate::github::search::repo_json_is_private)
    });
    let card = if from_repo_card || failure.is_some() {
        CardWrite::Skip
    } else {
        CardWrite::Upsert {
            is_private: payload_private,
        }
    };
    let row = RemoteRow {
        summary: item,
        card,
        project_curated: true,
    };
    let hydrated = card_hydrator::write_through_authorized(
        state,
        vec![row],
        auth,
        Default::default(),
        Some(pre.icons()),
        |db| {
            let now = crate::now_secs();
            if let Some(RepoCacheWrite::Validated {
                url,
                etag,
                payload: text,
            }) = &cache_write
            {
                let _ = db.save_etag(url, etag, text, now);
            }
            if let Some(url) = &touched_url {
                let _ = db.touch_etag(url, now);
            }
        },
    )
    .await
    .ok()?
    .pop()?;
    let card_private = from_repo_card && hydrated.cached_private;
    let item = hydrated.summary;
    let needs_icon_stream = !state.catalog.is_cataloged(&item.core.id)
        && !item.core.icon.contains("simpleicons.org")
        && item.core.icon.trim().is_empty();
    Some(DirectLookupHit {
        raw_license,
        item,
        confirmed_other: hydrated.confirmed_other,
        is_private: payload_private.unwrap_or(card_private),
        needs_icon_stream,
        failure,
    })
}

pub async fn search_apps(
    state: &AppState,
    query: String,
    limit: Option<usize>,
    offset: Option<usize>,
) -> crate::AppResult<Vec<AppSummary>> {
    let filtered = super::catalog_browse::visible_apps(state, &query, None, None)?;
    let paged = paginate_optional(filtered, limit, offset);
    Ok(paged)
}

/// 纯函数：可选分页切片（本地搜索 `limit/offset=None=全量` 语义 SSOT）。
/// None=全量，Some 切 slice，越界守好。
pub fn paginate_optional<T: Clone>(
    items: Vec<T>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Vec<T> {
    match (limit, offset) {
        (None, None) => items,
        _ => {
            let off = offset.unwrap_or(0);
            if off >= items.len() {
                return Vec::new();
            }
            let end = match limit {
                Some(l) => off.saturating_add(l).min(items.len()),
                None => items.len(),
            };
            items[off..end].to_vec()
        }
    }
}

/// 在线搜索：支持多源/GitHub 单仓直查（第 1 页返回单条）与 GitHub 关键词分页搜索。
/// 非强制刷新走 ETag 条件请求并合并本地缓存，缺图标的未收录项后台流式补齐。
pub async fn search_apps_online(
    state: &AppState,
    query: String,
    search_id: Option<String>,
    page: Option<u32>,
    per_page: Option<u32>,
    force_refresh: bool,
) -> Result<OnlineSearchResult, FetchFailure> {
    state
        .scope(Scene::Search.track(search_apps_online_inner(
            state,
            query,
            search_id,
            page,
            per_page,
            force_refresh,
        )))
        .await
}

fn finish_forge_lookup(
    state: &AppState,
    auth: &yezi_catalog::RequestCredential,
    mut row: AppSummary,
    confirmed_other: bool,
    sid: String,
) -> crate::AppResult<OnlineSearchResult> {
    // 验证凭据与更新富卡共用数据库锁，避免迟到回包在换号后写入。
    let written = {
        let db = state.db()?;
        auth.check(state, &db)?;
        card_hydrator::upsert_repo_card(&state.catalog, &db, &row, confirmed_other, None)
    };
    state.catalog.stamp_summary(&mut row);
    let mut result = OnlineSearchResult::rows_only(vec![row], sid, auth);
    if confirmed_other && written {
        result
            .confirmed_other_ids
            .push(result.rows[0].core.id.to_lowercase());
    }
    Ok(result)
}

async fn search_apps_online_inner(
    state: &AppState,
    query: String,
    search_id: Option<String>,
    page: Option<u32>,
    per_page: Option<u32>,
    force_refresh: bool,
) -> Result<OnlineSearchResult, FetchFailure> {
    let is_force = force_refresh;
    let search_start = std::time::Instant::now();
    let current_gen = state.catalog.context.icon_lanes.advance(IconLane::Search);
    let actual_search_id = search_id.unwrap_or_else(|| current_gen.to_string());
    let eff_page = crate::config::LimitsConfig::normalize_online_search_page(page);
    let hidden_ids: std::collections::HashSet<String> = super::hidden_rule_ids(state)?;
    let coordinate = crate::forge::RepositoryUrlParser::parse(&query);
    let mut auth = match &coordinate {
        Some(coord) if coord.forge != crate::forge::ForgeType::GitHub => {
            yezi_catalog::RequestCredential::for_repository(state, coord)?
        }
        _ => yezi_catalog::RequestCredential::github(state)?,
    };
    let rows_only = |rows, auth: &yezi_catalog::RequestCredential| {
        OnlineSearchResult::rows_only(rows, actual_search_id.clone(), auth)
    };
    if let Some(coord) = coordinate {
        if coord.forge != crate::forge::ForgeType::GitHub {
            // 单仓直查在 page > 1 时返回空页。
            if eff_page > 1 {
                return Ok(rows_only(Vec::new(), &auth));
            }
            let repo = crate::forge::ForgeRegistry::fetch_repo(&coord, auth.token());
            let hit = auth.scope(&state.signals, repo).await;
            auth.check_current(state)?;
            if let Ok(repo_info) = hit {
                let release =
                    crate::forge::ForgeRegistry::fetch_latest_release(&coord, auth.token());
                let release_res = auth.scope(&state.signals, release).await;
                auth.check_current(state)?;
                let release_ok = release_res.is_ok();
                let (latest_ver, platforms) = match release_res {
                    Ok(r) => {
                        let size_gate = crate::release_assets::size_gate_for_forge(coord.forge);
                        let plats = crate::release_assets::platforms_from_assets_with_gate(
                            &r.assets, size_gate,
                        );
                        (r.tag_name, plats)
                    }
                    Err(_) => ("latest".to_string(), Vec::new()),
                };
                let mut ev =
                    crate::z_log::WideEvent::new("search", "online ok").with_started(search_start);
                ev.field("query_chars", query.chars().count())
                    .field("hits", 1)
                    .dev("mode", "forge")
                    .dev("forge", coord.forge.as_str())
                    .dev("force", is_force);
                ev.info();
                let app_id = coord.to_app_id();
                if hidden_ids.contains(&app_id) {
                    return Ok(rows_only(Vec::new(), &auth));
                }
                let icon_coord = RepoCoord {
                    id: app_id.clone(),
                    owner: coord.owner.clone(),
                    repo: coord.repo.clone(),
                };
                let icon = card_hydrator::confirmed_icon(state, &icon_coord)
                    .await
                    .unwrap_or_default();
                let row = AppSummary {
                    core: AppCore {
                        id: app_id,
                        name: repo_info.name,
                        description_en: repo_info.description.clone(),
                        owner: coord.owner,
                        repo: coord.repo,
                        icon,
                        icon_bg: crate::github::http::DEFAULT_ICON_BG.to_string(),
                        description: repo_info
                            .description
                            .unwrap_or_else(|| "跨平台开源项目".to_string()),
                        stars: repo_info.stars,
                        forks: repo_info.forks,
                        license: "OpenSource".to_string(),
                        latest_version: latest_ver,
                        category: "external".to_string(),
                        category_name: "跨平台开源".to_string(),
                        is_verified: false,
                        forge: Some(coord.forge.as_str().to_string()),
                        forge_host: Some(coord.host),
                        homepage: repo_info.homepage.clone(),
                        platforms,
                        is_cataloged: None,
                        source: None,
                        status: None,
                        added_at: None,
                        released_at: None,
                        alternatives: Vec::new(),
                    },
                };
                let confirmed_other = release_ok && row.core.platforms.is_empty();
                let found =
                    finish_forge_lookup(state, &auth, row, confirmed_other, actual_search_id)?;
                return Ok(found);
            }
            // 多源直查未命中时按 GitHub 关键词搜索，不向 GitHub 发送其他主机的凭据。
            auth = yezi_catalog::RequestCredential::github(state)?;
        } else if query.contains('/')
            || query.starts_with("https://")
            || query.starts_with("gh:")
            || query.starts_with("github:")
        {
            // 单仓直查在 page > 1 时返回空页。
            if eff_page > 1 {
                return Ok(rows_only(Vec::new(), &auth));
            }
            let direct = direct_github_lookup(state, &coord, is_force, &auth, None);
            let hit = auth.scope(&state.signals, Scene::Repo.track(direct)).await;
            auth.check_current(state)?;
            if let Some(hit) = hit {
                if hidden_ids.contains(&hit.item.core.id) {
                    return Ok(rows_only(Vec::new(), &auth));
                }
                let mut ev =
                    crate::z_log::WideEvent::new("search", "online ok").with_started(search_start);
                ev.field("query_chars", query.chars().count())
                    .field("hits", 1)
                    .dev("mode", "direct")
                    .dev("force", is_force);
                ev.info();
                if hit.needs_icon_stream {
                    let token = auth.token().map(str::to_owned);
                    let icon_coord = RepoCoord {
                        id: hit.item.core.id.to_lowercase(),
                        owner: hit.item.core.owner.clone(),
                        repo: hit.item.core.repo.clone(),
                    };
                    auth.scope(&state.signals, async {
                        spawn_search_icon_stream(
                            state,
                            vec![icon_coord],
                            token,
                            &actual_search_id,
                            current_gen,
                        );
                    })
                    .await;
                }
                let id = hit.item.core.id.to_lowercase();
                let mut result = rows_only(vec![hit.item], &auth);
                result.stale = hit.failure;
                if hit.confirmed_other {
                    result.confirmed_other_ids.push(id.clone());
                }
                if hit.is_private {
                    result.private_ids.push(id);
                }
                auth.check_current(state)?;
                return Ok(result);
            }
        }
    }

    // 旧载荷供离线降级，匿名请求还可使用 ETag。
    let endpoint = crate::github::search::online_search_endpoint(&query, page, per_page);
    let (cached_etag, cached_payload) = match (&endpoint, state.db()) {
        (Some(ep), Ok(db)) => {
            let mode = crate::github::refresh::Resource::Search.mode(is_force);
            let etag = if auth.token().is_none() && mode.allow_etag() {
                db.get_etag(ep).ok().flatten()
            } else {
                None
            };
            (etag, db.get_cached_payload(ep).ok().flatten())
        }
        _ => (None, None),
    };
    let fetched = match auth
        .scope(
            &state.signals,
            state.catalog.search_github_online(
                &query,
                auth.token(),
                page,
                per_page,
                cached_etag.as_deref(),
                cached_payload.as_deref(),
                None,
                is_force,
            ),
        )
        .await
    {
        Ok(r) => r,
        Err(e) => {
            let mut ev =
                crate::z_log::WideEvent::new("search", "online failed").with_started(search_start);
            ev.field("query_chars", query.chars().count())
                .field("reason", crate::log_support::short_reason(&e.message))
                .dev("page", eff_page)
                .dev("force", is_force);
            ev.warn();
            return Err(e);
        }
    };
    let search_stale = fetched.stale.is_some();
    if search_stale {
        Scene::Search.record(Sample::Stale);
    }
    let search_not_modified = fetched.touched_url.is_some();
    let private_set: std::collections::HashSet<String> = fetched.private_ids.into_iter().collect();
    let repo_seeds: Vec<(String, String)> = if search_stale {
        Vec::new()
    } else {
        fetched
            .repo_payloads
            .into_iter()
            .filter(|(id, _, _)| !state.catalog.is_cataloged(id))
            .map(|(_, url, json)| (url, json))
            .collect()
    };

    // 回退旧载荷的 stale 结果不刷新单仓富卡新鲜度。
    let rows: Vec<RemoteRow> = fetched
        .summaries
        .into_iter()
        .map(|summary| {
            let is_private = Some(private_set.contains(&summary.core.id.to_lowercase()));
            RemoteRow {
                summary,
                card: if search_stale {
                    CardWrite::Skip
                } else {
                    CardWrite::Upsert { is_private }
                },
                project_curated: true,
            }
        })
        .collect();
    let etag_write = fetched.etag_write;
    let touched_url = fetched.touched_url;
    let hydrated = card_hydrator::write_through_authorized(
        state,
        rows,
        &auth,
        fetched.generation,
        None,
        |db| {
            let now = crate::now_secs();
            if let Some((url, etag, text)) = &etag_write {
                let _ = db.save_etag(url, etag, text, now);
            }
            if let Some(url) = &touched_url {
                let _ = db.touch_etag(url, now);
            }
            if !repo_seeds.is_empty() {
                let _ = db.seed_repo_payloads_batch(&repo_seeds, now);
            }
        },
    )
    .await?;
    let confirmed_other_set: std::collections::HashSet<String> = hydrated
        .iter()
        .filter(|h| h.confirmed_other)
        .map(|h| h.summary.core.id.to_lowercase())
        .collect();

    let probe_cap = crate::config::get_project_config()
        .limits
        .clamp_online_search_per_page(per_page);
    let candidates: Vec<RepoCoord> = hydrated
        .iter()
        .filter(|h| h.needs_icon_probe(&state.catalog))
        .take(probe_cap)
        .map(|h| h.icon_coord())
        .collect();
    let results: Vec<AppSummary> = hydrated.into_iter().map(|h| h.summary).collect();

    let mut ev = crate::z_log::WideEvent::new("search", "online ok").with_started(search_start);
    ev.field("query_chars", query.chars().count())
        .field("hits", results.len())
        .dev("mode", "keyword")
        .dev("page", eff_page)
        .dev("force", is_force)
        .dev("not_modified", search_not_modified)
        .dev("stale", search_stale)
        .dev("icon_jobs", candidates.len());
    ev.info();

    let filtered_results: Vec<AppSummary> = if hidden_ids.is_empty() {
        results
    } else {
        results
            .into_iter()
            .filter(|a| !hidden_ids.contains(&a.core.id))
            .collect()
    };

    auth.scope(&state.signals, async {
        spawn_search_icon_stream(
            state,
            candidates,
            auth.token().map(str::to_owned),
            &actual_search_id,
            current_gen,
        );
    })
    .await;

    auth.check_current(state)?;
    let row_ids: Vec<String> = filtered_results
        .iter()
        .map(|r| r.core.id.to_lowercase())
        .collect();
    Ok(OnlineSearchResult {
        auth_generation: auth.auth_generation(),
        has_more: fetched.has_more,
        confirmed_other_ids: row_ids
            .iter()
            .filter(|id| confirmed_other_set.contains(*id))
            .cloned()
            .collect(),
        private_ids: row_ids
            .iter()
            .filter(|id| private_set.contains(*id))
            .cloned()
            .collect(),
        rows: filtered_results,
        sid: actual_search_id.clone(),
        stale: fetched.stale,
    })
}

/// 趋势未收录行 enrichment 入参：待查仓库坐标（与 TrendRepo.owner/repo 对齐）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TrendEnrichRequest {
    pub owner: String,
    pub repo: String,
}

/// 校验趋势 enrich 仓库段：非空、非 `.`/`..` 且不含路径分隔符或空白控制字符。
fn valid_enrich_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg != "."
        && seg != ".."
        && !seg.contains(['/', '\\', ':', '?', '#'])
        && !seg.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// 规范化并截断趋势 enrich 目标列表（最多 40 项），非法坐标以 `None` 占位以保持位置对齐。
fn enrich_targets(repos: Vec<TrendEnrichRequest>) -> Vec<Option<RepoCoord>> {
    repos
        .into_iter()
        .take(40)
        .map(|r| {
            let owner = r.owner.trim().to_string();
            let repo = r.repo.trim().to_string();
            if !valid_enrich_segment(&owner) || !valid_enrich_segment(&repo) {
                return None;
            }
            let id = format!("{}/{}", owner.to_lowercase(), repo.to_lowercase());
            crate::forge::coord::canonical_app_id(&id)?;
            Some(RepoCoord { id, owner, repo })
        })
        .collect()
}

struct EnrichBatchJob {
    coord: RepoCoord,
    pre: Option<String>,
    cached_etag: Option<String>,
    cached_payload: Option<String>,
    fallback_detail: Option<AppSummary>,
}

/// 与原 AppSummary 线格式保持平铺；0 表示只可展示的详情／离线回退。
#[derive(Debug, Clone, serde::Serialize)]
pub struct TrendEnrichedCard {
    #[serde(flatten)]
    pub summary: AppSummary,
    pub updated_at: i64,
    pub confirmed_other: bool,
    /// 已成功读取发布，但资产列表未取完，旧平台结论失效。
    pub assets_incomplete: bool,
    /// 本次请求失败，展示的是旧卡。
    #[serde(skip)]
    pub failure: Option<RepoFetchError>,
}

/// 只有公开的 200／304 可以刷新卡片、写入 ETag 或派发补图。
#[derive(Default)]
struct EnrichFetchOutcome {
    item: Option<AppSummary>,
    revalidation: Option<TrendRepoRevalidation>,
    failure: Option<RepoFetchError>,
}

impl EnrichFetchOutcome {
    fn from_repo_response(
        out: crate::github::search::RepoEtagFetchOutcome,
        conditional: Option<(String, String)>,
    ) -> Self {
        if !out.is_explicitly_public {
            return Self::default();
        }
        let revalidation = if out.stale.is_some() {
            None
        } else if let Some(url) = out.touched_url {
            let Some((etag, payload)) = conditional else {
                return Self::default();
            };
            Some(TrendRepoRevalidation::NotModified { url, etag, payload })
        } else {
            Some(TrendRepoRevalidation::Fetched(out.cache_write))
        };
        Self {
            item: Some(out.item),
            revalidation,
            failure: out.stale.map(RepoFetchError::Failed),
        }
    }
}

/// 批量直查趋势仓库详情，结果与 `jobs` 逐位对齐；单仓失败回退本地详情或 `None`。
/// 只取仓库元数据快返，图标统一由后台 `fetch_icons_stream(Trend)` 补探一次。
async fn fetch_enrich_batch(
    catalog: &crate::github::CatalogService,
    token: Option<String>,
    timeout_each: std::time::Duration,
    jobs: Vec<EnrichBatchJob>,
    api_base: Option<&str>,
) -> Vec<EnrichFetchOutcome> {
    let (requests, contexts): (Vec<_>, Vec<_>) = jobs
        .into_iter()
        .map(|job| {
            let conditional = job.cached_etag.clone().zip(job.cached_payload.clone());
            let request = crate::github::repo_batch::RepoFetchRequest {
                owner: job.coord.owner,
                repo: job.coord.repo,
                pre_confirmed: job.pre,
                cached_etag: job.cached_etag,
                cached_payload: job.cached_payload,
            };
            (request, (conditional, job.fallback_detail))
        })
        .unzip();
    catalog
        .fetch_online_repos(token.as_deref(), timeout_each, requests, api_base)
        .await
        .into_iter()
        .zip(contexts)
        .map(|(result, (conditional, fallback_detail))| match result {
            Ok(out) => EnrichFetchOutcome::from_repo_response(out, conditional),
            Err(failure) => EnrichFetchOutcome {
                item: fallback_detail.filter(|_| failure != RepoFetchError::NotFound),
                revalidation: None,
                failure: Some(failure),
            },
        })
        .collect()
}

fn normalize_trend_board_name(board: Option<&str>) -> String {
    board
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

/// 一个仓库的充实结果。没有富卡时给出原因。
pub type TrendCardResult = Result<TrendEnrichedCard, RepoFetchError>;

/// 批量丰富趋势榜未收录仓库卡片，并在后台流式补齐缺失图标（每次调用推进趋势通道世代 `IconLane::Trend`）。
/// 最多处理前 40 项，单仓失败在原位置给出原因。
///
/// `board` 是前端传入的榜单名，仅归一化后作为 `IconFetchCtx::Trend` 标签回传；
/// 它不限于 `TrendBoardId`，未知值不能被拒绝，因此保持字符串。
pub async fn enrich_trend_cards(
    state: &AppState,
    repos: Vec<TrendEnrichRequest>,
    board: Option<String>,
    force_refresh: bool,
) -> crate::AppResult<Vec<TrendCardResult>> {
    let timeout_each = crate::config::api_timeout_or(std::time::Duration::from_secs(10));
    state
        .scope(enrich_trend_repos_inner(
            state,
            repos,
            board,
            force_refresh,
            |token, jobs| fetch_enrich_batch(&state.catalog, token, timeout_each, jobs, None),
            |board, gen, coords, token| {
                crate::icons::spawn_icon_fetch_lane(
                    state,
                    state.events.as_ref(),
                    IconFetchCtx::Trend { board, gen },
                    coords,
                    token,
                )
            },
        ))
        .await
}

fn trend_oauth_token_present(state: &AppState) -> Option<bool> {
    Some(
        state
            .db()
            .ok()?
            .get_setting(crate::oauth::SETTING_OAUTH_TOKEN)
            .ok()?
            .is_some_and(|token| !token.trim().is_empty()),
    )
}

async fn enrich_trend_repos_inner<F: std::future::Future<Output = Vec<EnrichFetchOutcome>>>(
    state: &AppState,
    repos: Vec<TrendEnrichRequest>,
    board: Option<String>,
    is_force: bool,
    fetch: impl FnOnce(Option<String>, Vec<EnrichBatchJob>) -> F,
    spawn_icons: impl FnOnce(String, u64, Vec<RepoCoord>, Option<String>),
) -> crate::AppResult<Vec<TrendCardResult>> {
    const MISSED: RepoFetchError = RepoFetchError::Failed(FetchErrorKind::Unavailable);
    let enrich_start = std::time::Instant::now();
    let board_name = normalize_trend_board_name(board.as_deref());
    let current_gen = state.catalog.context.icon_lanes.advance(IconLane::Trend);
    let slots = enrich_targets(repos);
    let requested = slots.len();
    let targets: Vec<RepoCoord> = slots.iter().flatten().cloned().collect();
    if targets.is_empty() {
        return Ok(vec![Err(MISSED); requested]);
    }
    let launch_token = crate::services::resolve_active_github_token(state);
    let launch_oauth = trend_oauth_token_present(state);
    let catalog = &state.catalog;
    let pre = card_hydrator::preload(state, &targets, true, |_| {}).await;
    let mut results = vec![Err(MISSED); targets.len()];
    let mut remote_indices = Vec::new();
    let mut batch_jobs = Vec::new();
    let mut icon_coords = Vec::new();
    let now = crate::now_secs();
    for (idx, coord) in targets.iter().enumerate() {
        // 趋势充实仅刷新公开卡片；勿为与账号关联的私有快照发请求或重建持久缓存。
        if pre.known_private(coord) {
            continue;
        }
        let confirmed = pre.confirmed_icon(coord);
        let (mut cached_etag, mut cached_payload, mut soft_fresh_payload) =
            pre.etag_inputs(coord, now, is_force);
        if let Some(payload) = &cached_payload {
            if crate::github::search::repo_json_is_private(payload) == Some(true) {
                continue;
            }
            if !crate::github::search::repo_payload_is_public(payload) {
                cached_etag = None;
                cached_payload = None;
                soft_fresh_payload = None;
            }
        } else {
            cached_etag = None;
        }
        let mut fallback_detail = pre.detail_fallback(coord, confirmed.as_deref());
        if !is_force {
            if let Some((hit, source)) = pre.local_hit(
                catalog,
                coord,
                confirmed.as_deref(),
                soft_fresh_payload.as_deref(),
                true,
            ) {
                let updated_at = match source {
                    LocalHitSource::Catalog => Some(now),
                    LocalHitSource::RepoCard => pre.repo_card_updated_at(coord),
                    LocalHitSource::Payload => pre.repo_etag_checked_at(coord),
                    LocalHitSource::Detail => None,
                };
                if let Some(updated_at) = updated_at {
                    Scene::Trends.record(Sample::Local);
                    results[idx] = Ok(TrendEnrichedCard {
                        confirmed_other: pre.confirmed_other(&hit),
                        assets_incomplete: false,
                        failure: None,
                        summary: hit,
                        updated_at,
                    });
                    if confirmed.is_none()
                        && soft_fresh_payload.is_some()
                        && !catalog.is_cataloged(&coord.id)
                    {
                        icon_coords.push(coord.clone());
                    }
                    continue;
                }
                fallback_detail = Some(hit);
            }
        }
        remote_indices.push(idx);
        batch_jobs.push(EnrichBatchJob {
            coord: coord.clone(),
            pre: Some(confirmed.unwrap_or_default()),
            cached_etag,
            cached_payload,
            fallback_detail: pre.last_known_card(coord).or(fallback_detail),
        });
    }
    let remote_results = if batch_jobs.is_empty() {
        Vec::new()
    } else {
        Scene::Trends
            .track(fetch(launch_token.clone(), batch_jobs))
            .await
    };

    let mut positions = Vec::new();
    let mut rows = Vec::new();
    let revalidated_at = crate::now_secs();
    for (idx, outcome) in remote_indices.into_iter().zip(remote_results) {
        let Some(summary) = outcome.item else {
            results[idx] = Err(outcome.failure.unwrap_or(MISSED));
            continue;
        };
        if let Some(revalidation) = outcome.revalidation {
            positions.push(idx);
            rows.push((summary, revalidation));
        } else {
            Scene::Trends.record(Sample::Stale);
            results[idx] = Ok(TrendEnrichedCard {
                confirmed_other: false,
                assets_incomplete: false,
                failure: Some(outcome.failure.unwrap_or(MISSED)),
                summary: pre.last_known_card(&targets[idx]).unwrap_or(summary),
                updated_at: 0,
            });
        }
    }
    if !rows.is_empty() {
        let hydrated =
            card_hydrator::write_public_trend_cards(state, rows, pre.icons(), revalidated_at).await;
        for (idx, row) in positions.into_iter().zip(hydrated) {
            let Some(row) = row else { continue };
            let coord = &targets[idx];
            if !row.had_confirmed_icon && !catalog.is_cataloged(&coord.id) {
                icon_coords.push(coord.clone());
            }
            results[idx] = Ok(TrendEnrichedCard {
                confirmed_other: row.confirmed_other,
                assets_incomplete: row.assets_incomplete,
                failure: None,
                summary: row.summary,
                updated_at: revalidated_at,
            });
        }
    }
    if !icon_coords.is_empty() {
        // 保持公开仓库的 Trees 回退；切账号或退出后不复用请求捕获的令牌。
        let active_token = crate::services::resolve_active_github_token(state);
        let icon_token = launch_token.filter(|token| {
            Some(token) == active_token.as_ref()
                && launch_oauth.is_some()
                && launch_oauth == trend_oauth_token_present(state)
        });
        spawn_icons(board_name.clone(), current_gen, icon_coords, icon_token);
    }

    let hits = results.iter().filter(|r| r.is_ok()).count();
    let missed = requested.saturating_sub(hits);
    if missed > 0 {
        let mut ev =
            crate::z_log::WideEvent::new("trends", "enrich partial").with_started(enrich_start);
        ev.field("requested", requested)
            .field("hits", hits)
            .field("missed", missed)
            .dev("board", &board_name)
            .dev("force", is_force);
        ev.warn();
    }
    // 按入参位置回填，非法坐标没有对应结果。
    let mut valid_results = results.into_iter();
    Ok(slots
        .iter()
        .map(|slot| slot.as_ref().and_then(|_| valid_results.next()))
        .map(|result| result.unwrap_or(Err(MISSED)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_summary(repo: &str) -> AppSummary {
        serde_json::from_value(serde_json::json!({
            "id": format!("acme/{repo}"), "name": repo, "owner": "acme", "repo": repo,
            "description": "Synthetic", "icon": "", "icon_bg": "", "stars": 5,
            "forks": 0, "license": "", "latest_version": "latest", "category": "external",
            "category_name": "External", "is_verified": false, "platforms": ["windows"],
        }))
        .unwrap()
    }

    fn trend_requests(repos: &[&str]) -> Vec<TrendEnrichRequest> {
        repos
            .iter()
            .map(|repo| TrendEnrichRequest {
                owner: "acme".into(),
                repo: (*repo).into(),
            })
            .collect()
    }

    #[tokio::test]
    async fn trend_enrich_keeps_timeout_visible_without_writing_and_revalidates_public() {
        use crate::github::search::{repo_payload_is_public, RepoEtagFetchOutcome};
        let temp = tempfile::tempdir().unwrap();
        let state = AppState::test_with_dir(
            crate::db::Database::open_in_memory().unwrap(),
            crate::github::CatalogService::new_empty(),
            temp.path().into(),
        );
        let before = crate::now_secs() - 43_201;
        let url304 = crate::github::github_repo_endpoint("acme", "unchanged");
        let public = r#"{"private":false,"visibility":"public"}"#;
        state
            .db()
            .unwrap()
            .save_etag(&url304, "v1", public, before)
            .unwrap();
        let icons = std::cell::RefCell::new(Vec::new());
        let rows = enrich_trend_repos_inner(
            &state,
            trend_requests(&["timeout", "new", "unchanged"]),
            Some("daily".into()),
            false,
            |_token, jobs| {
                assert_eq!(jobs.len(), 3);
                let conditional = jobs[2]
                    .cached_etag
                    .clone()
                    .zip(jobs[2].cached_payload.clone());
                assert_eq!(conditional, Some(("v1".into(), public.into())));
                let public_outcome = |name: &str, touched_url, conditional| {
                    EnrichFetchOutcome::from_repo_response(
                        RepoEtagFetchOutcome {
                            raw_license: None,
                            item: synthetic_summary(name),
                            cache_write: None,
                            touched_url,
                            stale: None,
                            is_explicitly_public: repo_payload_is_public(public),
                        },
                        conditional,
                    )
                };
                std::future::ready(vec![
                    EnrichFetchOutcome {
                        item: Some(synthetic_summary("timeout")),
                        ..Default::default()
                    },
                    public_outcome("new", None, None), // 200 没有 ETag。
                    public_outcome("unchanged", Some(url304.clone()), conditional), // 已验证的 304。
                ])
            },
            |board, _, coords, _| {
                assert_eq!(board, "daily");
                icons.borrow_mut().extend(coords.into_iter().map(|x| x.id));
            },
        )
        .await
        .unwrap();
        assert_eq!(rows[0].as_ref().unwrap().updated_at, 0);
        assert_eq!(
            rows[0].as_ref().unwrap().summary.core.description,
            "Synthetic"
        );
        let db = state.db().unwrap();
        assert!(db.get_repo_card("acme/timeout").unwrap().is_none());
        for (i, repo) in ["new", "unchanged"].into_iter().enumerate() {
            let row = rows[i + 1].as_ref().unwrap();
            let stored = db.get_repo_card(&format!("acme/{repo}")).unwrap().unwrap();
            assert!(row.updated_at > before);
            assert!(stored.updated_at >= row.updated_at);
            assert!(!stored.is_private);
            assert_eq!(
                serde_json::to_value(row).unwrap()["id"],
                format!("acme/{repo}")
            );
        }
        assert!(
            db.get_etag_entries_batch(std::slice::from_ref(&url304))
                .unwrap()[&url304]
                .last_checked_at
                > before
        );
        assert_eq!(icons.into_inner(), ["acme/new", "acme/unchanged"]);
    }

    #[tokio::test]
    async fn trend_enrich_logout_never_flushes_private_or_unknown_visibility() {
        use crate::github::search::{repo_payload_is_public, RepoEtagFetchOutcome};
        let temp = tempfile::tempdir().unwrap();
        let state = AppState::test_with_dir(
            crate::db::Database::open_in_memory().unwrap(),
            crate::github::CatalogService::new_empty(),
            temp.path().into(),
        );
        state
            .db()
            .unwrap()
            .upsert_repo_card(&crate::db::RepoCardUpsert {
                summary: synthetic_summary("known"),
                confirmed_other: false,
                is_private: Some(true),
            })
            .unwrap();
        let rows = enrich_trend_repos_inner(
            &state,
            trend_requests(&["known", "late-private", "unverified"]),
            None,
            true,
            |_token, jobs| {
                assert_eq!(
                    jobs.into_iter().map(|j| j.coord.id).collect::<Vec<_>>(),
                    ["acme/late-private", "acme/unverified"]
                );
                crate::oauth::revoke_oauth_session(
                    &state.catalog.context,
                    &state.db().unwrap(),
                    &state.github_token,
                    crate::oauth::RevokeReason::ManualLogout,
                )
                .unwrap();
                std::future::ready(
                    [
                        ("late-private", r#"{"private":true}"#),
                        ("unverified", r#"{"name":"unknown"}"#),
                    ]
                    .into_iter()
                    .map(|(repo, payload)| {
                        EnrichFetchOutcome::from_repo_response(
                            RepoEtagFetchOutcome {
                                raw_license: None,
                                item: synthetic_summary(repo),
                                cache_write: Some(RepoCacheWrite::Validated {
                                    url: crate::github::github_repo_endpoint("acme", repo),
                                    etag: "etag".into(),
                                    payload: payload.into(),
                                }),
                                touched_url: None,
                                stale: None,
                                is_explicitly_public: repo_payload_is_public(payload),
                            },
                            None,
                        )
                    })
                    .collect(),
                )
            },
            |_, _, _, _| panic!("non-public repos must not reach the icon lane"),
        )
        .await
        .unwrap();
        assert!(rows.iter().all(Result::is_err));
        let db = state.db().unwrap();
        for repo in ["known", "late-private", "unverified"] {
            assert!(db.get_repo_card(&format!("acme/{repo}")).unwrap().is_none());
            assert!(db
                .get_etag(&crate::github::github_repo_endpoint("acme", repo))
                .unwrap()
                .is_none());
        }
    }

    #[tokio::test]
    async fn trend_enrich_replaced_304_cannot_touch_new_etag_or_replay_old_metadata() {
        use crate::github::search::RepoEtagFetchOutcome;
        let temp = tempfile::tempdir().unwrap();
        let state = AppState::test_with_dir(
            crate::db::Database::open_in_memory().unwrap(),
            crate::github::CatalogService::new_empty(),
            temp.path().into(),
        );
        let before = crate::now_secs() - 43_201;
        let url = crate::github::github_repo_endpoint("acme", "replaced");
        let old = r#"{"private":false,"description":"Old snapshot"}"#;
        let new = r#"{"private":false,"description":"New snapshot"}"#;
        state
            .db()
            .unwrap()
            .save_etag(&url, "E1", old, before)
            .unwrap();
        let rows = enrich_trend_repos_inner(
            &state,
            trend_requests(&["replaced"]),
            None,
            false,
            |_token, jobs| {
                let incoming = jobs.into_iter().next().unwrap();
                let conditional = incoming.cached_etag.zip(incoming.cached_payload);
                assert_eq!(conditional, Some(("E1".into(), old.into())));
                state
                    .db()
                    .unwrap()
                    .save_etag(&url, "E2", new, before + 1)
                    .unwrap();
                let mut summary = synthetic_summary("replaced");
                summary.core.description = "Old snapshot".into();
                std::future::ready(vec![EnrichFetchOutcome::from_repo_response(
                    RepoEtagFetchOutcome {
                        raw_license: None,
                        item: summary,
                        cache_write: None,
                        touched_url: Some(url.clone()),
                        stale: None,
                        is_explicitly_public: true,
                    },
                    conditional,
                )])
            },
            |_, _, _, _| panic!("A superseded 304 cannot schedule its icon"),
        )
        .await
        .unwrap();
        assert!(rows[0].is_err());
        let db = state.db().unwrap();
        let final_entry = &db
            .get_etag_entries_batch(std::slice::from_ref(&url))
            .unwrap()[&url];
        assert_eq!(
            (
                final_entry.etag.as_str(),
                final_entry.payload_json.as_str(),
                final_entry.last_checked_at
            ),
            ("E2", new, before + 1)
        );
        assert!(db.get_repo_card("acme/replaced").unwrap().is_none());
    }

    #[tokio::test]
    async fn trend_enrich_public_icon_lane_reuses_only_the_current_credential() {
        use crate::github::search::RepoEtagFetchOutcome;
        for change in [None, Some(false), Some(true)] {
            let temp = tempfile::tempdir().unwrap();
            let state = AppState::test_with_dir(
                crate::db::Database::open_in_memory().unwrap(),
                crate::github::CatalogService::new_empty(),
                temp.path().into(),
            );
            let fixture = "synthetic-launch-fixture";
            *state.github_token.lock().unwrap() = Some(fixture.into());
            let rows = enrich_trend_repos_inner(
                &state,
                trend_requests(&["public"]),
                None,
                true,
                |launch, _| {
                    assert_eq!(launch.as_deref(), Some(fixture));
                    match change {
                        Some(false) => {
                            crate::oauth::revoke_oauth_session(
                                &state.catalog.context,
                                &state.db().unwrap(),
                                &state.github_token,
                                crate::oauth::RevokeReason::ManualLogout,
                            )
                            .unwrap();
                        }
                        Some(true) => {
                            *state.github_token.lock().unwrap() = Some("synthetic-other".into());
                        }
                        None => {}
                    }
                    std::future::ready(vec![EnrichFetchOutcome::from_repo_response(
                        RepoEtagFetchOutcome {
                            raw_license: None,
                            item: synthetic_summary("public"),
                            cache_write: None,
                            touched_url: None,
                            stale: None,
                            is_explicitly_public: true,
                        },
                        None,
                    )])
                },
                |_, _, coords, credential| {
                    assert_eq!(
                        coords.into_iter().map(|r| r.id).collect::<Vec<_>>(),
                        ["acme/public"]
                    );
                    assert_eq!(credential.as_deref(), change.is_none().then_some(fixture));
                },
            )
            .await
            .unwrap();
            assert!(rows[0].is_ok());
        }
    }

    /// 任意仓库都存在的 GitHub mock：GraphQL 按别名回节点，偶数别名带 Windows 安装包，奇数没有发布；
    /// REST 回 200 + ETag。
    async fn github_mock() -> crate::test_support::TestServer {
        use crate::test_support::{serve_concurrent, Reply};
        use serde_json::{json, Value};
        serve_concurrent(|raw| async move {
            if !raw.starts_with("POST /graphql ") {
                let body = json!({"name": "tool", "description": "Rest", "stargazers_count": 1,
                    "forks_count": 0, "private": false, "visibility": "public"});
                return Reply::ok(body.to_string()).header("ETag", "\"rest\"");
            }
            let sent: Value = serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
            let count = sent["variables"].as_object().unwrap().len() / 2;
            let data: serde_json::Map<String, Value> = (0..count)
                .map(|i| {
                    let node = json!({"name": sent["variables"][format!("n{i}")],
                        "description": "Batch", "stargazerCount": 7, "forkCount": 1,
                        "homepageUrl": null, "isPrivate": false, "visibility": "PUBLIC",
                        "defaultBranchRef": {"name": "main"}, "licenseInfo": null,
                        "repositoryTopics": {"nodes": []},
                        "latestRelease": (i % 2 == 0).then(|| json!({"tagName": "v7",
                            "releaseAssets": {"pageInfo": {"hasNextPage": sent["variables"][format!("n{i}")] == "large"},
                                "nodes": [{"name": "tool-setup.exe", "size": 9_000_000}]}}))});
                    (format!("r{i}"), node)
                })
                .collect();
            Reply::ok(json!({ "data": data }).to_string())
        })
        .await
    }

    /// 经真实批量拉取跑一次 enrich，返回卡片与进入补图通道的 id。
    async fn enrich_against(
        state: &AppState,
        srv: &crate::test_support::TestServer,
        repos: &[&str],
        force: bool,
    ) -> (Vec<TrendCardResult>, Vec<String>) {
        let icons = std::cell::RefCell::new(Vec::new());
        let budget = std::time::Duration::from_secs(5);
        let rows = state
            .scope(enrich_trend_repos_inner(
                state,
                trend_requests(repos),
                None,
                force,
                |token, jobs| {
                    fetch_enrich_batch(&state.catalog, token, budget, jobs, Some(&srv.base))
                },
                |_, _, coords, _| icons.borrow_mut().extend(coords.into_iter().map(|c| c.id)),
            ))
            .await
            .unwrap();
        (rows, icons.into_inner())
    }

    fn mock_state(token: Option<&str>) -> (tempfile::TempDir, AppState) {
        let temp = tempfile::tempdir().unwrap();
        let state = AppState::test_with_dir(
            crate::db::Database::open_in_memory().unwrap(),
            crate::github::CatalogService::new_empty(),
            temp.path().into(),
        );
        *state.github_token.lock().unwrap() = token.map(str::to_string);
        (temp, state)
    }

    #[test]
    fn forge_search_binds_the_host_token_to_its_generation_and_rejects_late_writes() {
        let (_temp, state) = mock_state(Some("github-fixture"));
        let coord =
            crate::forge::RepositoryUrlParser::parse("https://gitlab.com/acme/tool").unwrap();
        state.db().unwrap().exec_write(
            "INSERT INTO host_tokens (host, token, updated_at) VALUES ('gitlab.com', 'host-fixture', 1)", [],
        ).unwrap();
        let capture = || yezi_catalog::RequestCredential::for_repository(&state, &coord).unwrap();
        let old = capture();
        assert_eq!(old.token(), Some("host-fixture"));
        let mut row = synthetic_summary("tool");
        row.core.id = coord.to_app_id();
        row.core.forge = Some("gitlab".into());
        row.core.forge_host = Some(coord.host.clone());
        let finish = |auth| finish_forge_lookup(&state, auth, row.clone(), true, "sid".into());
        state.signals.replace_oauth_session(Some("replacement"));
        assert!(finish(&old).is_err());
        assert!(state
            .db()
            .unwrap()
            .get_repo_card(&row.core.id)
            .unwrap()
            .is_none());

        let current = capture();
        let result = finish(&current).unwrap();
        assert_ne!(result.auth_generation, old.auth_generation());
        assert_eq!(result.auth_generation, current.auth_generation());
        assert_eq!(result.confirmed_other_ids, [row.core.id.clone()]);
        state
            .db()
            .unwrap()
            .exec_write(
                "UPDATE host_tokens SET token = 'new-host' WHERE host = 'gitlab.com'",
                [],
            )
            .unwrap();
        assert!(finish(&current).is_err());
    }

    /// 桌面前端只认布尔值 `is_stale`，新鲜结果不带这个字段。
    #[test]
    fn a_stale_page_reaches_the_desktop_clients_as_a_flag() {
        let wire = |stale| {
            serde_json::to_value(OnlineSearchResult {
                auth_generation: 1,
                has_more: false,
                rows: vec![],
                sid: "sid".into(),
                stale,
                confirmed_other_ids: vec![],
                private_ids: vec![],
            })
            .unwrap()
        };
        assert_eq!(wire(Some(FetchErrorKind::Timeout))["is_stale"], true);
        assert!(wire(None).get("is_stale").is_none());
    }

    #[tokio::test]
    async fn direct_empty_page_carries_the_active_credential_generation() {
        let (_temp, state) = mock_state(Some("same"));
        for token in [Some("same"), None, Some("same")] {
            state.signals.replace_oauth_session(token);
            let result = search_apps_online(&state, "acme/tool".into(), None, Some(2), None, false)
                .await
                .unwrap();
            assert_eq!(result.auth_generation, state.signals.auth_generation());
        }
    }

    #[tokio::test]
    async fn direct_private_search_rejects_delayed_responses_after_session_change() {
        use crate::test_support::{serve, Reply};
        for replacement in [None, Some("other"), Some("same")] {
            let (_temp, state) = mock_state(Some("same"));
            let signals = state.signals.clone();
            signals.replace_oauth_session(Some("same"));
            let auth = yezi_catalog::RequestCredential::github(&state).unwrap();
            let srv = serve(move |_| {
                signals.replace_oauth_session(replacement);
                Reply::ok(r#"{"name":"tool","description":"private","private":true,"visibility":"private","stargazers_count":3,"forks_count":1}"#)
                    .header("etag","old")
            }).await;
            let coord = crate::forge::RepositoryUrlParser::parse("acme/tool").unwrap();
            let hit = state
                .scope(auth.scope(
                    &state.signals,
                    direct_github_lookup(&state, &coord, true, &auth, Some(&srv.base)),
                ))
                .await;
            assert_eq!(srv.hits(), 1);
            assert!(hit.is_none());
            let db = state.db().unwrap();
            assert!(db.get_repo_card("acme/tool").unwrap().is_none());
            assert!(!db
                .has_etag_entry("https://api.github.com/repos/acme/tool")
                .unwrap());
        }
    }

    #[tokio::test]
    async fn direct_lookup_keeps_stale_when_repository_is_offline() {
        use crate::test_support::{serve, Reply};
        let (_temp, state) = mock_state(None);
        let auth = yezi_catalog::RequestCredential::github(&state).unwrap();
        let srv = serve(|_| Reply::status("403 Forbidden")).await;
        let coord = crate::forge::RepositoryUrlParser::parse("acme/tool").unwrap();
        state.db().unwrap().save_etag("https://api.github.com/repos/acme/tool","old",
            r#"{"name":"tool","description":"old","private":false,"visibility":"public","stargazers_count":3,"forks_count":1}"#, 1).unwrap();
        let hit = state
            .scope(direct_github_lookup(
                &state,
                &coord,
                true,
                &auth,
                Some(&srv.base),
            ))
            .await
            .unwrap();
        assert!(hit.failure.is_some());
        assert!(state
            .db()
            .unwrap()
            .get_repo_card("acme/tool")
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn trend_enrich_full_cold_board_costs_four_requests_logged_in_and_forty_anonymous() {
        let names: Vec<String> = (0..40).map(|i| format!("repo-{i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        for (token, expected) in [(Some("synthetic-batch"), 4), (None, 40)] {
            let srv = github_mock().await;
            let (_temp, state) = mock_state(token);
            let (rows, icons) = enrich_against(&state, &srv, &names, false).await;
            assert_eq!(srv.hits(), expected);
            let ids: Vec<_> = rows
                .iter()
                .flatten()
                .map(|r| &r.summary.core.repo)
                .collect();
            assert_eq!(ids, names);
            assert_eq!(icons.len(), 40);
            if token.is_none() {
                continue;
            }
            // 平台与版本已随卡片返回并落库，单仓平台查询不再联网，没有安装包的仓库也一样。
            for (row, expected) in rows.iter().flatten().zip([vec!["windows"], vec![]]) {
                let core = &row.summary.core;
                assert_eq!(row.confirmed_other, expected.is_empty());
                assert_eq!(core.platforms, expected);
                let sources = crate::repositories::DetailSources {
                    github_api_base: Some(&srv.base),
                    forge: None,
                };
                let lite = crate::repositories::detail_service::resolve_platforms_lite(
                    &state, sources, &core.id, false,
                )
                .await
                .unwrap();
                assert!(lite.from_cache);
                assert_eq!(lite.platforms, expected);
            }
            assert_eq!(rows[0].as_ref().unwrap().summary.core.latest_version, "v7");
            assert_eq!(srv.hits(), 4);
        }
    }

    #[tokio::test]
    async fn forced_trend_enrich_distinguishes_verified_empty_from_unknown() {
        for token in [Some("synthetic-batch"), None] {
            let srv = github_mock().await;
            let (_temp, state) = mock_state(token);
            let repos = ["repo-0", "repo-1"];
            for force in [false, true] {
                let (rows, _) = enrich_against(&state, &srv, &repos, force).await;
                let empty = rows[1].as_ref().unwrap();
                assert!(empty.summary.core.platforms.is_empty());
                assert_eq!(empty.confirmed_other, token.is_some());
                assert!(!rows[0].as_ref().unwrap().confirmed_other);
            }
            assert_eq!(srv.hits(), if token.is_some() { 2 } else { 4 });
        }
    }

    #[tokio::test]
    async fn trend_enrich_graphql_seeds_payloads_without_replacing_a_stored_etag() {
        let srv = github_mock().await;
        let (_temp, state) = mock_state(Some("synthetic-batch"));
        let tagged = crate::github::github_repo_endpoint("acme", "tagged");
        let cold = crate::github::github_repo_endpoint("acme", "cold");
        let old = r#"{"private":false,"visibility":"public","description":"Old"}"#;
        state
            .db()
            .unwrap()
            .save_etag(&tagged, "E1", old, 1)
            .unwrap();
        let (rows, _) = enrich_against(&state, &srv, &["cold", "tagged"], false).await;
        assert!(rows
            .iter()
            .flatten()
            .all(|r| r.updated_at > 1 && r.summary.core.description == "Batch"));
        assert_eq!((rows.iter().flatten().count(), srv.hits()), (2, 1));
        {
            let db = state.db().unwrap();
            assert_eq!(
                db.get_etag_and_payload(&tagged).unwrap(),
                Some(("E1".into(), old.into()))
            );
            let (etag, payload) = db.get_etag_and_payload(&cold).unwrap().unwrap();
            assert!(etag.is_empty() && payload.contains("Batch"));
        }

        // 12 小时内再次进入榜单零请求，且仍会为缺图标的仓库补图。
        let (rows, icons) = enrich_against(&state, &srv, &["cold", "tagged"], false).await;
        assert!(rows
            .iter()
            .flatten()
            .all(|r| r.summary.core.description == "Batch"));
        assert_eq!((rows.iter().flatten().count(), srv.hits()), (2, 1));
        assert!(icons.contains(&"acme/cold".to_string()));

        // 卡片过期后查询失败：沿用上次查到的卡片，而不是更早的 ETag 载荷，也不逐仓改走 REST。
        state
            .db()
            .unwrap()
            .exec_write("UPDATE repo_card_cache SET updated_at=2", [])
            .unwrap();
        let down = crate::test_support::serve_concurrent(|_| async {
            crate::test_support::Reply::status("502 Bad Gateway")
        })
        .await;
        let (rows, _) = enrich_against(&state, &down, &["tagged", "never-seen"], false).await;
        let tagged = rows[0].as_ref().unwrap();
        assert_eq!(tagged.summary.core.description, "Batch");
        assert_eq!(tagged.updated_at, 0);
        let failed = RepoFetchError::Failed(FetchErrorKind::Unavailable);
        // 旧卡仍可展示，同时交代本次没有更新成功。
        assert_eq!(tagged.failure, Some(failed));
        assert_eq!(rows[1].as_ref().err(), Some(&failed));
        assert_eq!(down.hits(), 1);
    }

    #[test]
    fn enrich_targets_keeps_positions_and_rejects_dirty_segments() {
        let req = |owner: &str, repo: &str| TrendEnrichRequest {
            owner: owner.to_string(),
            repo: repo.to_string(),
        };
        let slots = enrich_targets(vec![
            req(" Owner ", " Repo "),
            req("", "repo"),
            req(".", "repo"),
            req("owner", ".."),
            req("own/er", "repo"),
            req("owner", "re po"),
            req("owner", "re\u{7}po"),
            req("gh:owner", "repo"),
            req("owner", "repo?x=1"),
            req("ok", "fine"),
        ]);
        assert_eq!(slots.len(), 10, "结果必须与入参逐位对齐");
        let first = slots[0].as_ref().expect("合法坐标保留");
        assert_eq!(
            (first.id.as_str(), first.owner.as_str(), first.repo.as_str()),
            ("owner/repo", "Owner", "Repo")
        );
        for (i, slot) in slots.iter().enumerate().take(9).skip(1) {
            assert!(slot.is_none(), "slot {i} 应被拒绝");
        }
        assert_eq!(slots[9].as_ref().map(|c| c.id.as_str()), Some("ok/fine"));
    }

    #[test]
    fn normalize_trend_board_name_lowercases_custom_and_canonical_values() {
        assert_eq!(normalize_trend_board_name(None), "");
        assert_eq!(normalize_trend_board_name(Some("   ")), "");
        assert_eq!(normalize_trend_board_name(Some(" Daily ")), "daily");
        assert_eq!(
            normalize_trend_board_name(Some("Custom_Board")),
            "custom_board"
        );
    }

    #[tokio::test]
    async fn review_probe_old_detail_cannot_override_current_release_platforms() {
        let (_t, state) = mock_state(Some("synthetic"));
        let mut core = synthetic_summary("one").core;
        core.platforms = vec!["macos".into()];
        core.latest_version = "v1".into();
        let detail = crate::models::AppDetail {
            release_target: None,
            release: None,
            core,
            changelog: String::new(),
            readme_markdown: String::new(),
            readme_variants: None,
            releases: vec![],
            cached_at: Some(1),
            is_stale: None,
            is_private: false,
        };
        state
            .db()
            .unwrap()
            .save_app_detail("acme/one", &detail)
            .unwrap();
        let srv = github_mock().await;
        let (rows, _) = enrich_against(&state, &srv, &["one"], true).await;
        let c = &rows[0].as_ref().unwrap().summary.core;
        assert_eq!(c.latest_version, "v7");
        assert_eq!(c.platforms, ["windows"]);
        let db = state.db().unwrap();
        let cached = db
            .get_repo_card_platform_state("acme/one")
            .unwrap()
            .unwrap();
        assert_eq!(cached.platforms, ["windows"]);
        assert_eq!(cached.latest_version, "v7");
    }

    #[tokio::test]
    async fn incomplete_assets_never_inherit_platforms_or_other() {
        for other in [false, true] {
            let (_temp, state) = mock_state(Some("synthetic"));
            let mut old = synthetic_summary("large");
            old.core.latest_version = "v1".into();
            if other {
                old.core.platforms.clear();
            }
            assert!(card_hydrator::upsert_repo_card(
                &state.catalog,
                &state.db().unwrap(),
                &old,
                other,
                Some(false)
            ));
            let srv = github_mock().await;
            let (rows, _) = enrich_against(&state, &srv, &["large"], true).await;
            assert!(rows[0].as_ref().unwrap().assets_incomplete);
            let core = &rows[0].as_ref().unwrap().summary.core;
            assert_eq!(core.latest_version, "v7");
            assert!(core.platforms.is_empty());
            let cached = state
                .db()
                .unwrap()
                .get_repo_card_platform_state("acme/large")
                .unwrap()
                .unwrap();
            assert!(cached.platforms.is_empty() && !cached.confirmed_other);
        }
    }

    #[tokio::test]
    async fn withdrawn_release_cannot_reuse_a_previous_releases_platforms() {
        let (_temp, state) = mock_state(Some("synthetic"));
        let mut old = synthetic_summary("withdrawn");
        old.core.latest_version = "v1".into();
        assert!(card_hydrator::upsert_repo_card(
            &state.catalog,
            &state.db().unwrap(),
            &old,
            false,
            Some(false)
        ));
        let srv = github_mock().await;
        let (rows, _) = enrich_against(&state, &srv, &["one", "withdrawn"], true).await;
        assert!(rows[1].as_ref().unwrap().summary.core.platforms.is_empty());
        let (cached, _) = enrich_against(&state, &srv, &["withdrawn"], false).await;
        let core = &cached[0].as_ref().unwrap().summary.core;
        assert!(core.platforms.is_empty() && core.latest_version != "v1");
        assert_eq!(srv.hits(), 1);
    }

    #[tokio::test]
    async fn review_probe_stale_card_without_detail_or_etag_survives_transient_failure() {
        let (_t, state) = mock_state(Some("synthetic"));
        assert!(card_hydrator::upsert_repo_card(
            &state.catalog,
            &state.db().unwrap(),
            &synthetic_summary("stale"),
            false,
            Some(false)
        ));
        state
            .db()
            .unwrap()
            .exec_write("UPDATE repo_card_cache SET updated_at=2", [])
            .unwrap();
        let srv = crate::test_support::serve_concurrent(|_| async {
            crate::test_support::Reply::status("502 Bad Gateway")
        })
        .await;
        let (rows, _) = enrich_against(&state, &srv, &["stale"], false).await;
        assert_eq!(srv.hits(), 1);
        assert_eq!(rows[0].as_ref().unwrap().updated_at, 0);
        let gone = crate::test_support::serve_concurrent(|_| async {
            crate::test_support::Reply::ok(
                serde_json::json!({
                    "data":{"r0":null},"errors":[{"type":"NOT_FOUND","path":["r0"]}]
                })
                .to_string(),
            )
        })
        .await;
        let (rows, _) = enrich_against(&state, &gone, &["stale"], false).await;
        assert!(rows[0].is_err());
    }
}
