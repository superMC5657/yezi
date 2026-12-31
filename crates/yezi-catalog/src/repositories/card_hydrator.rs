//! 单仓富卡（`AppSummary`）批量水合深模块 `CardHydrator`。
//!
//! - 只读批量水合：短锁批量取 SQLite 行 → 锁外解析 `DeferredIcon` 磁盘确认图标 →
//!   `CatalogService::stamp_summary` 统一盖章（单仓富卡、缓存详情摘要、合集、最近浏览、广场图标）。
//! - 远端载荷写透：一次完成本地快照预取、非破坏合并、`repo_card_cache` 与 `app_icon_cycles`
//!   批量落库、锁外确认图标解析、目录盖章与待补探坐标筛出。

use crate::github::models::{
    is_placeholder_description, is_placeholder_license, is_placeholder_version,
};
use crate::github::search::RepoCacheWrite;
use crate::icons::{DeferredIcon, PendingIcon, RepoCoord, ResolvedIcons};
use crate::models::{AppCore, AppSummary, HydratedRepoCard};
use crate::repositories::DetailRepository;
use crate::CatalogHost;
use std::collections::HashMap;

/// 单仓富卡批量水合（无网络）：收录项投影目录元数据，未收录项读 `repo_card_cache`
///（刷新访问时间，缺失回退 `app_details`），叠加确认图标与收录标记；与入参对齐。
pub async fn repo_cards(
    state: &dyn CatalogHost,
    ids: &[String],
) -> crate::AppResult<Vec<Option<HydratedRepoCard>>> {
    let (mut cards, jobs) = {
        let db = state.db()?;
        hydrate_repo_cards_deferred(&db, state.catalog(), ids, crate::now_secs())
    };
    crate::icons::resolve_and_patch_icons(
        state,
        jobs,
        cards
            .iter_mut()
            .map(|c| c.as_mut().map(|c| &mut c.summary.core)),
    )
    .await;
    Ok(cards)
}

/// 缓存详情摘要批量水合（无网络）：`app_details` → `repo_card_cache` → 收录目录回退；与入参对齐。
pub async fn cached_summaries(
    state: &dyn CatalogHost,
    ids: &[String],
) -> crate::AppResult<Vec<Option<AppSummary>>> {
    let (mut rows, jobs) = {
        let db = state.db()?;
        cached_or_catalog_summaries_deferred(&db, state.catalog(), ids)
    };
    crate::icons::resolve_and_patch_icons(
        state,
        jobs,
        rows.iter_mut().map(|r| r.as_mut().map(|s| &mut s.core)),
    )
    .await;
    Ok(rows)
}

/// 合集应用批量水合（零网络）：保序去重前 30 条合法坐标，缓存回填，未知合法坐标合成最小占位卡。
pub async fn collection_apps(
    state: &dyn CatalogHost,
    app_ids: &[String],
) -> crate::AppResult<Vec<AppSummary>> {
    let ids =
        yezi_model::deeplink::normalize_collection_app_ids(app_ids.iter().map(String::as_str));
    local_apps(state, &ids).await
}

/// 保留全部规范应用标识和原始顺序。即使项目离开目录、缓存已淘汰，用户仍能取消收藏。
pub async fn local_apps(
    state: &dyn CatalogHost,
    clean_ids: &[String],
) -> crate::AppResult<Vec<AppSummary>> {
    let (mut summaries, jobs) = {
        let db = state.db()?;
        local_apps_deferred(&db, state.catalog(), clean_ids, crate::now_secs())
    };
    crate::icons::resolve_and_patch_icons(
        state,
        jobs,
        summaries.iter_mut().map(|s| Some(&mut s.core)),
    )
    .await;
    Ok(summaries)
}

/// 最近浏览批量水合：收录项投影目录、未收录项回退本地详情 / 单仓富卡（无缓存即跳过），
/// 占位简介统一治愈；返回 `(摘要, 最近浏览时间)`。
pub async fn recently_viewed(
    state: &dyn CatalogHost,
    limit: usize,
) -> crate::AppResult<Vec<(AppSummary, i64)>> {
    let (mut rows, jobs) = {
        let db = state.db()?;
        recently_viewed_deferred(&db, state.catalog(), limit)?
    };
    crate::icons::resolve_and_patch_icons(
        state,
        jobs,
        rows.iter_mut().map(|r| Some(&mut r.0.core)),
    )
    .await;
    Ok(rows)
}

#[cfg(test)]
fn test_icons_dir() -> std::path::PathBuf {
    std::env::temp_dir()
        .join(format!("yezi-test-{}", std::process::id()))
        .join("icons")
}

/// 同步叠加（图标磁盘阶段就地执行，测试入口）。
#[cfg(test)]
pub(crate) fn overlay_planned_icons_inline<'a>(
    db: &crate::db::Database,
    jobs: &[DeferredIcon],
    cores: impl Iterator<Item = &'a mut AppCore>,
) {
    let icons_dir = test_icons_dir();
    let icons = crate::icons::materialize_icons_inline(db, &icons_dir, jobs);
    crate::icons::patch_core_icons(cores.map(Some), icons);
}

/// 最近浏览行：`(摘要, 最近浏览时间)`。
type RecentRow = (AppSummary, i64);

fn recently_viewed_deferred(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    limit: usize,
) -> crate::AppResult<(Vec<RecentRow>, Vec<DeferredIcon>)> {
    let entries = db.get_recently_viewed_entries(limit)?;
    let candidates: Vec<_> = entries
        .into_iter()
        .map(|(id, viewed_at)| {
            if let Some(item) = catalog.get_catalog_item(&id) {
                (
                    viewed_at,
                    Some(catalog.item_to_stamped_summary(&item)),
                    Vec::new(),
                    None,
                )
            } else {
                let detail_keys = recent_detail_keys(&id);
                let card_key = crate::forge::canonical_app_id(id.trim());
                (viewed_at, None, detail_keys, card_key)
            }
        })
        .collect();
    let detail_ids: Vec<_> = candidates
        .iter()
        .flat_map(|(_, _, keys, _)| keys.iter().cloned())
        .collect();
    let details = db
        .get_recent_app_detail_summaries_batch(&detail_ids)
        .unwrap_or_default();
    let card_ids: Vec<_> = candidates
        .iter()
        .filter_map(|(_, _, detail_keys, card)| {
            (!detail_keys.iter().any(|id| details.contains_key(id)))
                .then_some(card.as_ref())
                .flatten()
                .cloned()
        })
        .collect();
    let cards = db
        .get_repo_card_snapshots_batch(&card_ids)
        .unwrap_or_default();

    let mut result = Vec::with_capacity(candidates.len());
    let mut needs_heal = Vec::with_capacity(candidates.len());
    for (viewed_at, primary, keys, card) in candidates {
        let (summary, heal) = if let Some(summary) = primary {
            (summary, true)
        } else if let Some(detail) = keys.iter().find_map(|id| details.get(id)) {
            let mut summary = DetailRepository::detail_summary_without_icon(detail.clone());
            catalog.stamp_summary(&mut summary);
            (summary, true)
        } else if let Some(card) = card
            .as_ref()
            .and_then(|id| cards.get(id))
            .and_then(|s| s.card.as_ref())
        {
            let mut summary = card.summary.clone();
            catalog.stamp_summary(&mut summary);
            (summary, false)
        } else {
            continue;
        };
        let heal = heal && needs_description_heal(&summary);
        needs_heal.push((
            heal,
            if heal {
                description_urls(&summary)
            } else {
                None
            },
        ));
        result.push((summary, viewed_at));
    }
    let endpoints = needs_heal
        .iter()
        .filter(|(heal, _)| *heal)
        .filter_map(|(_, urls)| urls.as_ref())
        .flat_map(|urls| urls.iter().cloned())
        .collect::<Vec<_>>();
    let descriptions = db.get_etag_entries_batch(&endpoints).unwrap_or_default();
    for ((summary, _), (heal, urls)) in result.iter_mut().zip(needs_heal) {
        if heal {
            let real = urls.into_iter().flatten().find_map(|url| {
                crate::github::detail_fetch::real_description_from_payload(
                    &descriptions.get(&url)?.payload_json,
                )
            });
            set_healed_description(summary, real);
        }
    }
    let pendings = result
        .iter()
        .map(|(s, _)| PendingIcon::confirmed(&s.core.id, &s.core.owner, &s.core.repo))
        .collect::<Vec<_>>();
    Ok((result, crate::icons::plan_pending_icons(db, &pendings)))
}

