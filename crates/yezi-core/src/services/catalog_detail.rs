pub use crate::github::readme_document::{
    is_readme_badge, prepare_markdown, prepare_readme, readme_outline, resolve_html_pictures,
    resolve_references, split_code_segments, split_fenced_code_segments, ReadmeDocument,
    ReadmeHeading,
};
use crate::models::{
    AppDetail, AppSummary, HydratedRepoCard, PlatformOutcome, PlatformsLiteResult,
    ReadmeVariantsResponse,
};
use crate::repositories::{card_hydrator, detail_service, DetailSources};
use crate::AppState;

pub(super) mod browse;
pub(super) use browse::{browse_android_detail, browse_detail, cached_actions, read_readme};
pub use browse::{
    AndroidDevice, ApkChoices, BrowseAction, BrowseDetail, BrowseMode, BrowseStatus, DigestBasis,
    ProjectFacts, ReadmePage, ReleaseFile, ReleaseFiles,
};

/// 应用详情：网络默认允许；TTL 命中直返缓存，否则走 ETag 条件请求拉取并落库。
/// `force_refresh` 为手动刷新按钮透传位，为 `true` 时跳过 TTL 与 ETag 复用、直探远端。
pub async fn get_app_details(
    state: &AppState,
    id: String,
    force_refresh: bool,
) -> crate::AppResult<AppDetail> {
    let clean_id = crate::services::require_app_id(&id)?;
    // Keep the large network/cache future out of its callers' scope frames,
    // including the draft enrichment path and both UI dispatch stacks.
    let mut detail = state
        .scope(Box::pin(detail_service::resolve_app_detail(
            state,
            DetailSources::default(),
            &clean_id,
            force_refresh,
        )))
        .await?;
    #[cfg(yezi_desktop)]
    {
        let environment = crate::installer::capabilities::for_host(state).await?;
        let host = crate::installer::local_target_host();
        environment.project(&mut detail, host);
        if state
            .db()?
            .get_managed_record(&clean_id)?
            .is_some_and(|app| app.install_method == "rpm")
        {
            environment.project_bound_rpm(&mut detail);
        }
        {
            let db = state.db()?;
            crate::installer::managed::project_observed_package_choice(
                &db,
                &clean_id,
                &mut detail,
            )?;
        }
        crate::release_assets::rank::order_projected_assets(
            &mut detail.releases,
            &detail.core.repo,
            host,
        );
        crate::release_assets::rank::project_default_asset(&mut detail.releases, host);
    }
    #[cfg(not(yezi_desktop))]
    for asset in &mut detail.releases {
        // Cached desktop choices are not installation capabilities on this device.
        asset.actions = None;
        asset.recommended = false;
    }
    project_release(state, &clean_id, &mut detail)?;
    Ok(detail)
}

/// 详情凭据只绑定同一发布的原始资产，宿主动作不参与资产身份计算。
fn release_target(
    app_id: &str,
    record: &crate::models::ReleaseRecord,
    tag: &str,
    assets: &[crate::models::ReleaseAsset],
) -> Option<crate::models::ReleaseTarget> {
    Some(crate::models::ReleaseTarget {
        default_asset: assets
            .iter()
            .find(|a| {
                a.actions
                    .is_some_and(|caps| caps.default_selected == Some(true))
            })
            .map(|a| a.name.clone()),
        candidates: None,
        digests: Default::default(),
        app_id: app_id.to_owned(),
        repo: record.repo.to_ascii_lowercase(),
        id: record.id.clone()?,
        tag: tag.to_owned(),
        assets: Some(
            assets
                .iter()
                .filter_map(|asset| {
                    Some((
                        asset.name.clone(),
                        yezi_model::digest::source_token(tag, asset)?,
                    ))
                })
                .collect(),
        ),
    })
}

pub(crate) fn project_release(
    state: &AppState,
    clean_id: &str,
    detail: &mut AppDetail,
) -> crate::AppResult<()> {
    detail.release_target = None;
    if detail.release.is_none() && detail.core.forge.as_deref().unwrap_or("github") == "github" {
        // 旧库离线详情缺少发布凭据，只允许阅读。
        detail.is_stale = Some(true);
        detail.release = Some(crate::models::ReleaseRecord {
            apk_checksums: None,
            repo: clean_id.to_owned(),
            id: None,
            date: None,
            page: None,
            asset_count: None,
            asset_ids: Default::default(),
            status: crate::models::ReleaseStatus::Unavailable,
        });
    }
    if let Some(record) = detail.release.as_mut() {
        use crate::models::ReleaseStatus;
        if detail.is_stale == Some(true)
            || (record.status == ReleaseStatus::Available && record.id.is_none())
        {
            record.status = ReleaseStatus::Unavailable;
        }
        if record.status == ReleaseStatus::Available {
            #[cfg(yezi_desktop)]
            {
                if !detail.releases.iter().any(|a| {
                    a.actions.is_some_and(|action| {
                        action.install.can_attempt() || action.update.can_attempt()
                    })
                }) {
                    record.status = ReleaseStatus::NoMatch;
                }
                detail.release_target = release_target(
                    clean_id,
                    record,
                    &detail.core.latest_version,
                    &detail.releases,
                )
                .map(Into::into);
            }
        } else if detail.is_stale == Some(true)
            && state
                .db()?
                .release_source(clean_id)?
                .eq_ignore_ascii_case(&record.repo)
        {
            // 旧资产仍可查看。移除可执行动作和直链，防止绕过重新确认。
            for asset in &mut detail.releases {
                asset.download_url.clear();
                asset.actions = None;
                asset.recommended = false;
            }
        } else {
            detail.releases.clear();
        }
    }
    Ok(())
}

/// 平台轻量回填：优先命中收录目录与 TTL 内缓存，未命中时仅拉取 latest release 推导平台列表（不写 `app_details`）。
/// `force_refresh = true` 时跳过缓存快径直探远端。
pub async fn get_platforms_lite(
    state: &AppState,
    id: String,
    force_refresh: bool,
) -> crate::AppResult<PlatformsLiteResult> {
    let clean_id = crate::services::require_app_id(&id)?;
    state
        .scope(detail_service::resolve_platforms_lite(
            state,
            DetailSources::default(),
            &clean_id,
            force_refresh,
        ))
        .await
}

use crate::github::repo_batch::REPO_CONCURRENCY as PLATFORM_LITE_CONCURRENCY;

/// Association is in first-input order. Aliases share one resolution and one write-back.
#[derive(Debug)]
pub struct PlatformLiteBatchItem {
    pub id: String,
    pub input_ids: Vec<String>,
    pub result: Option<PlatformsLiteResult>,
    pub error: Option<String>,
}

impl PlatformLiteBatchItem {
    pub fn outcome(&self) -> PlatformOutcome {
        PlatformOutcome::classify(self.result.as_ref().filter(|_| self.error.is_none()))
    }
}

// 在交付时统一判定，避免账号切换撤回结果后仍保留旧分类。
impl serde::Serialize for PlatformLiteBatchItem {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut row = serializer.serialize_map(None)?;
        row.serialize_entry("id", &self.id)?;
        row.serialize_entry("input_ids", &self.input_ids)?;
        row.serialize_entry("outcome", &self.outcome())?;
        if let Some(result) = &self.result {
            row.serialize_entry("result", result)?;
        }
        if let Some(error) = &self.error {
            row.serialize_entry("error", error)?;
        }
        row.end()
    }
}

/// 列表平台回填：已登录时先合并查询，按共享核心分配的预算逐仓补查。
pub async fn get_platforms_lite_batch(
    state: &AppState,
    ids: Vec<String>,
    force_refresh: bool,
) -> Vec<PlatformLiteBatchItem> {
    platforms_lite_batch_from(state, DetailSources::default(), ids, force_refresh).await
}

fn prepare_platform_batch(input: Vec<String>) -> Vec<PlatformLiteBatchItem> {
    use std::collections::HashMap;
    let mut slots: HashMap<String, usize> = HashMap::new();
    let mut items: Vec<PlatformLiteBatchItem> = Vec::new();
    for raw in input {
        let text = raw.trim();
        if text.is_empty() {
            continue;
        }
        let canonical = super::require_app_id(text);
        let id = canonical.clone().unwrap_or_else(|_| text.to_lowercase());
        if let Some(&slot) = slots.get(&id) {
            let aliases = &mut items[slot].input_ids;
            if !aliases.iter().any(|raw| raw == text) {
                aliases.push(text.into());
            }
        } else {
            slots.insert(id.clone(), items.len());
            items.push(PlatformLiteBatchItem {
                id,
                input_ids: vec![text.into()],
                result: None,
                error: canonical.err(),
            });
        }
    }
    items
}

async fn platforms_lite_batch_from(
    state: &AppState,
    sources: DetailSources<'_>,
    ids: Vec<String>,
    force_refresh: bool,
) -> Vec<PlatformLiteBatchItem> {
    let generation = state.signals.auth_generation();
    let items = prepare_platform_batch(ids);
    let clean_ids: Vec<_> = items
        .iter()
        .filter(|item| item.error.is_none())
        .map(|item| item.id.clone())
        .collect();
    let auth = match yezi_catalog::RequestCredential::github(state) {
        Ok(auth) if state.signals.is_auth_generation(generation) => auth,
        Ok(_) => return failed_platform_batch(items, PLATFORM_BATCH_ACCOUNT_CHANGED),
        Err(err) => return failed_platform_batch(items, &err.to_string()),
    };
    let Some(key) =
        detail_service::platform_batch_key(state, sources, &clean_ids, force_refresh, &auth)
    else {
        return resolve_platform_batch(
            state,
            sources,
            items,
            clean_ids,
            generation,
            force_refresh,
            auth,
        )
        .await;
    };
    struct PlatformFlight;
    let table = state
        .signals
        .request_flights()
        .get::<PlatformFlight, _, Vec<PlatformLiteBatchItem>>();
    let shared = table
        .run(key, || {
            let valid = clean_ids
                .iter()
                .map(|id| PlatformLiteBatchItem {
                    id: id.clone(),
                    input_ids: Vec::new(),
                    result: None,
                    error: None,
                })
                .collect();
            Box::pin(resolve_platform_batch(
                state,
                sources,
                valid,
                clean_ids,
                generation,
                force_refresh,
                auth,
            ))
        })
        .await;
    // 每个调用方保留自己的别名、无效输入和位置，只复用结果。
    let mut rows = items;
    let current = state.signals.is_auth_generation(generation);
    for (row, resolved) in rows
        .iter_mut()
        .filter(|row| row.error.is_none())
        .zip(shared.iter())
    {
        debug_assert_eq!(row.id, resolved.id);
        if current {
            row.result = resolved.result.clone();
            row.error = resolved.error.clone();
        } else {
            row.error = Some(PLATFORM_BATCH_ACCOUNT_CHANGED.into());
        }
    }
    rows
}

