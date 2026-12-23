use crate::models::{
    AppDetail, AppSummary, HydratedRepoCard, PlatformsLiteResult, ReadmeVariantsResponse,
};
use crate::repositories::{card_hydrator, detail_service, DetailSources};
use crate::AppState;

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
        crate::installer::managed::project_observed_package_choice(&db, &clean_id, &mut detail)?;
    }
    crate::release_assets::rank::order_projected_assets(
        &mut detail.releases,
        &detail.core.repo,
        host,
    );
    crate::release_assets::rank::project_default_asset(&mut detail.releases, host);
    Ok(detail)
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

pub(crate) const PLATFORM_LITE_CONCURRENCY: usize = 5;

/// Association is in first-input order. Aliases share one resolution and one write-back.
#[derive(Debug, serde::Serialize)]
pub struct PlatformLiteBatchItem {
    pub id: String,
    pub input_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<PlatformsLiteResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub async fn get_platforms_lite_batch(
    state: &AppState,
    ids: Vec<String>,
    force_refresh: bool,
) -> Vec<PlatformLiteBatchItem> {
    platforms_lite_batch_in_session(
        ids,
        &state.platform_lite_slots,
        &state.signals,
        |id| async move {
            state
                .scope(Box::pin(detail_service::resolve_platforms_lite(
                    state,
                    DetailSources::default(),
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
    input: Vec<String>,
    capacity: &tokio::sync::Semaphore,
    signals: &yezi_net::signals::RuntimeSignals,
    resolve: F,
) -> Vec<PlatformLiteBatchItem>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = crate::AppResult<PlatformsLiteResult>>,
{
    let generation = signals.auth_generation();
    let resolve = &resolve;
    let mut results = platforms_lite_batch_with(input, capacity, |id| async move {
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
    input: Vec<String>,
    capacity: &tokio::sync::Semaphore,
    resolve: F,
) -> Vec<PlatformLiteBatchItem>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = crate::AppResult<PlatformsLiteResult>>,
{
    use futures_util::{stream, StreamExt};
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
    let variants = state
        .scope(detail_service::resolve_readme_variants(
            state,
            DetailSources::default(),
            &clean_id,
            force_refresh,
        ))
        .await?;
    Ok(ReadmeVariantsResponse { variants })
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

    fn card(id: &str, platforms: &[&str], confirmed_other: bool) -> RepoCardUpsert {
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

    fn curated(id: &str) -> crate::github::CatalogItem {
        let (owner, repo) = id.split_once('/').unwrap();
        crate::github::CatalogItem {
            id: id.to_string(),
            name: "精选".to_string(),
            owner: owner.to_string(),
            repo: repo.to_string(),
            icon: "https://official.example/logo.png".to_string(),
            icon_bg: String::new(),
            description: "精选简介".to_string(),
            description_en: None,
            category: "dev".to_string(),
            category_name: "开发工具".to_string(),
            aliases: vec![],
            alternatives: Vec::new(),
            default_version: "v9".to_string(),
            added_at: None,
            released_at: None,
            license: "MIT".to_string(),
            stars: 1,
            forks: 1,
            is_verified: true,
            homepage: None,
            platforms: vec!["windows".to_string()],
            identifiers: Default::default(),
            install_dirs: vec![],
            search_subdirs: vec![],
            publishers: vec![],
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
        let rows = platforms_lite_batch_with(input, &capacity, |id| {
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
                id,
                platforms: vec![],
                from_cache: false,
                is_stale: None,
            })
        };
        let inputs = |owner| (0..10).map(|i| format!("{owner}/app-{i}")).collect();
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
                id,
                platforms: vec!["linux".into()],
                from_cache: true,
                is_stale: None,
            })
        };
        let old = platforms_lite_batch_in_session(
            vec!["fixture/first".into(), "fixture/second".into()],
            &capacity,
            &signals,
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
        let fresh = platforms_lite_batch_in_session(
            vec!["fixture/first".into()],
            &capacity,
            &signals,
            fixture,
        )
        .await;
        assert_eq!(fresh[0].result.as_ref().unwrap().platforms, ["linux"]);
    }

    #[tokio::test]
    async fn blank_batch_never_hits_the_resolver() {
        let capacity = tokio::sync::Semaphore::new(PLATFORM_LITE_CONCURRENCY);
        let rows =
            platforms_lite_batch_with(vec![" ".into(), String::new()], &capacity, |_| async {
                panic!("blank entries must not trigger an underlying fetch")
            })
            .await;
        assert!(rows.is_empty());
    }
}