/// 最近浏览未收录行的本地回退（叠加确认图标，测试入口）。
#[cfg(test)]
pub(crate) fn recent_detail_summary(db: &crate::db::Database, id: &str) -> Option<AppSummary> {
    let keys = recent_detail_keys(id);
    let rows = db.get_recent_app_detail_summaries_batch(&keys).ok()?;
    let mut summary = if let Some(detail) = keys.iter().find_map(|k| rows.get(k)) {
        let mut summary = DetailRepository::detail_summary_without_icon(detail.clone());
        heal_placeholder_summary(db, &mut summary);
        summary
    } else {
        DetailRepository::repo_card_summary_without_icon(db, id)?
    };
    let jobs = crate::icons::plan_pending_icons(
        db,
        &[PendingIcon::confirmed(
            &summary.core.id,
            &summary.core.owner,
            &summary.core.repo,
        )],
    );
    overlay_planned_icons_inline(db, &jobs, std::iter::once(&mut summary.core));
    Some(summary)
}

/// Keep the old exact → canonical → bare → GitHub-qualified fallback order.
fn recent_detail_keys(id: &str) -> Vec<String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut keys = Vec::with_capacity(4);
    let mut push_unique = |k: String| {
        let k = k.to_lowercase();
        if !keys.contains(&k) {
            keys.push(k);
        }
    };
    push_unique(trimmed.to_owned());
    if let Some(canon) = crate::forge::canonical_app_id(trimmed) {
        push_unique(canon);
    }
    if let Some(coord) = crate::forge::RepositoryUrlParser::parse(trimmed) {
        if !coord.owner.is_empty() && !coord.repo.is_empty() {
            let bare = format!("{}/{}", coord.owner, coord.repo);
            push_unique(bare.clone());
            push_unique(format!("github.com/{bare}"));
        }
    }
    keys
}

fn needs_description_heal(summary: &AppSummary) -> bool {
    is_placeholder_description(&summary.core.description)
        || summary
            .core
            .description_en
            .as_deref()
            .is_some_and(is_placeholder_description)
}

fn set_healed_description(summary: &mut AppSummary, real: Option<String>) {
    if is_placeholder_description(&summary.core.description) {
        summary.core.description = real.clone().unwrap_or_default();
    }
    if summary
        .core
        .description_en
        .as_deref()
        .is_some_and(is_placeholder_description)
    {
        summary.core.description_en = Some(real.unwrap_or_default());
    }
}

fn description_urls(summary: &AppSummary) -> Option<[String; 2]> {
    let owner = summary.core.owner.trim();
    let repo = summary.core.repo.trim();
    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    Some([
        crate::github::github_repo_endpoint(owner, repo),
        crate::github::github_repo_endpoint(&owner.to_lowercase(), &repo.to_lowercase()),
    ])
}

/// 占位简介治愈：回填 `api_etag_cache` 仓库 JSON 的真实简介，无真值时置空（前端显示「暂无简介」）；
/// 非占位人工简介保留。
#[cfg(test)]
pub(crate) fn heal_placeholder_summary(db: &crate::db::Database, summary: &mut AppSummary) {
    if !needs_description_heal(summary) {
        return;
    }
    let real = crate::github::detail_fetch::repo_real_description_from_etag(
        db,
        &summary.core.owner,
        &summary.core.repo,
    );
    set_healed_description(summary, real);
}

/// 批量富卡摘要（不含确认图标）+ 与之对齐的图标延迟任务：缓存行优先（叠加目录元数据并盖章）；
/// 无缓存行时回退收录目录项；两者皆无或 id 不可解析即 `None`。
fn cached_or_catalog_summaries_deferred(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    ids: &[String],
) -> (Vec<Option<AppSummary>>, Vec<crate::icons::DeferredIcon>) {
    let cached = crate::repositories::DetailRepository::cached_detail_summaries_without_icon(
        db,
        ids,
        true,
        Some(catalog),
    );
    let mut rows = Vec::with_capacity(ids.len());
    let mut pendings = Vec::with_capacity(ids.len());
    for (raw, cached) in ids.iter().zip(cached) {
        if let Some(mut summary) = cached {
            let cat_item = catalog.get_catalog_item(&summary.core.id);
            // 目录官方图标非空时 overlay 覆盖确认图标：此类行无需解析。
            let pending = if cat_item.as_ref().is_some_and(|c| !c.icon.trim().is_empty()) {
                crate::icons::PendingIcon::none()
            } else {
                crate::icons::PendingIcon::confirmed(
                    &summary.core.id,
                    &summary.core.owner,
                    &summary.core.repo,
                )
            };
            catalog.stamp_summary(&mut summary);
            rows.push(Some(summary));
            pendings.push(pending);
            continue;
        }
        let cat_item = crate::forge::canonical_app_id(raw.trim())
            .and_then(|clean_id| catalog.get_catalog_item(&clean_id));
        match cat_item {
            Some(cat_item) => {
                rows.push(Some(catalog.item_to_stamped_summary(&cat_item)));
                pendings.push(crate::icons::PendingIcon::for_clean_id(
                    catalog,
                    &cat_item.id,
                ));
            }
            None => {
                rows.push(None);
                pendings.push(crate::icons::PendingIcon::none());
            }
        }
    }
    (rows, crate::icons::plan_pending_icons(db, &pendings))
}

/// 单 id 富卡摘要（测试入口）：图标磁盘阶段就地执行。
#[cfg(test)]
fn resolve_cached_or_catalog_summary(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    icons_dir: &std::path::Path,
    raw: &str,
) -> Option<AppSummary> {
    let (mut rows, jobs) = cached_or_catalog_summaries_deferred(db, catalog, &[raw.to_string()]);
    let icons = crate::icons::materialize_icons_inline(db, icons_dir, &jobs);
    crate::icons::patch_core_icons(
        rows.iter_mut().map(|r| r.as_mut().map(|s| &mut s.core)),
        icons,
    );
    rows.pop().flatten()
}

/// 单 id 的 DB-only 投影：`AppDetail` 子集转 `AppSummary`，无网络、无写盘。
#[cfg(test)]
fn cached_detail_summary(db: &crate::db::Database, raw_id: &str) -> Option<AppSummary> {
    crate::repositories::DetailRepository::cached_detail_summaries_without_icon(
        db,
        &[raw_id.to_string()],
        true,
        None,
    )
    .pop()
    .flatten()
}

/// 同步水合（图标磁盘阶段就地执行，测试入口）。
#[cfg(test)]
pub(crate) fn hydrate_repo_cards(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    ids: &[String],
    now: i64,
) -> Vec<Option<HydratedRepoCard>> {
    let (mut cards, jobs) = hydrate_repo_cards_deferred(db, catalog, ids, now);
    let icons_dir = test_icons_dir();
    let icons = crate::icons::materialize_icons_inline(db, &icons_dir, &jobs);
    crate::icons::patch_core_icons(
        cards
            .iter_mut()
            .map(|c| c.as_mut().map(|c| &mut c.summary.core)),
        icons,
    );
    cards
}