fn failed_platform_batch(
    mut items: Vec<PlatformLiteBatchItem>,
    reason: &str,
) -> Vec<PlatformLiteBatchItem> {
    for item in &mut items {
        item.error.get_or_insert_with(|| reason.to_owned());
    }
    items
}

async fn resolve_platform_batch(
    state: &AppState,
    sources: DetailSources<'_>,
    items: Vec<PlatformLiteBatchItem>,
    clean_ids: Vec<String>,
    generation: u64,
    force_refresh: bool,
    auth: yezi_catalog::RequestCredential,
) -> Vec<PlatformLiteBatchItem> {
    // 等待方可能在原调用取消后接手，不能以新账号的凭据重发旧请求。
    if !state.signals.is_auth_generation(generation) {
        return failed_platform_batch(items, PLATFORM_BATCH_ACCOUNT_CHANGED);
    }
    let settled = state
        .scope(Box::pin(detail_service::resolve_platforms_lite_batch(
            state,
            sources,
            &clean_ids,
            force_refresh,
            auth,
        )))
        .await;
    let settled = &settled;
    platforms_lite_batch_in_session(
        items,
        &state.catalog.context.repo_slots,
        &state.signals,
        generation,
        |id| async move {
            let settled = settled.as_ref().map_err(Clone::clone)?;
            state
                .scope(Box::pin(settled.resolve(
                    state,
                    sources,
                    &id,
                    force_refresh,
                )))
                .await
        },
    )
    .await
}

const PLATFORM_BATCH_ACCOUNT_CHANGED: &str = "平台回填期间账号状态已切换";

async fn platforms_lite_batch_in_session<F, Fut>(
    items: Vec<PlatformLiteBatchItem>,
    capacity: &tokio::sync::Semaphore,
    signals: &yezi_net::signals::RuntimeSignals,
    generation: u64,
    resolve: F,
) -> Vec<PlatformLiteBatchItem>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = crate::AppResult<PlatformsLiteResult>>,
{
    let resolve = &resolve;
    let mut results = platforms_lite_batch_with(items, capacity, |id| async move {
        if !signals.is_auth_generation(generation) {
            return Err(crate::AppError::new(PLATFORM_BATCH_ACCOUNT_CHANGED));
        }
        resolve(id).await
    })
    .await;
    if !signals.is_auth_generation(generation) {
        for item in &mut results {
            if item.result.take().is_some() {
                item.error = Some(PLATFORM_BATCH_ACCOUNT_CHANGED.into());
            }
        }
    }
    results
}

async fn platforms_lite_batch_with<F, Fut>(
    items: Vec<PlatformLiteBatchItem>,
    capacity: &tokio::sync::Semaphore,
    resolve: F,
) -> Vec<PlatformLiteBatchItem>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = crate::AppResult<PlatformsLiteResult>>,
{
    use futures_util::{stream, StreamExt};
    let mut results = stream::iter(items.into_iter().enumerate())
        .map(|(pos, mut item)| {
            let resolve = &resolve;
            async move {
                if item.error.is_none() {
                    match capacity.acquire().await {
                        Ok(_permit) => match resolve(item.id.clone()).await {
                            Ok(result) => item.result = Some(result),
                            Err(error) => item.error = Some(error.to_string()),
                        },
                        Err(error) => item.error = Some(error.to_string()),
                    }
                }
                (pos, item)
            }
        })
        .buffer_unordered(PLATFORM_LITE_CONCURRENCY)
        .collect::<Vec<_>>()
        .await;
    results.sort_unstable_by_key(|(pos, _)| *pos);
    results.into_iter().map(|(_, item)| item).collect()
}

/// 批量读取本地缓存的应用详情摘要（无网络、只读）：优先读详情与富卡缓存，缺失时回退收录目录。
pub async fn get_cached_app_details_batch(
    state: &AppState,
    ids: Vec<String>,
) -> crate::AppResult<Vec<Option<AppSummary>>> {
    card_hydrator::cached_summaries(state, &ids).await
}

/// 已确认图标来源：本地 `icons/` 缓存文件与远端地址显式区分，调用方无需按字符串形态猜测。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ConfirmedIcon {
    /// 本地图标缓存目录内的绝对路径。
    LocalPath(std::path::PathBuf),
    /// 尚未落盘的远端图标地址（`https://` 等）。
    RemoteUrl(String),
}

impl ConfirmedIcon {
    /// 按是否位于 `icons_dir` 之内归类解析结果。
    pub(crate) fn classify(icons_dir: &std::path::Path, resolved: String) -> Self {
        let path = std::path::Path::new(&resolved);
        if path.is_absolute() && path.starts_with(icons_dir) {
            Self::LocalPath(std::path::PathBuf::from(resolved))
        } else {
            Self::RemoteUrl(resolved)
        }
    }
}

/// 批量读取已确认的本地图标（无网络、不触发后台补图）：优先 `app_icon_cycles`，其次收录项官方图标。
pub async fn get_confirmed_icons_batch(
    state: &AppState,
    ids: Vec<String>,
) -> crate::AppResult<Vec<Option<ConfirmedIcon>>> {
    let jobs = {
        let db = state.db()?;
        let pendings: Vec<crate::icons::PendingIcon> = ids
            .iter()
            .map(|raw| {
                let clean_id = crate::forge::canonical_app_id(raw.trim()).unwrap_or_default();
                crate::icons::PendingIcon::for_clean_id(&state.catalog, &clean_id)
            })
            .collect();
        crate::icons::plan_pending_icons(&db, &pendings)
    };
    let icons_dir = state.icons_dir();
    let icons = crate::icons::resolve_icons_offloaded(state, jobs).await;
    Ok(icons
        .into_iter()
        .map(|icon| icon.map(|s| ConfirmedIcon::classify(&icons_dir, s)))
        .collect())
}

/// 批量水合单仓富卡（无网络）：收录项投影目录元数据，未收录项读 `repo_card_cache`（缺失回退 `app_details`），
/// 并叠加确认图标与收录标记。
pub async fn get_repo_cards_batch(
    state: &AppState,
    ids: Vec<String>,
) -> crate::AppResult<Vec<Option<HydratedRepoCard>>> {
    card_hydrator::repo_cards(state, &ids).await
}

/// 批量本地水合合集应用概要（零网络）：用于 `yezi://collection` 预览弹窗。
pub async fn resolve_collection_apps(
    state: &AppState,
    app_ids: Vec<String>,
) -> crate::AppResult<Vec<AppSummary>> {
    card_hydrator::collection_apps(state, &app_ids).await
}

/// 通用图片磁盘缓存查询：命中或下载后返回本地磁盘绝对路径。
pub async fn fetch_or_cache_asset(
    state: &AppState,
    url: String,
    app_id: Option<String>,
) -> crate::AppResult<std::path::PathBuf> {
    let app = app_id.unwrap_or_default();
    crate::github::asset_fetch::fetch_or_cache_asset_in_cache_dir(
        &state.catalog.context,
        &state.cache_dir,
        &state.db,
        &url,
        &app,
    )
    .await
}