/// 水合 DB 阶段（持锁）：`repo_card_cache`、`app_details`、`app_icon_cycles` 各一次分片查询，
/// 返回不含确认图标的卡片与对齐的图标延迟任务。
fn hydrate_repo_cards_deferred(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    ids: &[String],
    now: i64,
) -> (
    Vec<Option<HydratedRepoCard>>,
    Vec<crate::icons::DeferredIcon>,
) {
    let canonical: Vec<Option<String>> = ids
        .iter()
        .map(|raw| crate::forge::canonical_app_id(raw))
        .collect();
    let uncataloged: Vec<String> = canonical
        .iter()
        .flatten()
        .filter(|id| !catalog.is_cataloged(id))
        .cloned()
        .collect();
    let cards = db
        .get_repo_cards_batch_and_touch(&uncataloged, now)
        .unwrap_or_default();
    let missing: Vec<String> = uncataloged
        .iter()
        .filter(|id| !cards.contains_key(*id))
        .cloned()
        .collect();
    let details =
        DetailRepository::summary_details(db, Some(catalog), &missing).unwrap_or_default();
    let mut pendings = Vec::with_capacity(canonical.len());
    let out: Vec<Option<HydratedRepoCard>> = canonical
        .into_iter()
        .map(|id| {
            let Some(id) = id else {
                pendings.push(crate::icons::PendingIcon::none());
                return None;
            };
            if let Some(cat_item) = catalog.get_catalog_item(&id) {
                pendings.push(crate::icons::PendingIcon::for_clean_id(catalog, &id));
                return Some(HydratedRepoCard {
                    summary: catalog.item_to_stamped_summary(&cat_item),
                    confirmed_other: false,
                    is_private: false,
                    updated_at: now,
                });
            }
            let hydrated = match cards.get(&id) {
                Some(card) => Some(HydratedRepoCard {
                    summary: card.summary.clone(),
                    // 只有当前有效的明确空发布才能覆盖列表缓存中的旧版本与平台。
                    confirmed_other: card.confirmed_other
                        && card.summary.core.platforms.is_empty()
                        && crate::models::repo_card_is_fresh(card.updated_at, now),
                    is_private: card.is_private,
                    updated_at: card.updated_at,
                }),
                None => details.get(&id).map(|detail| HydratedRepoCard {
                    summary: crate::repositories::DetailRepository::detail_summary_without_icon(
                        detail.clone(),
                    ),
                    confirmed_other: false,
                    is_private: detail.is_private,
                    updated_at: 0,
                }),
            };
            let Some(mut hydrated) = hydrated else {
                pendings.push(crate::icons::PendingIcon::none());
                return None;
            };
            let core = &hydrated.summary.core;
            pendings.push(crate::icons::PendingIcon::confirmed(
                &core.id,
                &core.owner,
                &core.repo,
            ));
            catalog.stamp_summary(&mut hydrated.summary);
            Some(hydrated)
        })
        .collect();
    (out, crate::icons::plan_pending_icons(db, &pendings))
}

/// 合成合法仓库坐标的最小占位 `AppSummary`（全本地零网络，用于冷门未收录合集条目）。
fn placeholder_collection_summary(clean_id: &str) -> Option<AppSummary> {
    let coord = crate::forge::RepositoryUrlParser::parse(clean_id)?;
    Some(AppSummary {
        core: AppCore {
            id: clean_id.to_string(),
            name: coord.repo.clone(),
            description_en: None,
            owner: coord.owner,
            repo: coord.repo,
            icon: String::new(),
            icon_bg: crate::github::http::DEFAULT_ICON_BG.to_string(),
            description: String::new(),
            stars: 0,
            forks: 0,
            license: String::new(),
            latest_version: "latest".to_string(),
            category: "external".to_string(),
            category_name: "跨平台开源".to_string(),
            is_verified: false,
            forge: Some(coord.forge.as_str().to_string()),
            forge_host: Some(coord.host),
            homepage: None,
            platforms: Vec::new(),
            is_cataloged: Some(false),
            source: None,
            status: None,
            added_at: None,
            released_at: None,
            alternatives: Vec::new(),
        },
    })
}

/// 目录与本地缓存均未命中时，保留来自仓库坐标的最小概要。
fn local_apps_deferred(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    clean_ids: &[String],
    now: i64,
) -> (Vec<AppSummary>, Vec<crate::icons::DeferredIcon>) {
    if clean_ids.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let (hydrated, mut jobs) = hydrate_repo_cards_deferred(db, catalog, clean_ids, now);
    let mut summaries: Vec<Option<AppSummary>> = Vec::with_capacity(clean_ids.len());
    let mut missing_indices: Vec<usize> = Vec::new();
    let mut missing_pendings: Vec<crate::icons::PendingIcon> = Vec::new();

    for (idx, (clean_id, card_opt)) in clean_ids.iter().zip(hydrated).enumerate() {
        if let Some(card) = card_opt {
            summaries.push(Some(card.summary));
            continue;
        }
        if let Some(mut placeholder) = placeholder_collection_summary(clean_id) {
            catalog.stamp_summary(&mut placeholder);
            missing_indices.push(idx);
            missing_pendings.push(crate::icons::PendingIcon::confirmed(
                &placeholder.core.id,
                &placeholder.core.owner,
                &placeholder.core.repo,
            ));
            summaries.push(Some(placeholder));
        } else {
            summaries.push(None);
        }
    }

    if !missing_pendings.is_empty() {
        let missing_jobs = crate::icons::plan_pending_icons(db, &missing_pendings);
        for (idx, job) in missing_indices.into_iter().zip(missing_jobs) {
            if let Some(slot) = jobs.get_mut(idx) {
                *slot = job;
            }
        }
    }

    let mut out_summaries = Vec::with_capacity(summaries.len());
    let mut out_jobs = Vec::with_capacity(jobs.len());
    for (summary_opt, job) in summaries.into_iter().zip(jobs) {
        if let Some(summary) = summary_opt {
            out_summaries.push(summary);
            out_jobs.push(job);
        }
    }
    (out_summaries, out_jobs)
}

/// 同步水合合集应用列表（图标磁盘阶段就地执行，测试入口）。
#[cfg(test)]
pub(crate) fn resolve_collection_apps_sync(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    app_ids: &[String],
    now: i64,
) -> Vec<AppSummary> {
    let ids =
        yezi_model::deeplink::normalize_collection_app_ids(app_ids.iter().map(String::as_str));
    let (mut summaries, jobs) = local_apps_deferred(db, catalog, &ids, now);
    let icons_dir = test_icons_dir();
    let icons = crate::icons::materialize_icons_inline(db, &icons_dir, &jobs);
    crate::icons::patch_core_icons(summaries.iter_mut().map(|s| Some(&mut s.core)), icons);
    summaries
}

/// `api_etag_cache` 仓库载荷软 TTL（12 小时，对齐趋势 L2 周期）：未满 12h 零网络秒返，
/// 满 12h 后进入条件请求发 `If-None-Match`（`304` 后用 `touch_etag` 续期）。
pub(crate) const ENRICH_ETAG_SOFT_TTL_SECS: i64 = 12 * 3600;

/// 一批行的本地水合快照：已解析确认图标 + `app_icon_cycles` + `repo_card_cache` + `app_details` 摘要
/// + `api_etag_cache`。加载阶段每表常数次分片查询；回填计算阶段零 SQL、零磁盘。
#[derive(Default)]
pub(crate) struct BackfillCtx {
    cycles: crate::icons::IconCycleIndex,
    icons: crate::icons::ResolvedIcons,
    cards: HashMap<String, crate::db::RepoCardSnapshot>,
    details: HashMap<String, crate::models::AppDetail>,
    etags: HashMap<String, crate::db::etag::EtagCacheEntry>,
}

/// `BackfillCtx` 的预读键集合。
#[derive(Default)]
pub(crate) struct PrefetchKeys {
    coords: Vec<crate::icons::IconCoord>,
    ids: Vec<String>,
    urls: Vec<String>,
}

impl PrefetchKeys {
    /// 行自身：确认图标坐标、单仓富卡 / 详情 id 与 `releases/latest` 载荷端点。
    fn add_item(&mut self, item: &AppSummary) {
        let c = &item.core;
        self.coords
            .push(crate::icons::IconCoord::new(&c.id, &c.owner, &c.repo));
        self.ids.push(c.id.clone());
        if let Some((exact, lower)) = release_latest_urls(item) {
            self.urls.push(exact);
            self.urls.push(lower);
        }
    }

    /// 命中收录库的行：收录投影后的确认图标坐标。
    fn add_curated(&mut self, catalog: &crate::github::CatalogService, item: &AppSummary) {
        if let Some(cat) = catalog.get_catalog_item(&item.core.id) {
            self.coords
                .push(crate::icons::IconCoord::new(cat.id, cat.owner, cat.repo));
        }
    }

    /// 仓库坐标：确认图标、单仓富卡 / 详情 id；`with_endpoint` 时含 `/repos/{o}/{r}` 端点。
    fn add_coord(&mut self, coord: &crate::icons::RepoCoord, with_endpoint: bool) {
        self.coords.push(crate::icons::IconCoord::new(
            &coord.id,
            &coord.owner,
            &coord.repo,
        ));
        self.ids.push(coord.id.clone());
        if with_endpoint {
            self.urls.push(crate::github::github_repo_endpoint(
                &coord.owner,
                &coord.repo,
            ));
        }
    }
}

/// `releases/latest` 端点的原大小写与小写形态（非 GitHub 源或坐标缺失为 `None`）。
fn release_latest_urls(item: &AppSummary) -> Option<(String, String)> {
    let is_github = item
        .core
        .forge
        .as_deref()
        .unwrap_or("github")
        .eq_ignore_ascii_case("github");
    let owner = item.core.owner.trim();
    let repo = item.core.repo.trim();
    if !is_github || owner.is_empty() || repo.is_empty() {
        return None;
    }
    let exact = crate::github::github_latest_release_endpoint(owner, repo);
    let lower =
        crate::github::github_latest_release_endpoint(&owner.to_lowercase(), &repo.to_lowercase());
    Some((exact, lower))
}

impl BackfillCtx {
    /// DB 阶段（持锁）：批量读各表并产出确认图标解析计划（`known` 中已解析的坐标不再规划）。
    fn load(
        db: &crate::db::Database,
        keys: &PrefetchKeys,
        known: Option<&crate::icons::ResolvedIcons>,
    ) -> (Self, crate::icons::IconPlanBatch) {
        let details = db
            .get_app_detail_summaries_batch(&keys.ids, false)
            .unwrap_or_default();
        Self::load_with_details(db, keys, known, details)
    }

    fn load_with_details(
        db: &crate::db::Database,
        keys: &PrefetchKeys,
        known: Option<&crate::icons::ResolvedIcons>,
        details: HashMap<String, crate::models::AppDetail>,
    ) -> (Self, crate::icons::IconPlanBatch) {
        let cycles = crate::icons::IconCycleIndex::load(db, &keys.coords);
        let batch = crate::icons::IconPlanBatch::new(&cycles, &keys.coords, known);
        let ctx = Self {
            cards: db
                .get_repo_card_snapshots_batch(&keys.ids)
                .unwrap_or_default(),
            details,
            etags: db.get_etag_entries_batch(&keys.urls).unwrap_or_default(),
            icons: known.cloned().unwrap_or_default(),
            cycles,
        };
        (ctx, batch)
    }

    /// 持锁调用方的同步版本：图标磁盘阶段就地执行（测试入口）。
    #[cfg(test)]
    pub(crate) fn load_inline(
        db: &crate::db::Database,
        keys: &PrefetchKeys,
        known: Option<&crate::icons::ResolvedIcons>,
    ) -> Self {
        let (mut ctx, batch) = Self::load(db, keys, known);
        let icons = batch.resolve_inline(db, &test_icons_dir());
        ctx.icons.extend(icons);
        ctx
    }

    /// 已解析确认图标（`None`：无确认图标）。
    fn confirmed_icon(&self, app_id: &str, owner: &str, repo: &str) -> Option<String> {
        self.icons
            .get(&crate::icons::IconCoord::new(app_id, owner, repo))
    }

    fn card(&self, raw_id: &str) -> Option<&crate::db::RepoCardSnapshot> {
        crate::forge::canonical_app_id(raw_id).and_then(|id| self.cards.get(&id))
    }

    fn detail(&self, app_id: &str) -> Option<&crate::models::AppDetail> {
        self.details.get(app_id.trim())
    }

    fn etag(&self, url: &str) -> Option<String> {
        self.etags
            .get(url)
            .map(|e| e.etag.trim())
            .filter(|e| !e.is_empty())
            .map(str::to_string)
    }

    fn payload(&self, url: &str) -> Option<String> {
        self.etags.get(url).map(|e| e.payload_json.clone())
    }

    /// 仅当 `api_etag_cache` 条目存在且在 `max_age_secs` 软 TTL 窗口内时返回载荷。
    fn fresh_etag_payload(&self, url: &str, now: i64, max_age_secs: i64) -> Option<String> {
        let entry = self.etags.get(url)?;
        if now >= entry.last_checked_at && now.saturating_sub(entry.last_checked_at) < max_age_secs
        {
            Some(entry.payload_json.clone())
        } else {
            None
        }
    }

    /// 抽取 `api_etag_cache` 条件请求参数 `(cached_etag, cached_payload, soft_fresh_payload)`。
    fn enrich_etag_inputs(
        &self,
        repo_url: &str,
        now: i64,
        is_force: bool,
    ) -> (Option<String>, Option<String>, Option<String>) {
        let cached_payload = self.payload(repo_url);
        if !crate::github::refresh::Resource::Repository
            .mode(is_force)
            .allow_etag()
        {
            (None, cached_payload, None)
        } else {
            (
                self.etag(repo_url),
                cached_payload,
                self.fresh_etag_payload(repo_url, now, ENRICH_ETAG_SOFT_TTL_SECS),
            )
        }
    }
}

/// 异步三段预读：短锁批量读表（`before_load` 在同一临界区内先执行，如落库新 ETag）→
/// 释放锁后在阻塞线程池读图标文件并编码 → 仅有自愈认领时再取短锁回写 `cache_file`。
async fn prefetch_backfill(
    state: &dyn CatalogHost,
    keys: &PrefetchKeys,
    known: Option<&crate::icons::ResolvedIcons>,
    before_load: impl FnOnce(&crate::db::Database),
) -> BackfillCtx {
    let loaded = match state.db() {
        Ok(db) => {
            before_load(&db);
            Some(BackfillCtx::load(&db, keys, known))
        }
        Err(_) => None,
    };
    let Some((mut ctx, batch)) = loaded else {
        return BackfillCtx::default();
    };
    let icons = batch.resolve_offloaded(state).await;
    ctx.icons.extend(icons);
    ctx
}

/// 从本地快照回填未收录卡片（图标、单仓富卡派生缓存、详情缓存与 Release 载荷）；需写入时返回待落库的 `AppIconCycle`。
fn backfill_uncataloged_card_in(
    ctx: &BackfillCtx,
    item: &mut AppSummary,
) -> Option<crate::db::AppIconCycle> {
    let staged =
        if let Some(ci) = ctx.confirmed_icon(&item.core.id, &item.core.owner, &item.core.repo) {
            item.core.icon = ci;
            None
        } else if !item.core.icon.trim().is_empty() {
            // 合并首屏图标到对应槽位，保留已有槽位与 pinned 选择。
            let icon = item.core.icon.trim().to_string();
            let level = crate::icons::level_for_detail_icon(&icon);
            let mut cycle = ctx.cycles.exact(&item.core.id).cloned().unwrap_or_else(|| {
                crate::db::AppIconCycle::new(&item.core.id, &item.core.owner, &item.core.repo)
            });
            crate::icons::merge_detail_icon(&mut cycle, level, &icon, false, crate::now_secs());
            Some(cycle)
        } else {
            None
        };
    backfill_from_repo_card(ctx, item);
    // 已核对的发布（含撤版）优先于过期详情和旧 REST 载荷。未知平台也不能跨版本继承。
    let release = ctx
        .card(&item.core.id)
        .map(|s| &s.platform)
        .filter(|s| {
            s.confirmed_other
                || !s.platforms.is_empty()
                || !is_placeholder_version(&s.latest_version)
        })
        .map(|_| {
            (
                item.core.latest_version.clone(),
                item.core.platforms.clone(),
            )
        });
    if let Some(cached) = ctx.detail(&item.core.id) {
        crate::github::CatalogService::apply_detail_to_summary_core(&mut item.core, cached);
    }
    if let Some((version, platforms)) = release {
        item.core.latest_version = version;
        item.core.platforms = platforms;
    } else {
        backfill_release_from_etag_cache(ctx, item);
    }
    staged
}

/// 单条回填（测试入口）：就地加载该行快照后回填。
#[cfg(test)]
fn backfill_uncataloged_card(
    db: &crate::db::Database,
    item: &mut AppSummary,
) -> Option<crate::db::AppIconCycle> {
    let mut keys = PrefetchKeys::default();
    keys.add_item(item);
    let ctx = BackfillCtx::load_inline(db, &keys, None);
    backfill_uncataloged_card_in(&ctx, item)
}