/// 按需获取应用的多语言 README 变体：`force_refresh = true` 跳过本地缓存直探远端。
pub async fn get_readme_variants(
    state: &AppState,
    app_id: String,
    force_refresh: bool,
) -> crate::AppResult<ReadmeVariantsResponse> {
    // 归一化入站 id；未知标识直接拒绝，避免触碰网络。
    let clean_id = crate::services::require_app_id(&app_id)?;
    let fetched = state
        .scope(detail_service::resolve_readme(
            state,
            DetailSources::default(),
            &clean_id,
            force_refresh,
        ))
        .await?;
    Ok(ReadmeVariantsResponse {
        variants: fetched.variants,
        failure: fetched.failure,
    })
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SimilarAppItem {
    pub app: AppSummary,
    pub similarity: f64,
    pub reasons: Vec<crate::recommend::Reason>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SimilarAppsResponse {
    pub target_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub target_alternatives: Vec<String>,
    pub items: Vec<SimilarAppItem>,
}

/// `get_similar_apps` 共享规划阶段：短锁取隐藏规则与待解析确认图标计划后立即释放 `state.db()`。
#[allow(clippy::too_many_arguments)]
fn plan_similar_apps(
    state: &AppState,
    app_id: &str,
    name: Option<&str>,
    owner: Option<&str>,
    category: Option<&str>,
    description: Option<&str>,
    description_en: Option<&str>,
    limit: Option<usize>,
) -> crate::AppResult<(
    crate::github::catalog_service::SimilarAppsPlan,
    Vec<crate::icons::DeferredIcon>,
)> {
    let clean_id = crate::services::require_app_id(app_id)?;
    let hidden_ids: std::collections::HashSet<String> = super::hidden_rule_ids(state)?
        .into_iter()
        .map(|id| id.to_lowercase())
        .collect();

    let plan = state.catalog.find_similar_apps(
        &crate::github::catalog_service::SimilarAppSeed {
            clean_id: &clean_id,
            name,
            owner,
            category,
            description,
            description_en,
        },
        &hidden_ids,
        limit,
    );

    let jobs = if let Ok(db) = state.db() {
        let pendings: Vec<crate::icons::PendingIcon> = plan
            .items
            .iter()
            .map(|entry| {
                crate::icons::PendingIcon::confirmed(
                    &entry.app.core.id,
                    &entry.app.core.owner,
                    &entry.app.core.repo,
                )
            })
            .collect();
        crate::icons::plan_pending_icons(&db, &pendings)
    } else {
        Vec::new()
    };

    Ok((plan, jobs))
}

fn finish_similar_apps(
    plan: crate::github::catalog_service::SimilarAppsPlan,
) -> SimilarAppsResponse {
    let items = plan
        .items
        .into_iter()
        .map(|entry| {
            let alternatives = entry.app.core.alternatives.clone();
            SimilarAppItem {
                app: entry.app,
                similarity: entry.similarity,
                reasons: entry.reasons,
                alternatives,
            }
        })
        .collect();

    SimilarAppsResponse {
        target_id: plan.target_id,
        target_alternatives: plan.target_alternatives,
        items,
    }
}

/// `get_similar_apps` 核心同步执行逻辑（拆出供单测直测；磁盘图标校验与路径解析均在 `state.db()` 锁外完成）。
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn get_similar_apps_sync(
    state: &AppState,
    app_id: &str,
    name: Option<&str>,
    owner: Option<&str>,
    category: Option<&str>,
    description: Option<&str>,
    description_en: Option<&str>,
    limit: Option<usize>,
) -> crate::AppResult<SimilarAppsResponse> {
    let (mut plan, jobs) = plan_similar_apps(
        state,
        app_id,
        name,
        owner,
        category,
        description,
        description_en,
        limit,
    )?;

    if !jobs.is_empty() {
        let icons_dir = state.icons_dir();
        let (icons, heals) = crate::icons::materialize_icons(&icons_dir, &jobs);
        if !heals.is_empty() {
            if let Ok(db) = state.db() {
                crate::icons::apply_icon_cache_heals(&db, &heals);
            }
        }
        crate::icons::patch_core_icons(plan.items.iter_mut().map(|e| Some(&mut e.app.core)), icons);
    }

    Ok(finish_similar_apps(plan))
}

/// 详情页「相似开源项目」推荐（零网络复用 `CatalogDerived` 词袋 IDF 与 `seed_similarity_with_idf`）。
/// DB 规划与磁盘确认图标读取完全解耦，图标读取卸载至阻塞线程池。
#[allow(clippy::too_many_arguments)]
pub async fn get_similar_apps(
    state: &AppState,
    app_id: String,
    name: Option<String>,
    owner: Option<String>,
    category: Option<String>,
    description: Option<String>,
    description_en: Option<String>,
    limit: Option<usize>,
) -> crate::AppResult<SimilarAppsResponse> {
    let (mut plan, jobs) = plan_similar_apps(
        state,
        &app_id,
        name.as_deref(),
        owner.as_deref(),
        category.as_deref(),
        description.as_deref(),
        description_en.as_deref(),
        limit,
    )?;

    if !jobs.is_empty() {
        crate::icons::resolve_and_patch_icons(
            state,
            jobs,
            plan.items.iter_mut().map(|e| Some(&mut e.app.core)),
        )
        .await;
    }

    Ok(finish_similar_apps(plan))
}

#[cfg(test)]
mod catalog_platform_tests {
    use crate::models::ReleaseAsset;
    use crate::release_assets::{platforms_from_assets_with_gate, SizeGate};

    fn asset(name: &str) -> ReleaseAsset {
        ReleaseAsset {
            upstream_id: None,
            name: name.to_string(),
            download_url: String::new(),
            // is_valid 过滤要求超过最小体积门禁（默认 500KB）：默认给足体积，仅占位/签名类用例显式覆写。
            size_bytes: 20_000_000,
            sha256: None,
            os: String::new(),
            arch: String::new(),
            kind: String::new(),
            recommended: false,
            actions: None,
        }
    }

    #[test]
    fn linux_only_release_must_not_be_labeled_windows() {
        let assets = vec![asset("app-1.0_amd64.deb"), asset("app-1.0.AppImage")];
        let plats = platforms_from_assets_with_gate(&assets, SizeGate::Strict);
        assert_eq!(plats, vec!["linux".to_string()]);
    }

    #[test]
    fn android_containing_release_derives_android_without_windows_fallback() {
        let assets = vec![
            asset("app-arm64-v8a-release.apk"),
            asset("app-armeabi-v7a-release.apk"),
        ];
        let plats = platforms_from_assets_with_gate(&assets, SizeGate::Strict);
        assert_eq!(plats, vec!["android".to_string()]);
    }

    #[test]
    fn unknown_only_assets_yield_explicit_empty_vec() {
        let assets = vec![asset("checksums.txt"), asset("README.md")];
        let plats = platforms_from_assets_with_gate(&assets, SizeGate::Strict);
        assert!(plats.is_empty());
    }

    #[test]
    fn empty_assets_yield_explicit_empty_vec() {
        let plats = platforms_from_assets_with_gate(&[], SizeGate::Strict);
        assert!(plats.is_empty());
    }
}

#[cfg(test)]
mod repo_card_hydration_tests {
    use super::*;
    use crate::db::{Database, RepoCardUpsert};
    use crate::models::AppCore;

    fn test_state() -> AppState {
        AppState::test_with(
            Database::open_in_memory().unwrap(),
            crate::github::CatalogService::new_empty(),
        )
    }

    pub(super) fn card(id: &str, platforms: &[&str], confirmed_other: bool) -> RepoCardUpsert {
        let (owner, repo) = id.split_once('/').unwrap();
        RepoCardUpsert {
            summary: AppSummary {
                core: AppCore {
                    id: id.to_string(),
                    name: repo.to_string(),
                    description_en: None,
                    owner: owner.to_string(),
                    repo: repo.to_string(),
                    icon: "https://avatars.githubusercontent.com/u/9".to_string(),
                    icon_bg: String::new(),
                    description: "Real tool".to_string(),
                    stars: 42,
                    forks: 1,
                    license: "MIT".to_string(),
                    latest_version: "v1.0.0".to_string(),
                    category: "external".to_string(),
                    category_name: "跨平台开源".to_string(),
                    is_verified: false,
                    forge: Some("github".to_string()),
                    forge_host: Some("github.com".to_string()),
                    homepage: None,
                    platforms: platforms.iter().map(|p| p.to_string()).collect(),
                    is_cataloged: Some(false),
                    source: None,
                    status: None,
                    added_at: None,
                    released_at: None,
                    alternatives: Vec::new(),
                },
            },
            confirmed_other,
            is_private: Some(false),
        }
    }

    pub(super) fn curated(id: &str) -> crate::github::CatalogItem {
        crate::github::CatalogItem {
            release_repo: None,
            name: "精选".to_string(),
            icon: "https://official.example/logo.png".to_string(),
            description: "精选简介".to_string(),
            default_version: "v9".to_string(),
            stars: 1,
            forks: 1,
            is_verified: true,
            platforms: vec!["windows".to_string()],
            ..crate::services::tests::sample_item(id)
        }
    }

    #[test]
    fn similar_apps_response_serializes_without_empty_alternatives() {
        let resp = SimilarAppsResponse {
            target_id: "o/r".to_string(),
            target_alternatives: Vec::new(),
            items: vec![SimilarAppItem {
                app: card("o/peer", &["windows"], false).summary,
                similarity: 0.72,
                reasons: vec![crate::recommend::Reason::Category {
                    category: "dev".to_string(),
                }],
                alternatives: Vec::new(),
            }],
        };
        let val = serde_json::to_value(&resp).unwrap();
        assert_eq!(val["target_id"], "o/r");
        assert!(val.get("target_alternatives").is_none());
        assert!(val["items"][0].get("alternatives").is_none());
        assert_eq!(val["items"][0]["reasons"][0]["kind"], "category");
    }

    #[test]
    fn get_similar_apps_sync_covers_curated_external_hidden_and_empty() {
        let state = test_state();
        let mut rustdesk = curated("rustdesk/rustdesk");
        rustdesk.name = "RustDesk".to_string();
        rustdesk.category = "system".to_string();
        rustdesk.description = "远程桌面控制工具 remote desktop control".to_string();
        rustdesk.stars = 50_000;

        let mut peer_same_owner = curated("rustdesk/rustdesk-server");
        peer_same_owner.name = "RustDesk Server".to_string();
        peer_same_owner.category = "system".to_string();
        peer_same_owner.description = "远程桌面自建中继服务 remote desktop relay".to_string();
        peer_same_owner.stars = 4_000;

        let mut hidden_peer = curated("acme/hidden-remote");
        hidden_peer.name = "Hidden Remote".to_string();
        hidden_peer.category = "system".to_string();
        hidden_peer.description = "远程桌面控制工具 remote desktop control".to_string();
        hidden_peer.stars = 10_000;

        let mut unrelated = curated("other/music-box");
        unrelated.name = "Music Box".to_string();
        unrelated.category = "media".to_string();
        unrelated.description = "无损音频播放器 lossless audio player".to_string();
        unrelated.stars = 2_000;

        state
            .catalog
            .update_items(vec![rustdesk, peer_same_owner, hidden_peer, unrelated]);
        state
            .db()
            .unwrap()
            .set_hidden_status("acme/hidden-remote", true)
            .unwrap();

        // 1. 已收录 seed：排除自身与隐藏条目，并产出 Reason::Owner / target_alternatives
        let curated_res = get_similar_apps_sync(
            &state,
            "RustDesk/RustDesk",
            None,
            None,
            None,
            None,
            None,
            Some(4),
        )
        .unwrap();
        assert_eq!(curated_res.target_id, "rustdesk/rustdesk");
        assert!(curated_res
            .target_alternatives
            .iter()
            .any(|a| a == "TeamViewer"));
        let ids: Vec<&str> = curated_res
            .items
            .iter()
            .map(|e| e.app.core.id.as_str())
            .collect();
        assert_eq!(ids, vec!["rustdesk/rustdesk-server"]);
        assert!(curated_res.items[0]
            .reasons
            .iter()
            .any(|r| matches!(r, crate::recommend::Reason::Owner { .. })));

        // 2. 未收录动态 seed：利用入参元数据匹配同赛道目录项
        let ext_res = get_similar_apps_sync(
            &state,
            "moonlight-stream/moonlight-qt",
            Some("Moonlight"),
            Some("moonlight-stream"),
            Some("system"),
            Some("远程桌面串流控制 remote desktop streaming"),
            None,
            Some(4),
        )
        .unwrap();
        assert_eq!(ext_res.target_id, "moonlight-stream/moonlight-qt");
        assert!(ext_res.target_alternatives.iter().any(|a| a == "Parsec"));
        assert!(ext_res
            .items
            .iter()
            .any(|e| e.app.core.id == "rustdesk/rustdesk"));

        // 3. 零结果边界
        let empty_res = get_similar_apps_sync(
            &state,
            "unknown/isolated",
            Some("Isolated"),
            Some("unknown"),
            Some("games"),
            Some("completely disjoint domain token"),
            None,
            Some(4),
        )
        .unwrap();
        assert!(empty_res.items.is_empty());
    }

    #[test]
    fn similar_apps_icon_materialization_runs_outside_db_lock() {
        let state = test_state();
        let mut seed = curated("rustdesk/rustdesk");
        seed.name = "RustDesk".to_string();
        seed.category = "system".to_string();
        seed.description = "远程桌面控制工具 remote desktop control".to_string();

        let mut peer = curated("rustdesk/rustdesk-server");
        peer.name = "RustDesk Server".to_string();
        peer.category = "system".to_string();
        peer.description = "远程桌面自建中继服务 remote desktop relay".to_string();
        state.catalog.update_items(vec![seed, peer]);

        let dir = tempfile::tempdir().unwrap();
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR";
        std::fs::write(dir.path().join("peer.png"), png).unwrap();
        let mut cycle =
            crate::db::AppIconCycle::new("rustdesk/rustdesk-server", "rustdesk", "rustdesk-server");
        cycle.level = 3;
        cycle.l3_url = "https://example.com/peer.png".to_string();
        cycle.selected_url = cycle.l3_url.clone();
        cycle.cache_file = "peer.png".to_string();
        cycle.updated_at = crate::now_secs();
        state.db().unwrap().upsert_icon_cycle(&cycle).unwrap();

        let (mut plan, jobs) = plan_similar_apps(
            &state,
            "rustdesk/rustdesk",
            None,
            None,
            None,
            None,
            None,
            Some(4),
        )
        .unwrap();
        assert_eq!(plan.items.len(), 1);
        assert_eq!(jobs.len(), 1);

        // 证明规划完成后 state.db 锁已释放，磁盘读与路径解析在锁外执行。
        let _held_elsewhere = state
            .db
            .try_lock()
            .expect("plan_similar_apps must release state.db lock before disk I/O");
        let (icons, _heals) = crate::icons::materialize_icons(dir.path(), &jobs);
        crate::icons::patch_core_icons(plan.items.iter_mut().map(|e| Some(&mut e.app.core)), icons);
        let res = finish_similar_apps(plan);
        let icon_path = std::path::Path::new(&res.items[0].app.core.icon);
        assert!(icon_path.is_file());
        assert_eq!(icon_path, dir.path().join("peer.png"));
    }
}

#[cfg(test)]
mod confirmed_icon_tests {
    use super::ConfirmedIcon;

    #[test]
    fn confirmed_icon_distinguishes_local_cache_path_from_remote_url() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("abc.png").to_string_lossy().into_owned();
        assert_eq!(
            ConfirmedIcon::classify(dir.path(), local.clone()),
            ConfirmedIcon::LocalPath(std::path::PathBuf::from(local))
        );
        let remote = "https://example.com/icon.png".to_string();
        assert_eq!(
            ConfirmedIcon::classify(dir.path(), remote.clone()),
            ConfirmedIcon::RemoteUrl(remote)
        );
        let json =
            serde_json::to_value(ConfirmedIcon::RemoteUrl("https://x/y.png".into())).unwrap();
        assert_eq!(json["kind"], "remote_url");
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn twenty_distinct_batch_entries_are_bounded_deduped_and_independent() {
        let total = AtomicUsize::new(0);
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let mut input = (0..20)
            .map(|index| format!("example/app-{index}"))
            .collect::<Vec<_>>();
        input.extend([
            "  EXAMPLE/APP-0  ".into(),
            " ".into(),
            "not-a-coordinate".into(),
        ]);
        let capacity = tokio::sync::Semaphore::new(PLATFORM_LITE_CONCURRENCY);
        let rows = platforms_lite_batch_with(prepare_platform_batch(input), &capacity, |id| {
            let (total, active, peak) = (&total, &active, &peak);
            async move {
                total.fetch_add(1, Ordering::SeqCst);
                peak.fetch_max(active.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(if id.ends_with("-0") {
                    15
                } else {
                    3
                }))
                .await;
                active.fetch_sub(1, Ordering::SeqCst);
                if id.ends_with("-7") {
                    return Err(crate::AppError::new("offline fixture"));
                }
                Ok(PlatformsLiteResult {
                    is_private: false,
                    platforms: if id.ends_with("-0") {
                        vec![]
                    } else {
                        vec!["linux".into()]
                    },
                    is_stale: Some(id.ends_with("-4")),
                    id,
                    from_cache: false,
                })
            }
        })
        .await;
        assert_eq!(total.load(Ordering::SeqCst), 20);
        assert_eq!(peak.load(Ordering::SeqCst), 5);
        assert_eq!(rows.len(), 21);
        let wire = serde_json::to_value(&rows).unwrap();
        assert_eq!(wire[0]["outcome"], "confirmed_other");
        assert_eq!(wire[19]["outcome"], "known");
        for i in [4, 7, 20] {
            assert_eq!(rows[i].outcome(), PlatformOutcome::TemporaryOther);
            assert_eq!(wire[i]["outcome"], "temporary_other");
        }
        assert_eq!(rows[0].input_ids, ["example/app-0", "EXAMPLE/APP-0"]);
        assert!(rows[0].result.as_ref().unwrap().platforms.is_empty());
        assert_eq!(rows[4].result.as_ref().unwrap().is_stale, Some(true));
        assert!(rows[7]
            .error
            .as_deref()
            .unwrap()
            .contains("offline fixture"));
        assert_eq!(rows[19].result.as_ref().unwrap().platforms, ["linux"]);
        assert!(rows[20].error.is_some());
        assert!(rows[20].result.is_none());
    }

    #[tokio::test]
    async fn overlapping_batches_share_the_same_five_slots() {
        let capacity = tokio::sync::Semaphore::new(PLATFORM_LITE_CONCURRENCY);
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let (active, peak) = (&active, &peak);
        let resolve = |id| async move {
            peak.fetch_max(active.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(5)).await;
            active.fetch_sub(1, Ordering::SeqCst);
            Ok(PlatformsLiteResult {
                is_private: false,
                id,
                platforms: vec![],
                from_cache: false,
                is_stale: None,
            })
        };
        let inputs =
            |owner| prepare_platform_batch((0..10).map(|i| format!("{owner}/app-{i}")).collect());
        let (first, second) = tokio::join!(
            platforms_lite_batch_with(inputs("first"), &capacity, resolve),
            platforms_lite_batch_with(inputs("second"), &capacity, resolve),
        );
        assert_eq!(first.len() + second.len(), 20);
        assert_eq!(peak.load(Ordering::SeqCst), 5);
    }

    #[tokio::test]
    async fn batch_rejects_results_after_logout_and_login_with_the_same_token() {
        use std::sync::Arc;
        use yezi_net::signals::RuntimeSignals;
        let signals = RuntimeSignals::with_hub(Arc::new(yezi_net::events::EventHub::default()));
        let capacity = tokio::sync::Semaphore::new(1);
        signals.replace_oauth_session(Some("synthetic-only"));
        let fixture = |id: String| async move {
            Ok(PlatformsLiteResult {
                is_private: false,
                id,
                platforms: vec!["linux".into()],
                from_cache: true,
                is_stale: None,
            })
        };
        let old = platforms_lite_batch_in_session(
            prepare_platform_batch(vec!["fixture/first".into(), "fixture/second".into()]),
            &capacity,
            &signals,
            signals.auth_generation(),
            |id| {
                if id == "fixture/second" {
                    signals.replace_oauth_session(None);
                    signals.replace_oauth_session(Some("synthetic-only"));
                }
                fixture(id)
            },
        )
        .await;
        assert!(old.iter().all(|item| item.result.is_none()
            && item.error.as_deref() == Some(PLATFORM_BATCH_ACCOUNT_CHANGED)));
        assert!(old
            .iter()
            .all(|item| item.outcome() == PlatformOutcome::TemporaryOther));
        let fresh = platforms_lite_batch_in_session(
            prepare_platform_batch(vec!["fixture/first".into()]),
            &capacity,
            &signals,
            signals.auth_generation(),
            fixture,
        )
        .await;
        assert_eq!(fresh[0].result.as_ref().unwrap().platforms, ["linux"]);
    }

    mod grouped {
        use super::super::*;
        use crate::test_support::{serve_concurrent, Reply, TestServer};
        use serde_json::{json, Value};

        fn mock_state(token: Option<&str>) -> (tempfile::TempDir, AppState) {
            let temp = tempfile::tempdir().unwrap();
            let state = AppState::test_with_dir(
                crate::db::Database::open_in_memory().unwrap(),
                crate::github::CatalogService::new_empty(),
                temp.path().into(),
            );
            state.signals.replace_oauth_session(token);
            *state.github_token.lock().unwrap() = token.map(str::to_string);
            (temp, state)
        }

        /// GraphQL：`lib-*` 没有发布，`huge` 的清单不完整，含 `down` 的一组返回 502，其余为 Windows 应用。
        /// REST：任意仓库的最新发布都是 macOS 应用。
        async fn github(on_query: impl Fn() + Send + Sync + 'static) -> TestServer {
            serve_concurrent(move |raw| {
                let reply = if raw.starts_with("POST /graphql ") {
                    on_query();
                    let sent: Value =
                        serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
                    let vars = sent["variables"].as_object().unwrap();
                    let names: Vec<_> = (0..vars.len() / 2)
                        .map(|i| vars[&format!("n{i}")].as_str().unwrap())
                        .collect();
                    if names.contains(&"down") {
                        Reply::status("502 Bad Gateway")
                    } else {
                        let rows: serde_json::Map<String, Value> = names
                            .iter()
                            .enumerate()
                            .map(|(i, name)| {
                                let release = (!name.starts_with("lib-")).then(|| {
                                    json!({"tagName": "v7", "releaseAssets": {
                                        "pageInfo": {"hasNextPage": *name == "huge"},
                                        "nodes": [{"name": "tool-setup.exe", "size": 9_000_000}]}})
                                });
                                (format!("r{i}"), json!({"isPrivate":false,"visibility":"PUBLIC","latestRelease": release}))
                            })
                            .collect();
                        Reply::ok(json!({ "data": rows }).to_string())
                    }
                } else {
                    let body = json!({"tag_name": "v7", "assets": [{"name": "Tool.dmg",
                        "size": 9_000_000, "browser_download_url": "https://acme.test/Tool.dmg"}]});
                    Reply::ok(body.to_string()).header("ETag", "\"rest\"")
                };
                async move { reply }
            })
            .await
        }

        /// `(GraphQL 请求数, REST 请求数)`。
        fn traffic(srv: &TestServer) -> (usize, usize) {
            let requests = srv.requests();
            let graphql = requests
                .iter()
                .filter(|raw| raw.starts_with("POST /graphql "))
                .count();
            (graphql, requests.len() - graphql)
        }

        async fn lookup(
            state: &AppState,
            srv: &TestServer,
            ids: &[String],
            force: bool,
        ) -> Vec<PlatformLiteBatchItem> {
            let sources = DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            };
            platforms_lite_batch_from(state, sources, ids.to_vec(), force).await
        }

        fn platforms(rows: &[PlatformLiteBatchItem]) -> Vec<String> {
            rows.iter()
                .map(|row| match &row.result {
                    Some(result) => format!("{:?}", result.platforms),
                    None => "error".to_string(),
                })
                .collect()
        }

        fn ids(names: &[&str]) -> Vec<String> {
            names.iter().map(|name| format!("Acme/{name}")).collect()
        }

        #[tokio::test]
        async fn split_platform_batch_cannot_publish_after_first_catalog_mapping() {
            let (_temp, state) = mock_state(Some("fixture"));
            let state = std::sync::Arc::new(state);
            let writer = state.clone();
            let srv = github(move || {
                let mut item = crate::services::tests::sample_item("acme/tool");
                item.release_repo = Some("org/builds".into());
                writer
                    .catalog
                    .apply_remote_manifest(&writer.db().unwrap(), &[item], None)
                    .unwrap();
            })
            .await;
            let rows = lookup(&state, &srv, &ids(&["tool"]), true).await;
            assert!(rows[0].result.is_none());
            let db = state.db().unwrap();
            assert_eq!(db.release_source("acme/tool").unwrap(), "org/builds");
            assert!(db.release_evidence("acme/tool").unwrap().is_none());
        }

        #[tokio::test]
        async fn platform_batch_switch_after_dequeue_cannot_send_or_write_with_new_account() {
            let (_temp, state) = mock_state(Some("synthetic-a"));
            let srv = github(|| {}).await;
            let sources = DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            };
            let page = vec!["acme/huge".to_owned()];
            let generation = state.signals.auth_generation();
            let batch = state
                .scope(detail_service::resolve_platforms_lite_batch(
                    &state,
                    sources,
                    &page,
                    true,
                    yezi_catalog::RequestCredential::github(&state).unwrap(),
                ))
                .await
                .unwrap();
            assert_eq!(traffic(&srv), (1, 0));

            // 模拟出队校验通过后、读取发布缓存前，切号线程先取得数据库锁。
            let rows = platforms_lite_batch_in_session(
                prepare_platform_batch(page),
                &state.catalog.context.repo_slots,
                &state.signals,
                generation,
                |id| {
                    let _db = state.db().unwrap();
                    *state.github_token.lock().unwrap() = Some("synthetic-b".into());
                    state.signals.replace_oauth_session(Some("synthetic-b"));
                    let (state, batch) = (&state, &batch);
                    async move { state.scope(batch.resolve(state, sources, &id, true)).await }
                },
            )
            .await;
            assert!(rows[0].result.is_none() && rows[0].error.is_some());
            let stored = state
                .db()
                .unwrap()
                .get_repo_card_platform_state("acme/huge")
                .unwrap();
            assert_eq!((traffic(&srv), stored.is_some()), ((1, 0), false));
        }

        #[tokio::test]
        async fn signed_in_page_of_twenty_costs_two_requests_and_is_remembered() {
            let srv = github(|| {}).await;
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            let page: Vec<String> = (0..20)
                .map(|i| format!("acme/{}-{i}", if i % 2 == 0 { "app" } else { "lib" }))
                .collect();
            let expected: Vec<_> = (0..20)
                .map(|i| if i % 2 == 0 { "[\"windows\"]" } else { "[]" })
                .collect();

            let rows = lookup(&state, &srv, &page, false).await;
            assert_eq!(platforms(&rows), expected);
            assert!(rows
                .iter()
                .all(|row| row.result.as_ref().unwrap().is_stale.is_none()));
            assert_eq!(traffic(&srv), (2, 0));

            // 12 小时内再查同一页不联网，没有发布的仓库也一样。
            assert_eq!(
                platforms(&lookup(&state, &srv, &page, false).await),
                expected
            );
            assert_eq!(traffic(&srv), (2, 0));

            // 强制刷新仍是合并查询。
            assert_eq!(
                platforms(&lookup(&state, &srv, &page, true).await),
                expected
            );
            assert_eq!(traffic(&srv), (4, 0));
        }

        #[tokio::test]
        async fn platform_group_sizes_balance_the_last_wave_without_extra_calls() {
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            let srv = github(|| {}).await;
            for (len, expected) in [(11, vec![5, 6]), (22, vec![7, 7, 8]), (60, vec![10; 6])] {
                let page = (0..len).map(|i| format!("org/app-{i}")).collect::<Vec<_>>();
                let start = srv.hits();
                let rows = lookup(&state, &srv, &page, true).await;
                assert_eq!(rows.len(), page.len());
                assert!(rows
                    .iter()
                    .zip(&page)
                    .all(|(r, id)| &r.id == id && r.result.is_some()));
                let mut sizes = srv.requests()[start..]
                    .iter()
                    .map(|raw| {
                        let body: Value =
                            serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
                        body["variables"].as_object().unwrap().len() / 2
                    })
                    .collect::<Vec<_>>();
                sizes.sort_unstable();
                assert_eq!(sizes, expected);
            }
        }

        #[tokio::test]
        async fn equivalent_platform_batches_share_requests_and_capacity() {
            use std::sync::{
                atomic::{AtomicUsize, Ordering},
                Arc,
            };
            let active = Arc::new(AtomicUsize::new(0));
            let peak = Arc::new(AtomicUsize::new(0));
            let srv =
                serve_concurrent({
                    let peak = peak.clone();
                    move |_| {
                        let (active, peak) = (active.clone(), peak.clone());
                        async move {
                            peak.fetch_max(
                                active.fetch_add(1, Ordering::SeqCst) + 1,
                                Ordering::SeqCst,
                            );
                            tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                            active.fetch_sub(1, Ordering::SeqCst);
                            let data = (0..10).map(|i| (format!("r{i}"),json!({
                            "isPrivate":false,"visibility":"PUBLIC","latestRelease":null
                        }))).collect::<serde_json::Map<_,_>>();
                            Reply::ok(json!({"data":data}).to_string())
                        }
                    }
                })
                .await;
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            let ids = (0..60).map(|i| format!("org/tool{i}")).collect::<Vec<_>>();
            let (a, b) = tokio::join!(
                lookup(&state, &srv, &ids, true),
                lookup(&state, &srv, &ids, true)
            );
            assert_eq!((a.len(), b.len()), (60, 60));
            assert_eq!(traffic(&srv), (6, 0));
            assert!(peak.load(Ordering::SeqCst) <= PLATFORM_LITE_CONCURRENCY);
            assert_eq!(platforms(&a), platforms(&b));
            lookup(&state, &srv, &ids, true).await;
            assert_eq!(traffic(&srv), (12, 0), "finished requests are not cached");
        }

        #[tokio::test]
        async fn platform_flights_share_fallback_but_preserve_aliases_and_refresh_mode() {
            let srv = github(|| {}).await;
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            let a = ids(&["huge", "one"]);
            let b = vec![
                "acme/HUGE".into(),
                "bad-coordinate".into(),
                "acme/huge".into(),
                "acme/one".into(),
            ];
            let (first, second) = tokio::join!(
                lookup(&state, &srv, &a, true),
                lookup(&state, &srv, &b, true)
            );
            assert_eq!(traffic(&srv), (1, 1));
            assert_eq!(platforms(&first), ["[\"macos\"]", "[\"windows\"]"]);
            assert_eq!(
                platforms(&second),
                ["[\"macos\"]", "error", "[\"windows\"]"]
            );
            assert_eq!(first[0].input_ids, ["Acme/huge"]);
            assert_eq!(second[0].input_ids, ["acme/HUGE", "acme/huge"]);
            let page = ids(&["different"]);
            tokio::join!(
                lookup(&state, &srv, &page, false),
                lookup(&state, &srv, &page, true)
            );
            assert_eq!(traffic(&srv), (3, 1));
        }

        #[tokio::test]
        async fn platform_flights_survive_leader_cancellation_and_reject_old_sessions() {
            let srv = github(|| {}).await;
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            let page = ids(&["one"]);
            let busy = state
                .catalog
                .context
                .repo_slots
                .acquire_many(PLATFORM_LITE_CONCURRENCY as u32)
                .await
                .unwrap();
            let mut leader = Box::pin(lookup(&state, &srv, &page, true));
            let mut follower = Box::pin(lookup(&state, &srv, &page, true));
            assert!(futures_util::poll!(&mut leader).is_pending());
            assert!(futures_util::poll!(&mut follower).is_pending());
            drop(leader);
            drop(busy);
            let rows = tokio::time::timeout(std::time::Duration::from_secs(3), follower)
                .await
                .unwrap();
            assert_eq!(platforms(&rows), ["[\"windows\"]"]);
            assert_eq!(traffic(&srv), (1, 0));

            let busy = state
                .catalog
                .context
                .repo_slots
                .acquire_many(PLATFORM_LITE_CONCURRENCY as u32)
                .await
                .unwrap();
            let mut owner = Box::pin(lookup(&state, &srv, &page, true));
            let mut old = Box::pin(lookup(&state, &srv, &page, true));
            assert!(futures_util::poll!(&mut owner).is_pending());
            assert!(futures_util::poll!(&mut old).is_pending());
            state.signals.replace_oauth_session(Some("synthetic-lite"));
            drop(owner);
            drop(busy);
            let (fresh, old) = tokio::join!(lookup(&state, &srv, &page, true), old);
            assert_eq!(
                old[0].error.as_deref(),
                Some(PLATFORM_BATCH_ACCOUNT_CHANGED)
            );
            assert_eq!(platforms(&fresh), ["[\"windows\"]"]);
            assert_eq!(traffic(&srv), (2, 0));
        }

        #[tokio::test]
        async fn anonymous_uses_rest_and_one_remaining_signed_in_target_uses_graphql() {
            let srv = github(|| {}).await;
            let (_temp, state) = mock_state(None);
            let rows = lookup(&state, &srv, &ids(&["one", "two"]), false).await;
            assert_eq!(platforms(&rows), ["[\"macos\"]"; 2]);
            assert_eq!(traffic(&srv), (0, 2));

            // 第二页只剩一个没查过的仓库。
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            lookup(&state, &srv, &ids(&["one", "two"]), false).await;
            assert_eq!(traffic(&srv), (1, 2));
            lookup(&state, &srv, &ids(&["one", "two", "three"]), false).await;
            assert_eq!(traffic(&srv), (2, 2));
        }

        #[tokio::test]
        async fn confirmed_withdrawal_replaces_the_previous_platform_on_the_next_read() {
            let srv = github(|| {}).await;
            let (_temp, state) = mock_state(Some("synthetic"));
            state
                .db()
                .unwrap()
                .patch_repo_card_platforms(
                    "acme/lib-one",
                    "acme",
                    "lib-one",
                    &["windows".into()],
                    Some("v1"),
                    false,
                )
                .unwrap();
            let page = ids(&["lib-one"]);
            assert_eq!(platforms(&lookup(&state, &srv, &page, true).await), ["[]"]);
            assert_eq!(platforms(&lookup(&state, &srv, &page, false).await), ["[]"]);
            assert_eq!(traffic(&srv), (1, 0));
        }

        #[tokio::test]
        async fn platform_batch_stops_queued_groups_and_rest_on_auth_or_limit() {
            let failures: [fn() -> Reply; 7] = [
                || Reply::ok("{").header("X-RateLimit-Remaining", "0"),
                || Reply::status("429 Too Many Requests"),
                || Reply::status("401 Unauthorized"),
                || Reply::status("403 Forbidden").header("Retry-After", "60"),
                || Reply::ok(r#"{"errors":[{"type":"RATE_LIMITED"}]}"#),
                || Reply::ok(r#"{"errors":[{"type":"FORBIDDEN"}]}"#),
                || Reply::ok(r#"{"errors":[{"type":"INSUFFICIENT_SCOPES"}]}"#),
            ];
            for failure in failures {
                let (_temp, state) = mock_state(Some("synthetic-lite"));
                let srv = serve_concurrent(move |raw| async move {
                    if raw.starts_with("POST /graphql ") {
                        failure()
                    } else {
                        Reply::status("404 Not Found")
                    }
                })
                .await;
                let _busy = state
                    .catalog
                    .context
                    .repo_slots
                    .acquire_many((PLATFORM_LITE_CONCURRENCY - 1) as u32)
                    .await
                    .unwrap();
                let mut local = super::super::repo_card_hydration_tests::curated("acme/collected");
                local.platforms.clear();
                state.catalog.set_collected_items(vec![local]);
                let mut page = (0..20)
                    .map(|i| format!("acme/tool-{i}"))
                    .collect::<Vec<_>>();
                page.push("acme/collected".into());
                let rows = lookup(&state, &srv, &page, false).await;
                assert_eq!(traffic(&srv), (1, 0));
                assert_eq!(rows.len(), page.len());
                assert!(rows
                    .iter()
                    .all(|row| row.error.is_some() && row.result.is_none()));
                assert!(state
                    .db()
                    .unwrap()
                    .get_repo_card_platform_state(&page[0])
                    .unwrap()
                    .is_none());
            }
        }

        #[tokio::test]
        async fn platform_batch_keeps_valid_aliases_when_quota_runs_out() {
            for in_body in [true, false] {
                let (_temp, state) = mock_state(Some("synthetic-lite"));
                let srv = serve_concurrent(move |_| async move {
                    let mut body = json!({"data":{
                        "r0":{"isPrivate":false,"visibility":"PUBLIC","latestRelease":null},
                        "r1":{"isPrivate":false,"visibility":"PUBLIC","latestRelease":{
                            "tagName":"v7","releaseAssets":{"pageInfo":{"hasNextPage":true},"nodes":[]}
                        }}
                    }});
                    if in_body {
                        body["errors"] = json!([{"type":"RATE_LIMITED","path":["r2"]}]);
                        Reply::ok(body.to_string())
                    } else {
                        Reply::ok(body.to_string()).header("X-RateLimit-Remaining", "0")
                    }
                }).await;
                let page = ids(&["lib", "huge", "lost"]);
                let rows = lookup(&state, &srv, &page, false).await;
                assert_eq!(traffic(&srv), (1, 0));
                assert_eq!(platforms(&rows), ["[]", "error", "error"]);
                let db = state.db().unwrap();
                assert!(
                    db.get_repo_card_platform_state("acme/lib")
                        .unwrap()
                        .unwrap()
                        .confirmed_other
                );
                for id in ["acme/huge", "acme/lost"] {
                    assert!(db.get_repo_card_platform_state(id).unwrap().is_none());
                }
            }
        }

        #[tokio::test]
        async fn platform_batch_graphql_cooldown_covers_payload_errors_and_primary_reset() {
            for case in [
                "secondary",
                "primary",
                "forbidden",
                "no-header",
                "last-point",
                "invalid-json",
            ] {
                let (_temp, state) = mock_state(Some("synthetic-lite"));
                let srv = serve_concurrent(move |_| async move {
                    let mut body = json!({"data":{"r0":{"isPrivate":false,"visibility":"PUBLIC","latestRelease":null}}});
                    if case != "last-point" {
                        body["errors"] = json!([{"type":"RATE_LIMITED"}]);
                    }
                    let reply = Reply::ok(body.to_string());
                    match case {
                        "secondary" => reply.header("Retry-After", "60"),
                        "no-header" => reply,
                        _ => {
                            let reply = match case {
                                "forbidden" => Reply::status("403 Forbidden"),
                                "invalid-json" => Reply::ok("{"),
                                _ => reply,
                            };
                            reply.header("X-RateLimit-Remaining", "0")
                                .header("X-RateLimit-Reset", (crate::now_secs() + 60).to_string())
                        }
                    }
                }).await;
                let first = lookup(&state, &srv, &ids(&["lib"]), true).await;
                assert_eq!(
                    first[0].result.is_some(),
                    !matches!(case, "forbidden" | "invalid-json")
                );
                let second = lookup(&state, &srv, &ids(&["other"]), true).await;
                assert_eq!(traffic(&srv), (1, 0), "{case}");
                assert!(second[0].error.is_some());
                tokio::time::pause();
                tokio::time::advance(std::time::Duration::from_secs(61)).await;
                tokio::time::resume();
                lookup(&state, &srv, &ids(&["other"]), true).await;
                assert_eq!(traffic(&srv), (2, 0), "{case} should recover");
            }
        }

        #[tokio::test]
        async fn platform_batch_honors_retry_after_only_in_the_current_session() {
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            let srv = serve_concurrent(|_| async {
                Reply::status("429 Too Many Requests").header("Retry-After", "60")
            })
            .await;
            let page = ids(&["one"]);
            for _ in 0..2 {
                assert_eq!(
                    platforms(&lookup(&state, &srv, &page, true).await),
                    ["error"]
                );
                assert_eq!(traffic(&srv), (1, 0));
            }
            state.signals.replace_oauth_session(Some("synthetic-lite"));
            lookup(&state, &srv, &page, true).await;
            assert_eq!(traffic(&srv), (2, 0));
        }

        #[tokio::test]
        async fn platform_batch_rest_probes_stop_on_auth_or_limit_and_never_retry_outages() {
            for (status, expected) in [
                ("429 Too Many Requests", 1),
                ("403 Forbidden", 1),
                ("401 Unauthorized", 1),
                ("502 Bad Gateway", 2),
            ] {
                let (_temp, state) = mock_state(Some("synthetic-lite"));
                let srv = serve_concurrent(move |raw| async move {
                    if raw.starts_with("POST /graphql ") {
                        if status == "502 Bad Gateway" {
                            return Reply::status(status);
                        }
                        let huge = json!({"isPrivate":false,"visibility":"PUBLIC",
                            "latestRelease":{"tagName":"v1","releaseAssets":{
                                "pageInfo":{"hasNextPage":true},"nodes":[]}}});
                        Reply::ok(
                            json!({"data":{"r0":huge,"r1":huge,"r2":huge,
                            "r3":{"isPrivate":false,"visibility":"PUBLIC","latestRelease":null}}})
                            .to_string(),
                        )
                    } else {
                        Reply::status(status).header("Retry-After", "600")
                    }
                })
                .await;
                let _busy = state
                    .catalog
                    .context
                    .repo_slots
                    .acquire_many((PLATFORM_LITE_CONCURRENCY - 1) as u32)
                    .await
                    .unwrap();
                let rows = lookup(&state, &srv, &ids(&["one", "two", "three", "lib"]), true).await;
                assert_eq!(traffic(&srv), (1, expected), "{status}");
                if status != "502 Bad Gateway" {
                    assert!(rows[3].result.as_ref().unwrap().platforms.is_empty());
                    assert!(rows[1..3]
                        .iter()
                        .all(|r| r.error.is_some() && r.result.is_none()));
                }
            }
        }

        #[tokio::test]
        async fn single_and_batch_share_failure_suppression_and_manual_recovery() {
            let (_temp, state) = mock_state(None);
            let down = serve_concurrent(|_| async { Reply::status("502 Bad Gateway") }).await;
            let srv = github(|| {}).await;
            let single = |base, force| {
                Box::pin(detail_service::resolve_platforms_lite(
                    &state,
                    DetailSources {
                        github_api_base: Some(base),
                        forge: None,
                    },
                    "acme/tool",
                    force,
                ))
            };
            let page = ids(&["tool"]);
            let _ = single(&down.base, false).await;
            assert_eq!(traffic(&down), (0, 1));
            let blocked = lookup(&state, &srv, &page, false).await;
            assert_eq!(blocked[0].outcome(), PlatformOutcome::TemporaryOther);
            assert_eq!(traffic(&srv), (0, 0));
            let failed = lookup(&state, &down, &page, true).await;
            assert_eq!(failed[0].outcome(), PlatformOutcome::TemporaryOther);
            assert!(single(&srv.base, false).await.is_err());
            assert_eq!(traffic(&srv), (0, 0));
            assert!(!single(&srv.base, true).await.unwrap().platforms.is_empty());
            let cached = lookup(&state, &srv, &page, false).await;
            assert_eq!(cached[0].outcome(), PlatformOutcome::Known);
            assert_eq!(traffic(&srv), (0, 1));
        }

        #[tokio::test]
        async fn platform_failure_waits_for_manual_refresh_or_another_session_without_writing_other(
        ) {
            let (_temp, state) = mock_state(Some("synthetic"));
            let attempts = std::sync::atomic::AtomicUsize::new(0);
            let srv = serve_concurrent(move |raw| {
                let post = raw.starts_with("POST /graphql ");
                let first = post && attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0;
                async move {
                    if first || !post {
                        return Reply::status("502 Bad Gateway");
                    }
                    Reply::ok(json!({"data":{"r0":{"isPrivate":false,"visibility":"PUBLIC",
                        "latestRelease":{"tagName":"v1","releaseAssets":{
                            "pageInfo":{"hasNextPage":false},"nodes":[{"name":"setup.exe","size":9000000}]}}}}}).to_string())
                }
            }).await;
            let page = ids(&["one", "two", "three"]);
            let rows = lookup(&state, &srv, &page, false).await;
            assert!(rows[0].result.as_ref().unwrap().is_stale == Some(true));
            assert!(rows[2].error.is_some());
            assert_eq!(traffic(&srv), (1, 2));
            let rows = lookup(&state, &srv, &ids(&["THREE", "one"]), false).await;
            assert_eq!(traffic(&srv), (1, 2));
            assert!(rows.iter().all(|r| r.error.is_some() && r.result.is_none()));
            for id in &page {
                assert!(state
                    .db()
                    .unwrap()
                    .get_repo_card_platform_state(id)
                    .unwrap()
                    .is_none());
            }
            assert_eq!(
                platforms(&lookup(&state, &srv, &ids(&["one"]), true).await),
                [r#"["windows"]"#]
            );
            assert_eq!(
                platforms(&lookup(&state, &srv, &ids(&["one"]), false).await),
                [r#"["windows"]"#]
            );
            assert_eq!(traffic(&srv), (2, 2));
            state.signals.replace_oauth_session(Some("synthetic"));
            assert_eq!(
                platforms(&lookup(&state, &srv, &ids(&["three"]), false).await),
                [r#"["windows"]"#]
            );
            assert_eq!(traffic(&srv), (3, 2));
        }

        #[tokio::test]
        async fn rest_403_stops_only_on_secondary_limit_message() {
            for (message, calls) in [
                ("You have exceeded a secondary rate limit.", 1),
                ("Resource not accessible", 3),
            ] {
                let (_temp, state) = mock_state(None);
                let srv = serve_concurrent(move |_| async move {
                    Reply::status("403 Forbidden")
                        .header("X-RateLimit-Remaining", "42")
                        .body(json!({"message":message}).to_string())
                })
                .await;
                let _busy = state
                    .catalog
                    .context
                    .repo_slots
                    .acquire_many((PLATFORM_LITE_CONCURRENCY - 1) as u32)
                    .await
                    .unwrap();
                lookup(&state, &srv, &ids(&["one", "two"]), true).await;
                lookup(&state, &srv, &ids(&["three"]), true).await;
                assert_eq!(traffic(&srv), (0, calls));
                tokio::time::pause();
                tokio::time::advance(std::time::Duration::from_secs(61)).await;
                tokio::time::resume();
                lookup(&state, &srv, &ids(&["three"]), true).await;
                assert_eq!(traffic(&srv), (0, calls + 1));
            }
        }

        #[tokio::test]
        async fn ambiguous_graphql_probe_404_does_not_confirm_other() {
            let (_temp, state) = mock_state(Some("synthetic"));
            let srv = serve_concurrent(|raw| async move {
                if raw.starts_with("POST ") {
                    return Reply::ok(json!({"data":{"r0":null,"r1":{"isPrivate":false,"visibility":"PUBLIC",
                        "latestRelease":{"tagName":"v1","releaseAssets":{"pageInfo":{"hasNextPage":true},"nodes":[]}}}},
                        "errors":[{"type":"NOT_FOUND","path":["r0"]}]}).to_string());
                }
                Reply::status("404 Not Found")
            }).await;
            let names = ids(&["one", "two"]);
            for id in &names {
                state
                    .db()
                    .unwrap()
                    .upsert_repo_cards_batch(&[super::super::repo_card_hydration_tests::card(
                        id,
                        &[],
                        false,
                    )])
                    .unwrap();
            }
            let rows = lookup(&state, &srv, &names, true).await;
            assert_eq!(traffic(&srv), (1, 2));
            assert!(rows
                .iter()
                .all(|r| r.outcome() == PlatformOutcome::TemporaryOther));
            for id in &names {
                assert!(
                    !state
                        .db()
                        .unwrap()
                        .get_repo_card_platform_state(id)
                        .unwrap()
                        .unwrap()
                        .confirmed_other
                );
            }
        }

        #[tokio::test]
        async fn rest_core_limit_stops_queued_and_new_batches_until_the_later_deadline() {
            for status in [
                "429 Too Many Requests",
                "403 Forbidden",
                "200 OK",
                "304 Not Modified",
            ] {
                let (_temp, state) = mock_state(None);
                let reset = crate::now_secs() + 120;
                let srv = serve_concurrent(move |_| async move {
                    let response = match status {
                        "200 OK" => Reply::ok(r#"{"tag_name":"v1","assets":[]}"#),
                        _ => Reply::status(status),
                    };
                    match status {
                        "429 Too Many Requests" => response.header("Retry-After", "120"),
                        "403 Forbidden" => response
                            .header("Retry-After", "60")
                            .header("X-RateLimit-Remaining", "0")
                            .header("X-RateLimit-Reset", reset.to_string()),
                        _ => response
                            .header("X-RateLimit-Remaining", "0")
                            .header("X-RateLimit-Reset", reset.to_string()),
                    }
                })
                .await;
                let _busy = state
                    .catalog
                    .context
                    .repo_slots
                    .acquire_many((PLATFORM_LITE_CONCURRENCY - 1) as u32)
                    .await
                    .unwrap();
                state
                    .db()
                    .unwrap()
                    .save_etag(
                        "https://api.github.com/repos/acme/one/releases/latest",
                        r#""v1""#,
                        r#"{"tag_name":"v1","assets":[]}"#,
                        1,
                    )
                    .unwrap();
                let rows = lookup(&state, &srv, &ids(&["one", "two"]), true).await;
                assert_eq!(traffic(&srv), (0, 1), "{status}");
                assert!(rows[1].error.is_some());
                if status.starts_with('2') || status.starts_with('3') {
                    assert_eq!(rows[0].result.as_ref().unwrap().is_stale, None);
                }
                tokio::time::pause();
                tokio::time::advance(std::time::Duration::from_secs(65)).await;
                tokio::time::resume();
                let blocked = lookup(&state, &srv, &ids(&["three"]), true).await;
                assert_eq!(traffic(&srv), (0, 1), "{status} must pause other batches");
                assert!(blocked[0].error.is_some());
                tokio::time::pause();
                tokio::time::advance(std::time::Duration::from_secs(125)).await;
                tokio::time::resume();
                lookup(&state, &srv, &ids(&["three"]), false).await;
                assert_eq!(traffic(&srv), (0, 1), "no automatic retry after cooldown");
                lookup(&state, &srv, &ids(&["three"]), true).await;
                assert_eq!(traffic(&srv), (0, 2));
                state.signals.replace_oauth_session(None);
                lookup(&state, &srv, &ids(&["four"]), true).await;
                assert_eq!(
                    traffic(&srv),
                    (0, 3),
                    "new session must not inherit cooldown"
                );
            }
        }

        #[tokio::test]
        async fn corrupt_release_is_repaired_by_one_unconditional_manual_request() {
            let (_temp, state) = mock_state(None);
            let url = "https://api.github.com/repos/acme/tool/releases/latest";
            state
                .db()
                .unwrap()
                .save_etag(url, r#""bad""#, "{", 1)
                .unwrap();
            let page = ids(&["tool"]);
            let down = serve_concurrent(|_| async { Reply::status("502 Bad Gateway") }).await;
            lookup(&state, &down, &page, false).await;
            let srv = github(|| {}).await;
            lookup(&state, &srv, &page, false).await;
            assert_eq!(traffic(&srv), (0, 0));
            let rows = lookup(&state, &srv, &page, true).await;
            assert!(!rows[0].result.as_ref().unwrap().platforms.is_empty());
            assert_eq!(traffic(&srv), (0, 1));
            assert!(!srv.requests()[0]
                .to_ascii_lowercase()
                .contains("if-none-match:"));
            let (tag, body) = state
                .db()
                .unwrap()
                .get_etag_and_payload(url)
                .unwrap()
                .unwrap();
            assert_eq!(tag, r#""rest""#);
            assert!(body.contains("Tool.dmg"));
            lookup(&state, &srv, &page, true).await;
            assert!(srv.requests()[1]
                .to_ascii_lowercase()
                .contains("if-none-match:"));
        }

        #[tokio::test]
        async fn failed_rest_with_cached_release_never_confirms_platforms() {
            for status in [
                "502 Bad Gateway",
                "429 Too Many Requests",
                "401 Unauthorized",
            ] {
                for (name, assets) in [
                    ("empty", json!([])),
                    (
                        "old",
                        json!([{"name":"Tool.dmg","size":9_000_000,
                        "browser_download_url":"https://acme.test/Tool.dmg"}]),
                    ),
                ] {
                    let (_temp, state) = mock_state(None);
                    let srv = serve_concurrent(move |_| async move { Reply::status(status) }).await;
                    let page = ids(&[name]);
                    let url = format!("https://api.github.com/repos/acme/{name}/releases/latest");
                    state
                        .db()
                        .unwrap()
                        .save_etag(
                            &url,
                            r#""old""#,
                            &json!({"tag_name":"v1","assets":assets}).to_string(),
                            1,
                        )
                        .unwrap();
                    let rows = lookup(&state, &srv, &page, false).await;
                    assert!(
                        rows[0]
                            .result
                            .as_ref()
                            .is_some_and(|r| r.is_stale == Some(true)),
                        "{status}: {rows:?}"
                    );
                    assert!(state
                        .db()
                        .unwrap()
                        .get_repo_card_platform_state(&page[0])
                        .unwrap()
                        .is_none());
                    lookup(&state, &srv, &page, false).await;
                    assert_eq!(traffic(&srv), (0, 1));
                }
            }
        }

        #[tokio::test]
        async fn platform_batch_bounds_rest_after_group_outages() {
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            let srv = github(|| {}).await;
            let page = (0..20)
                .map(|i| {
                    if i % 10 == 0 {
                        format!("org{i}/down")
                    } else {
                        format!("org{i}/tool")
                    }
                })
                .collect::<Vec<_>>();
            let (rows, other) = tokio::join!(
                lookup(&state, &srv, &page, false),
                lookup(&state, &srv, &page, false)
            );
            assert_eq!(traffic(&srv), (2, 2));
            assert_eq!(platforms(&rows), platforms(&other));
            assert_eq!(platforms(&rows[..2]), ["[\"macos\"]"; 2]);
            assert!(rows[2..]
                .iter()
                .all(|row| row.error.is_some() && row.result.is_none()));
        }

        #[tokio::test]
        async fn repos_without_a_verdict_fall_back_one_by_one() {
            let srv = github(|| {}).await;
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            let rows = lookup(&state, &srv, &ids(&["one", "huge"]), false).await;
            assert_eq!(platforms(&rows), ["[\"windows\"]", "[\"macos\"]"]);
            assert_eq!(traffic(&srv), (1, 1));

            let rows = lookup(&state, &srv, &ids(&["down", "two"]), false).await;
            assert_eq!(platforms(&rows), ["[\"macos\"]"; 2]);
            assert_eq!(traffic(&srv), (2, 3));
            // 明确公开但超出资产页上限的仓库可保留，其余未知可见性按私有处理。
            let db = state.db().unwrap();
            let mut private = db.list_private_repo_card_ids().unwrap();
            private.sort();
            assert_eq!(private, ["acme/down", "acme/two"]);
        }

        #[tokio::test]
        async fn platform_batch_private_other_survives_the_ipc_and_cache_read() {
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            let srv = serve_concurrent(|_| async move {
                Reply::ok(
                    json!({"data":{
                        "r0":{"isPrivate":true,"visibility":"PRIVATE","latestRelease":null},
                        "r1":{"isPrivate":false,"visibility":"PUBLIC","latestRelease":null}
                    }})
                    .to_string(),
                )
            })
            .await;
            let ids = ids(&["secret", "public"]);
            for cached in [false, true] {
                let rows = lookup(&state, &srv, &ids, false).await;
                for (row, private) in rows.iter().zip([true, false]) {
                    let wire = serde_json::to_value(row).unwrap();
                    assert_eq!(wire["outcome"], "confirmed_other");
                    assert_eq!(wire["result"]["is_private"], private);
                    assert_eq!(wire["result"]["from_cache"], cached);
                }
            }
        }

        #[tokio::test]
        async fn review_probe_logout_removes_private_platforms() {
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            let srv = serve_concurrent(|raw| async move {
                let mut row = json!({"latestRelease": {
                    "tagName": "v7", "releaseAssets": {
                        "pageInfo": {"hasNextPage": false},
                        "nodes": [{"name": "tool-setup.exe", "size": 9000000}]
                    }
                }});
                if raw.contains("isPrivate") {
                    row["isPrivate"] = json!(true);
                }
                if raw.contains("visibility") {
                    row["visibility"] = json!("PRIVATE");
                }
                Reply::ok(json!({"data": {"r0": row, "r1": row}}).to_string())
            })
            .await;
            let rows = lookup(&state, &srv, &ids(&["one", "two"]), false).await;
            assert_eq!(platforms(&rows), [r#"["windows"]"#; 2]);
            assert_eq!(
                state
                    .db()
                    .unwrap()
                    .list_private_repo_card_ids()
                    .unwrap()
                    .len(),
                2
            );
            assert!(traffic(&srv).0 > 0);
            let db = state.db().unwrap();
            crate::oauth::revoke_oauth_session(
                &state.catalog.context,
                &db,
                &state.github_token,
                crate::oauth::RevokeReason::ManualLogout,
            )
            .unwrap();
            assert!(db
                .get_repo_card_platform_state("acme/one")
                .unwrap()
                .is_none());
        }

        #[tokio::test]
        async fn private_incomplete_assets_are_purged_after_rest_fallback() {
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            let srv = serve_concurrent(|raw| async move {
                if raw.starts_with("POST /graphql ") {
                    return Reply::ok(
                        json!({"data":{"r0":{"isPrivate":true,"visibility":"PRIVATE",
                        "latestRelease":{"tagName":"v7","releaseAssets":{
                            "pageInfo":{"hasNextPage":true},"nodes":[]
                        }}}}})
                        .to_string(),
                    );
                }
                Reply::ok(
                    json!({"tag_name":"v7","assets":[{
                        "name":"Tool.dmg","size":9000000,
                        "browser_download_url":"https://acme.test/Tool.dmg"
                    }]})
                    .to_string(),
                )
                .header("ETag", r#""rest""#)
            })
            .await;
            let rows = lookup(&state, &srv, &ids(&["one"]), false).await;
            assert_eq!(platforms(&rows), [r#"["macos"]"#]);
            assert_eq!(
                serde_json::to_value(&rows[0]).unwrap()["result"]["is_private"],
                true
            );
            let db = state.db().unwrap();
            crate::oauth::revoke_oauth_session(
                &state.catalog.context,
                &db,
                &state.github_token,
                crate::oauth::RevokeReason::ManualLogout,
            )
            .unwrap();
            assert!(db
                .get_repo_card_platform_state("acme/one")
                .unwrap()
                .is_none());
            assert!(db
                .get_cached_payload("https://api.github.com/repos/acme/one/releases/latest")
                .unwrap()
                .is_none());
        }

        #[tokio::test]
        async fn review_probe_missing_release_is_unknown() {
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            let srv = serve_concurrent(|raw| async move {
                if raw.starts_with("POST /graphql ") {
                    let body = json!({"data": {"r0": {}, "r1": {"latestRelease": null}}});
                    return Reply::ok(body.to_string());
                }
                let release = json!({"tag_name": "v7", "assets": [{
                    "name": "Tool.dmg", "size": 9000000,
                    "browser_download_url": "https://acme.test/Tool.dmg"
                }]});
                Reply::ok(release.to_string()).header("ETag", "\"rest\"")
            })
            .await;
            let rows = lookup(&state, &srv, &ids(&["one", "two"]), false).await;
            assert_eq!(platforms(&rows), ["[\"macos\"]", "[]"]);
        }

        #[tokio::test]
        async fn account_change_during_the_query_drops_and_stores_nothing() {
            let (_temp, state) = mock_state(Some("synthetic-lite"));
            let signals = state.signals.clone();
            let srv = github(move || {
                signals.replace_oauth_session(None);
            })
            .await;
            let rows = lookup(&state, &srv, &ids(&["one", "two"]), false).await;
            assert!(rows.iter().all(|row| row.result.is_none()
                && row.error.as_deref() == Some(PLATFORM_BATCH_ACCOUNT_CHANGED)));
            assert_eq!(traffic(&srv), (1, 0));
            let db = state.db().unwrap();
            assert!(db
                .get_repo_card_platform_state("acme/one")
                .unwrap()
                .is_none());
        }
    }

    #[tokio::test]
    async fn blank_batch_never_hits_the_resolver() {
        let capacity = tokio::sync::Semaphore::new(PLATFORM_LITE_CONCURRENCY);
        let rows = platforms_lite_batch_with(
            prepare_platform_batch(vec![" ".into(), String::new()]),
            &capacity,
            |_| async { panic!("blank entries must not trigger an underlying fetch") },
        )
        .await;
        assert!(rows.is_empty());
    }
}