/// 零网络单仓富卡回填：只补入站行的空缺或占位字段（平台、真实版本、简介、协议、主页、远端图标）；
/// 平台与版本含 `get_platforms_lite` 预写的平台壳。平台态与完整卡片取自同一行快照。
fn backfill_from_repo_card(ctx: &BackfillCtx, item: &mut AppSummary) {
    let core = &mut item.core;
    let Some(snap) = ctx.card(&core.id) else {
        return;
    };
    let state = &snap.platform;
    if core.platforms.is_empty() && !state.platforms.is_empty() {
        core.platforms = state.platforms.clone();
    }
    if is_placeholder_version(&core.latest_version)
        && !is_placeholder_version(&state.latest_version)
    {
        core.latest_version = state.latest_version.clone();
    }
    let Some(card) = &snap.card else {
        return;
    };
    let c = &card.summary.core;
    if is_placeholder_description(&core.description) && !c.description.trim().is_empty() {
        core.description = c.description.clone();
    }
    if core
        .description_en
        .as_deref()
        .is_none_or(is_placeholder_description)
        && c.description_en.is_some()
    {
        core.description_en = c.description_en.clone();
    }
    if is_placeholder_license(&core.license) && !c.license.trim().is_empty() {
        core.license = c.license.clone();
    }
    if core.homepage.as_deref().is_none_or(|h| h.trim().is_empty()) && c.homepage.is_some() {
        core.homepage = c.homepage.clone();
    }
    if core.icon.trim().is_empty() && !c.icon.trim().is_empty() {
        core.icon = c.icon.clone();
    }
}

/// 回填后仍无平台且 `repo_card_cache` 已确认无可安装资产。
fn repo_card_confirmed_other(ctx: &BackfillCtx, item: &AppSummary) -> bool {
    item.core.platforms.is_empty()
        && ctx
            .card(&item.core.id)
            .is_some_and(|s| s.platform.confirmed_other)
}

/// 未收录行写入 `repo_card_cache` 的待写条目（已收录返回 `None`）。
fn stage_repo_card(
    catalog: &crate::github::CatalogService,
    item: &AppSummary,
    confirmed_other: bool,
    is_private: Option<bool>,
) -> Option<crate::db::RepoCardUpsert> {
    if catalog.is_cataloged(&item.core.id) {
        return None;
    }
    Some(crate::db::RepoCardUpsert {
        summary: item.clone(),
        confirmed_other,
        is_private,
    })
}

/// 待写条目均经 `stage_repo_card` 按内存目录过滤，DAO 跳过已收录查表。
fn flush_repo_cards(db: &crate::db::Database, staged: &[crate::db::RepoCardUpsert]) {
    if !staged.is_empty() {
        let _ = db.upsert_uncataloged_repo_cards_batch(staged);
    }
}

/// 从 `api_etag_cache` 中的 `releases/latest` 载荷回填缺失的平台与版本号。
fn backfill_release_from_etag_cache(ctx: &BackfillCtx, item: &mut AppSummary) {
    let need_platforms = item.core.platforms.is_empty();
    let need_version = is_placeholder_version(&item.core.latest_version);
    if !need_platforms && !need_version {
        return;
    }
    let Some((exact, lower)) = release_latest_urls(item) else {
        return;
    };
    let payload = ctx.payload(&exact).or_else(|| {
        if lower == exact {
            None
        } else {
            ctx.payload(&lower)
        }
    });
    let Some(payload) = payload else {
        return;
    };
    let Ok(release) =
        serde_json::from_str::<crate::github::models::GitHubReleaseResponse>(&payload)
    else {
        return;
    };
    if need_platforms {
        let platforms =
            crate::github::detail_assets::lite_platforms_for_github_assets(&release.assets, None);
        if !platforms.is_empty() {
            item.core.platforms = platforms;
        }
    }
    if need_version && !release.tag_name.trim().is_empty() {
        item.core.latest_version = release.tag_name.trim().to_string();
    }
}

/// 搜索命中收录库时投影精选元数据（中文简介、官方图标、分类、预置平台），保留更新的远端 Star/Fork；
/// 用户轮换过的确认图标优先。返回是否已投影（已投影行不走未收录回填）。
fn project_curated_hit_in(
    ctx: &BackfillCtx,
    catalog: &crate::github::CatalogService,
    item: &mut AppSummary,
) -> bool {
    let Some(cat_item) = catalog.get_catalog_item(&item.core.id) else {
        return false;
    };
    let stars = item.core.stars.max(cat_item.stars);
    let forks = item.core.forks.max(cat_item.forks);
    let mut projected = catalog.item_to_stamped_summary(&cat_item);
    projected.core.stars = stars;
    projected.core.forks = forks;
    if let Some(ci) = ctx.confirmed_icon(
        &projected.core.id,
        &projected.core.owner,
        &projected.core.repo,
    ) {
        projected.core.icon = ci;
    }
    *item = projected;
    true
}

#[cfg(test)]
fn project_curated_hit(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    item: &mut AppSummary,
) -> bool {
    let mut keys = PrefetchKeys::default();
    keys.add_curated(catalog, item);
    let ctx = BackfillCtx::load_inline(db, &keys, None);
    project_curated_hit_in(&ctx, catalog, item)
}

/// 批量写入待更新的 `AppIconCycle`（批量事务失败时回退逐条写入）。
fn flush_icon_cycle_staged(db: &crate::db::Database, staged: &[crate::db::AppIconCycle]) {
    if staged.is_empty() {
        return;
    }
    if db.upsert_icon_cycles_batch(staged).is_err() {
        for c in staged {
            let _ = db.upsert_icon_cycle(c);
        }
    }
}

/// 本地富卡命中来源（决定命中后是否回写 `repo_card_cache`：单仓富卡自身命中不刷新新鲜度）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalHitSource {
    Catalog,
    RepoCard,
    Detail,
    Payload,
}

/// 趋势 enrich 本地缓存优先解析（零网络，测试入口：就地加载该坐标快照）。
#[cfg(test)]
pub(crate) fn resolve_local_enrich_hit(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    coord: &crate::icons::RepoCoord,
    pre_icon: Option<&str>,
    cached_payload: Option<&str>,
) -> Option<AppSummary> {
    resolve_local_enrich_hit_sourced(db, catalog, coord, pre_icon, cached_payload, true)
        .map(|(summary, _)| summary)
}

#[cfg(test)]
pub(crate) fn resolve_local_enrich_hit_sourced(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    coord: &crate::icons::RepoCoord,
    pre_icon: Option<&str>,
    cached_payload: Option<&str>,
    use_repo_card: bool,
) -> Option<(AppSummary, LocalHitSource)> {
    let mut keys = PrefetchKeys::default();
    keys.add_coord(coord, false);
    let ctx = BackfillCtx::load_inline(db, &keys, None);
    resolve_local_enrich_hit_in(
        &ctx,
        catalog,
        coord,
        pre_icon,
        cached_payload,
        use_repo_card,
    )
}

/// 按优先级从本地快照解析卡片：目录 → 新鲜 `repo_card_cache` → 详情缓存 → 仓库 JSON 载荷。
/// `use_repo_card = false` 时跳过 `repo_card_cache`（优先消费本次载荷）。
fn resolve_local_enrich_hit_in(
    ctx: &BackfillCtx,
    catalog: &crate::github::CatalogService,
    coord: &crate::icons::RepoCoord,
    pre_icon: Option<&str>,
    cached_payload: Option<&str>,
    use_repo_card: bool,
) -> Option<(AppSummary, LocalHitSource)> {
    let pre_icon = pre_icon.filter(|s| !s.trim().is_empty());
    if let Some(cat_item) = catalog.get_catalog_item(&coord.id) {
        let mut summary = catalog.item_to_stamped_summary(&cat_item);
        if let Some(ci) = pre_icon {
            summary.core.icon = ci.to_string();
        }
        return Some((summary, LocalHitSource::Catalog));
    }
    if use_repo_card {
        if let Some(card) = ctx.card(&coord.id).and_then(|s| s.card.as_ref()) {
            if crate::models::repo_card_is_fresh(card.updated_at, crate::now_secs()) {
                let mut summary = card.summary.clone();
                if let Some(ci) = pre_icon {
                    summary.core.icon = ci.to_string();
                }
                return Some((summary, LocalHitSource::RepoCard));
            }
        }
    }
    let detail = ctx
        .detail(&coord.id)
        .filter(|d| d.cached_at != Some(0) || ctx.card(&coord.id).is_none());
    if let Some(detail) = detail {
        let desc_ok = !detail.core.description.trim().is_empty()
            && !crate::github::models::is_placeholder_description(&detail.core.description);
        if desc_ok {
            let mut core = detail.core.clone();
            if let Some(ci) = pre_icon {
                core.icon = ci.to_string();
            } else if core.icon.trim().starts_with("data:") {
                core.icon.clear();
            }
            return Some((AppSummary { core }, LocalHitSource::Detail));
        }
    }
    if let Some(payload_json) = cached_payload {
        if let Ok(mut summary) = crate::github::CatalogService::parse_summary_from_repo_json(
            &coord.owner,
            &coord.repo,
            payload_json,
            pre_icon.map(|s| s.to_string()),
        ) {
            if let Some(detail) = detail {
                crate::github::CatalogService::apply_detail_to_summary_core(
                    &mut summary.core,
                    detail,
                );
            }
            return Some((summary, LocalHitSource::Payload));
        }
    }
    None
}

/// 写透行的 `repo_card_cache` 落库策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardWrite {
    /// 不刷新单仓富卡新鲜度（富卡自身命中、失败回退或 stale 载荷）。
    Skip,
    /// 写回单仓富卡（已收录行自动跳过）；`is_private` 为 `None` 时保留库内原值。
    Upsert { is_private: Option<bool> },
    /// 公开榜仅写已明确公开的响应，不与任何在预读阶段出现的私有数据合并。
    UpsertPublicTrend,
    /// 同时查询了正式版。空平台且未确认 Other 时，资产页不完整，必须留待单仓补查。
    UpsertPublicTrendRelease { confirmed_other: bool },
}

/// 一条远端组装好的卡片及其写透策略。
pub struct RemoteRow {
    pub summary: AppSummary,
    pub card: CardWrite,
    /// 命中收录库时投影精选元数据（投影行不走未收录回填）。
    pub project_curated: bool,
}

/// 写透后的卡片（已回填、落库并盖章）。
pub struct HydratedRow {
    pub summary: AppSummary,
    /// 回填后仍无平台且 `repo_card_cache` 已确认无可安装资产（投影收录行恒 `false`）。
    pub confirmed_other: bool,
    /// 回填前已有确认图标（投影收录行恒 `true`）。
    pub had_confirmed_icon: bool,
    /// `repo_card_cache` 已有完整卡片时的私有标记。
    pub cached_private: bool,
    pub assets_incomplete: bool,
}

impl HydratedRow {
    /// 未收录、非 SimpleIcons 且回填前无确认图标：需后台补探。
    pub fn needs_icon_probe(&self, catalog: &crate::github::CatalogService) -> bool {
        !catalog.is_cataloged(&self.summary.core.id)
            && !self.summary.core.icon.contains("simpleicons.org")
            && !self.had_confirmed_icon
    }

    /// 补探坐标（`id` 归一小写）。
    pub fn icon_coord(&self) -> RepoCoord {
        let core = &self.summary.core;
        RepoCoord {
            id: core.id.to_lowercase(),
            owner: core.owner.clone(),
            repo: core.repo.clone(),
        }
    }
}

fn keys_for_rows(catalog: &crate::github::CatalogService, rows: &[RemoteRow]) -> PrefetchKeys {
    let mut keys = PrefetchKeys::default();
    for row in rows {
        keys.add_item(&row.summary);
        if row.project_curated {
            keys.add_curated(catalog, &row.summary);
        }
    }
    keys
}

/// 纯内存回填阶段（零 SQL、零磁盘）：返回写透行与待落库的图标轮换、单仓富卡。
fn hydrate_rows(
    ctx: &BackfillCtx,
    catalog: &crate::github::CatalogService,
    rows: Vec<RemoteRow>,
) -> (
    Vec<HydratedRow>,
    Vec<crate::db::AppIconCycle>,
    Vec<crate::db::RepoCardUpsert>,
) {
    let mut out = Vec::with_capacity(rows.len());
    let mut cycles = Vec::new();
    let mut cards = Vec::new();
    for RemoteRow {
        mut summary,
        card,
        project_curated,
    } in rows
    {
        if project_curated && project_curated_hit_in(ctx, catalog, &mut summary) {
            catalog.stamp_summary(&mut summary);
            out.push(HydratedRow {
                summary,
                confirmed_other: false,
                had_confirmed_icon: true,
                cached_private: false,
                assets_incomplete: false,
            });
            continue;
        }
        let cached_private = ctx
            .card(&summary.core.id)
            .and_then(|s| s.card.as_ref())
            .is_some_and(|c| c.is_private);
        if matches!(
            card,
            CardWrite::UpsertPublicTrend | CardWrite::UpsertPublicTrendRelease { .. }
        ) && (cached_private || ctx.detail(&summary.core.id).is_some_and(|d| d.is_private))
        {
            out.push(HydratedRow {
                summary,
                confirmed_other: false,
                had_confirmed_icon: false,
                cached_private: true,
                assets_incomplete: false,
            });
            continue;
        }
        let core = &summary.core;
        let had_confirmed_icon = ctx
            .confirmed_icon(&core.id, &core.owner, &core.repo)
            .is_some();
        // 已确认的平台与版本属于同一次发布，旧详情只补充其他字段。
        let release = match card {
            CardWrite::UpsertPublicTrendRelease { .. } => {
                Some((core.latest_version.clone(), core.platforms.clone()))
            }
            _ => None,
        };
        if let Some(cycle) = backfill_uncataloged_card_in(ctx, &mut summary) {
            cycles.push(cycle);
        }
        if let Some((version, platforms)) = release {
            summary.core.latest_version = version;
            summary.core.platforms = platforms;
        }
        let confirmed_other = match card {
            CardWrite::UpsertPublicTrendRelease { confirmed_other } => confirmed_other,
            _ => repo_card_confirmed_other(ctx, &summary),
        };
        let assets_incomplete = matches!(
            card,
            CardWrite::UpsertPublicTrendRelease {
                confirmed_other: false
            }
        ) && summary.core.platforms.is_empty();
        let privacy = match card {
            CardWrite::Skip => None,
            CardWrite::Upsert { is_private } => Some(is_private),
            CardWrite::UpsertPublicTrend | CardWrite::UpsertPublicTrendRelease { .. } => Some(None),
        };
        if let Some(is_private) = privacy {
            cards.extend(stage_repo_card(
                catalog,
                &summary,
                confirmed_other,
                is_private,
            ));
        }
        catalog.stamp_summary(&mut summary);
        out.push(HydratedRow {
            summary,
            confirmed_other,
            had_confirmed_icon,
            cached_private,
            assets_incomplete,
        });
    }
    (out, cycles, cards)
}

fn flush_staged(
    db: &crate::db::Database,
    cycles: &[crate::db::AppIconCycle],
    cards: &[crate::db::RepoCardUpsert],
) {
    flush_icon_cycle_staged(db, cycles);
    flush_repo_cards(db, cards);
}

/// Mutable search results belong to the requesting account. Check again after the
/// off-thread icon read, with the lock that serializes login and the final writes.
pub async fn write_through_authorized(
    state: &dyn CatalogHost,
    rows: Vec<RemoteRow>,
    auth: &crate::RequestCredential,
    generation: crate::github::ListGeneration,
    known: Option<&ResolvedIcons>,
    before_load: impl FnOnce(&crate::db::Database),
) -> crate::AppResult<Vec<HydratedRow>> {
    let keys = keys_for_rows(state.catalog(), &rows);
    let (mut ctx, batch) = {
        let db = state.db()?;
        auth.check(state, &db)?;
        generation.check()?;
        BackfillCtx::load(&db, &keys, known)
    };
    ctx.icons.extend(batch.resolve_offloaded(state).await);
    let (out, cycles, cards) = hydrate_rows(&ctx, state.catalog(), rows);
    let db = state.db()?;
    auth.check(state, &db)?;
    generation.check()?;
    before_load(&db);
    flush_staged(&db, &cycles, &cards);
    generation.record_rows(crate::github::metrics::Scene::Search, out.len(), &cards);
    Ok(out)
}

/// 公开趋势仓库的远端验证来源。304 仅验证本次请求携带的实体，不验证后来替换它的缓存。
pub enum TrendRepoRevalidation {
    Fetched(Option<RepoCacheWrite>),
    NotModified {
        url: String,
        etag: String,
        payload: String,
    },
}

/// 公开趋势专用写透：与其他远端卡片共用水合，最后一个短锁内验证缓存、写入 ETag/富卡，
/// 并只回传获准结果。304 验证与写入之间不能插入其他缓存写入。
pub async fn write_public_trend_cards(
    state: &dyn CatalogHost,
    incoming: Vec<(AppSummary, TrendRepoRevalidation)>,
    known: &ResolvedIcons,
    revalidated_at: i64,
) -> Vec<Option<HydratedRow>> {
    let (rows, validations): (Vec<_>, Vec<_>) = incoming
        .into_iter()
        .map(|(summary, validation)| {
            let card = match &validation {
                TrendRepoRevalidation::Fetched(Some(RepoCacheWrite::Seed {
                    confirmed_other,
                    ..
                })) => CardWrite::UpsertPublicTrendRelease {
                    confirmed_other: *confirmed_other,
                },
                _ => CardWrite::UpsertPublicTrend,
            };
            (
                RemoteRow {
                    summary,
                    card,
                    project_curated: false,
                },
                validation,
            )
        })
        .unzip();
    let keys = keys_for_rows(state.catalog(), &rows);
    let ctx = prefetch_backfill(state, &keys, Some(known), |_| {}).await;
    let staged: Vec<_> = rows
        .into_iter()
        .map(|row| hydrate_rows(&ctx, state.catalog(), vec![row]))
        .collect();
    let Ok(db) = state.db() else {
        return staged.into_iter().map(|_| None).collect();
    };
    let ids: Vec<_> = staged
        .iter()
        .flat_map(|(rows, _, _)| rows.iter().map(|row| row.summary.core.id.clone()))
        .collect();
    let count = staged.len();
    let committed = db.with_immediate_transaction(|| {
        let cards_now = db.get_repo_card_snapshots_batch(&ids)?;
        let details_now = db.get_app_detail_summaries_batch(&ids, false)?;
        let mut all_cycles = Vec::new();
        let mut all_cards = Vec::new();
        let mut payload_seeds = Vec::new();
        let mut out = Vec::with_capacity(count);
        for ((mut rows, cycles, cards), validation) in staged.into_iter().zip(validations) {
            let Some(row) = rows.pop() else {
                out.push(None);
                continue;
            };
            let id = &row.summary.core.id;
            if row.cached_private
                || cards_now
                    .get(id)
                    .and_then(|s| s.card.as_ref())
                    .is_some_and(|c| c.is_private)
                || details_now.get(id).is_some_and(|d| d.is_private)
            {
                out.push(None);
                continue;
            }
            match validation {
                TrendRepoRevalidation::Fetched(write) => match write {
                    Some(RepoCacheWrite::Validated { url, etag, payload }) => {
                        db.save_etag(&url, &etag, &payload, revalidated_at)?
                    }
                    Some(RepoCacheWrite::Seed {
                        url,
                        payload,
                        confirmed_other,
                    }) => {
                        if !state.catalog().is_cataloged(id) {
                            db.reconcile_repo_release_in_tx(
                                id,
                                Some(&row.summary.core.latest_version),
                                &row.summary.core.platforms,
                                confirmed_other,
                            )?;
                        }
                        payload_seeds.push((url, payload))
                    }
                    None => {}
                },
                TrendRepoRevalidation::NotModified { url, etag, payload } => {
                    if !db.touch_etag_if_matches(&url, &etag, &payload, revalidated_at)? {
                        out.push(None);
                        continue;
                    }
                }
            }
            all_cycles.extend(cycles);
            all_cards.extend(cards);
            out.push(Some(row));
        }
        db.seed_repo_payloads_batch(&payload_seeds, revalidated_at)?;
        Ok((out, all_cycles, all_cards))
    });
    let Ok((out, all_cycles, all_cards)) = committed else {
        return (0..count).map(|_| None).collect();
    };
    flush_staged(&db, &all_cycles, &all_cards);
    out
}

/// 同步写透（图标磁盘阶段就地执行，测试入口）。
#[cfg(test)]
pub(crate) fn write_through_inline(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    rows: Vec<RemoteRow>,
    known: Option<&ResolvedIcons>,
) -> Vec<HydratedRow> {
    let keys = keys_for_rows(catalog, &rows);
    let ctx = BackfillCtx::load_inline(db, &keys, known);
    let (out, cycles, cards) = hydrate_rows(&ctx, catalog, rows);
    flush_staged(db, &cycles, &cards);
    out
}

/// 远端请求前的本地快照：确认图标、单仓富卡、详情缓存与仓库 ETag 条目。
pub struct RemoteSnapshot(BackfillCtx);

/// 远端请求前短锁批量预取坐标快照（`with_endpoint` 时含 `/repos/{o}/{r}` ETag 条目），锁外解析确认图标。
pub async fn preload(
    state: &dyn CatalogHost,
    coords: &[RepoCoord],
    with_endpoint: bool,
    before_load: impl FnOnce(&crate::db::Database),
) -> RemoteSnapshot {
    let mut keys = PrefetchKeys::default();
    for coord in coords {
        keys.add_coord(coord, with_endpoint);
    }
    RemoteSnapshot(prefetch_backfill(state, &keys, None, before_load).await)
}

impl RemoteSnapshot {
    /// 已解析确认图标（`None`：无确认图标）。
    pub fn confirmed_icon(&self, coord: &RepoCoord) -> Option<String> {
        self.0.confirmed_icon(&coord.id, &coord.owner, &coord.repo)
    }

    /// 公共趋势榜不刷新已知私有卡片，哪怕其缓存已过期。
    pub fn known_private(&self, coord: &RepoCoord) -> bool {
        self.0
            .card(&coord.id)
            .and_then(|row| row.card.as_ref())
            .is_some_and(|c| c.is_private)
            || self.0.detail(&coord.id).is_some_and(|d| d.is_private)
    }

    pub fn confirmed_other(&self, summary: &AppSummary) -> bool {
        repo_card_confirmed_other(&self.0, summary)
    }

    /// 单仓完整卡片的原始时间。
    pub fn repo_card_updated_at(&self, coord: &RepoCoord) -> Option<i64> {
        self.0
            .card(&coord.id)?
            .card
            .as_ref()
            .map(|card| card.updated_at)
    }

    /// 远端失败时沿用的旧卡片。GraphQL 结果只写入富卡，不覆盖带 ETag 的载荷，因此富卡不早于载荷时优先用它。
    pub fn last_known_card(&self, coord: &RepoCoord) -> Option<AppSummary> {
        if self.repo_card_updated_at(coord) < self.repo_etag_checked_at(coord) {
            return None;
        }
        let mut summary = self.0.card(&coord.id)?.card.as_ref()?.summary.clone();
        if let Some(icon) = self.confirmed_icon(coord).filter(|s| !s.trim().is_empty()) {
            summary.core.icon = icon;
        }
        Some(summary)
    }

    /// 仓库 ETag 最近一次 revalidate 的原始时间。
    pub fn repo_etag_checked_at(&self, coord: &RepoCoord) -> Option<i64> {
        let url = crate::github::github_repo_endpoint(&coord.owner, &coord.repo);
        self.0.etags.get(&url).map(|entry| entry.last_checked_at)
    }

    /// 已解析的确认图标集合（供写透阶段跳过重复读盘）。
    pub fn icons(&self) -> &ResolvedIcons {
        &self.0.icons
    }

    /// 仓库 `/repos/{o}/{r}` 条件请求参数 `(cached_etag, cached_payload, soft_fresh_payload)`。
    pub fn etag_inputs(
        &self,
        coord: &RepoCoord,
        now: i64,
        is_force: bool,
    ) -> (Option<String>, Option<String>, Option<String>) {
        let repo_url = crate::github::github_repo_endpoint(&coord.owner, &coord.repo);
        self.0.enrich_etag_inputs(&repo_url, now, is_force)
    }

    /// 零网络本地命中：目录 → 新鲜 `repo_card_cache` → 详情缓存 → 仓库 JSON 载荷。
    pub fn local_hit(
        &self,
        catalog: &crate::github::CatalogService,
        coord: &RepoCoord,
        pre_icon: Option<&str>,
        cached_payload: Option<&str>,
        use_repo_card: bool,
    ) -> Option<(AppSummary, LocalHitSource)> {
        resolve_local_enrich_hit_in(
            &self.0,
            catalog,
            coord,
            pre_icon,
            cached_payload,
            use_repo_card,
        )
    }

    /// 远端失败时的详情缓存回退卡片：确认图标优先，`data:` 详情图标置空。
    pub fn detail_fallback(&self, coord: &RepoCoord, pre_icon: Option<&str>) -> Option<AppSummary> {
        self.0.detail(&coord.id).map(|detail| {
            let mut core = detail.core.clone();
            match pre_icon {
                Some(ci) => {
                    if !ci.trim().is_empty() {
                        core.icon = ci.to_string();
                    }
                }
                None => {
                    if core.icon.trim().starts_with("data:") {
                        core.icon.clear();
                    }
                }
            }
            AppSummary { core }
        })
    }
}

/// 单坐标确认图标：短锁读 `app_icon_cycles`，锁外读图标文件。
pub async fn confirmed_icon(state: &dyn CatalogHost, coord: &RepoCoord) -> Option<String> {
    use crate::forge::coord::{app_id_lookup_keys, repo_lookup_keys, RepoRef};
    let plan = {
        let db = state.db().ok()?;
        let keys = app_id_lookup_keys(&coord.id);
        let by_id = db.get_icon_cycles_batch(&keys).unwrap_or_default();
        let hit = keys.iter().find_map(|id| by_id.get(id));
        if let Some(cycle) = hit {
            crate::icons::ConfirmedIconPlan::from_cycle(cycle)
        } else {
            let keys = repo_lookup_keys(&coord.id, &RepoRef::new(&coord.owner, &coord.repo));
            let owners: Vec<_> = keys.iter().map(|r| r.owner.clone()).collect();
            let by_owner = db.get_icon_cycles_by_owners(&owners).unwrap_or_default();
            let found = keys.iter().find_map(|key| {
                by_owner
                    .iter()
                    .find(|cycle| cycle.owner == key.owner && cycle.repo == key.repo)
            });
            found.and_then(crate::icons::ConfirmedIconPlan::from_cycle)
        }
    };
    crate::icons::resolve_icons_offloaded(
        state,
        vec![DeferredIcon {
            plan,
            fallback_url: None,
        }],
    )
    .await
    .into_iter()
    .next()
    .flatten()
}

/// 未收录行直接写入 `repo_card_cache`（不回填，已收录返回 `false`）。
pub fn upsert_repo_card(
    catalog: &crate::github::CatalogService,
    db: &crate::db::Database,
    item: &AppSummary,
    confirmed_other: bool,
    is_private: Option<bool>,
) -> bool {
    let Some(up) = stage_repo_card(catalog, item, confirmed_other, is_private) else {
        return false;
    };
    db.upsert_uncataloged_repo_cards_batch(std::slice::from_ref(&up))
        .is_ok()
}

/// Star 列表单页组卡结果。
pub struct StarredCards {
    pub rows: Vec<AppSummary>,
    /// 无确认图标、需后台补图的坐标。
    pub need_icon: Vec<RepoCoord>,
    /// `repo_card_cache` 已确认无可安装资产的未收录行规范 id。
    pub confirmed_other_ids: Vec<String>,
    /// 私有仓库规范 id。
    pub private_ids: Vec<String>,
}

/// 组卡元数据：补探坐标、私有标记与预取阶段是否已有确认图标。
struct StarredMeta {
    coord: RepoCoord,
    is_private: bool,
    had_pre_icon: bool,
}

fn starred_rows(
    pre: &BackfillCtx,
    catalog: &crate::github::CatalogService,
    items: Vec<crate::github::developer_starred::StarredRepoPayload>,
    persist: bool,
) -> (Vec<RemoteRow>, Vec<StarredMeta>) {
    let mut rows = Vec::with_capacity(items.len());
    let mut metas = Vec::with_capacity(items.len());
    for item in items {
        let pre_icon = pre.confirmed_icon(&item.coord.id, &item.coord.owner, &item.coord.repo);
        let Some((summary, _)) = resolve_local_enrich_hit_in(
            pre,
            catalog,
            &item.coord,
            pre_icon.as_deref(),
            Some(&item.payload),
            false,
        ) else {
            continue;
        };
        rows.push(RemoteRow {
            summary,
            card: if persist {
                CardWrite::Upsert {
                    is_private: Some(item.is_private),
                }
            } else {
                CardWrite::Skip
            },
            project_curated: false,
        });
        metas.push(StarredMeta {
            coord: item.coord,
            is_private: item.is_private,
            had_pre_icon: pre_icon.is_some(),
        });
    }
    (rows, metas)
}

fn assemble_starred(
    catalog: &crate::github::CatalogService,
    hydrated: Vec<HydratedRow>,
    metas: Vec<StarredMeta>,
) -> StarredCards {
    let mut out = StarredCards {
        rows: Vec::with_capacity(hydrated.len()),
        need_icon: Vec::new(),
        confirmed_other_ids: Vec::new(),
        private_ids: Vec::new(),
    };
    for (row, meta) in hydrated.into_iter().zip(metas) {
        let cataloged = catalog.is_cataloged(&row.summary.core.id);
        if !cataloged {
            let id = row.summary.core.id.to_lowercase();
            if row.confirmed_other {
                out.confirmed_other_ids.push(id.clone());
            }
            if meta.is_private {
                out.private_ids.push(id);
            }
            if !row.summary.core.icon.contains("simpleicons.org") && !meta.had_pre_icon {
                out.need_icon.push(meta.coord);
            }
        }
        out.rows.push(row.summary);
    }
    out
}

// Star pages need both the original coordinate (repository payload/icon) and
// the canonical catalog/detail coordinate (potentially a renamed owner/repo).
// Plan both before reading the other tables so each table is visited only once.
fn load_starred_snapshot(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    items: &[crate::github::developer_starred::StarredRepoPayload],
) -> (BackfillCtx, crate::icons::IconPlanBatch) {
    let mut keys = PrefetchKeys::default();
    for item in items {
        keys.add_coord(&item.coord, false);
    }
    let details = db
        .get_app_detail_summaries_batch(&keys.ids, false)
        .unwrap_or_default();
    for item in items {
        if let Some(cat) = catalog.get_catalog_item(&item.coord.id) {
            keys.add_item(&catalog.item_to_stamped_summary(&cat));
        }
        if let Some(detail) = details.get(item.coord.id.trim()) {
            keys.add_item(&AppSummary {
                core: detail.core.clone(),
            });
        }
        let owner = item.coord.owner.trim();
        let repo = item.coord.repo.trim();
        if !owner.is_empty() && !repo.is_empty() {
            keys.urls
                .push(crate::github::github_latest_release_endpoint(owner, repo));
            keys.urls
                .push(crate::github::github_latest_release_endpoint(
                    &owner.to_lowercase(),
                    &repo.to_lowercase(),
                ));
        }
    }
    BackfillCtx::load_with_details(db, &keys, None, details)
}

/// 基于仓库 JSON 载荷批量组卡（Star 列表 / 开发者 Star）：`before_load` 在预取临界区内先执行；
/// `persist = false` 时不刷新单仓富卡（stale 页）。
pub async fn cards_from_repo_payloads_offloaded(
    state: &dyn CatalogHost,
    auth: &crate::RequestCredential,
    generation: crate::github::ListGeneration,
    items: Vec<crate::github::developer_starred::StarredRepoPayload>,
    persist: bool,
    before_load: impl FnOnce(&crate::db::Database),
) -> crate::AppResult<StarredCards> {
    let (mut ctx, icons) = {
        let db = state.db()?;
        auth.check(state, &db)?;
        generation.check()?;
        before_load(&db);
        load_starred_snapshot(&db, state.catalog(), &items)
    };
    ctx.icons.extend(icons.resolve_offloaded(state).await);
    let (rows, metas) = starred_rows(&ctx, state.catalog(), items, persist);
    let (hydrated, cycles, cards) = hydrate_rows(&ctx, state.catalog(), rows);
    {
        let db = state.db()?;
        auth.check(state, &db)?;
        generation.check()?;
        flush_staged(&db, &cycles, &cards);
    }
    generation.record_rows(
        crate::github::metrics::Scene::Starred,
        hydrated.len(),
        &cards,
    );
    Ok(assemble_starred(state.catalog(), hydrated, metas))
}

/// 同步组卡（测试入口，图标磁盘阶段就地执行）。
#[cfg(test)]
pub(crate) fn cards_from_repo_payloads(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    items: Vec<crate::github::developer_starred::StarredRepoPayload>,
    persist: bool,
) -> StarredCards {
    let (mut pre, icons) = load_starred_snapshot(db, catalog, &items);
    pre.icons
        .extend(icons.resolve_inline(db, &test_icons_dir()));
    let (rows, metas) = starred_rows(&pre, catalog, items, persist);
    let (hydrated, cycles, cards) = hydrate_rows(&pre, catalog, rows);
    flush_staged(db, &cycles, &cards);
    assemble_starred(catalog, hydrated, metas)
}

#[cfg(test)]
#[path = "card_hydrator_tests.rs"]
mod tests;
